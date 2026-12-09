//! RapidOCR-json C 接口（DLL）的 Rust 绑定，以及 `api = dll` 的识别入口。
//!
//! - 原始层：`OcrParam` / `OcrItem` / `code::*` 与 C 头文件（`include/RapidOcrApi.h`）逐字节对齐。
//! - 封装层：`RapidOcr`（DLL 加载器）→ `Engine`（引擎句柄，RAII）→ `Sequence`（识别结果，RAII）。
//!
//! 生命周期约定（与 C 侧一致）：
//! - 所有 `const char*` 返回值为 UTF-8，生命周期到 `Sequence` 被 drop 为止。
//! - `Engine` 内部串行、`Engine` 之间并行；多线程下用 `Arc<Engine>` 共享。
//!
//! 这个 DLL 只接受**图片文件路径**（没有 base64 入口），所以 [`recognize`] 会先把
//! 截图写成临时 png（`%TEMP%` → 当前目录 → exe 目录，取第一个能写的），识别完删掉。

use std::ffi::{CStr, CString, c_char, c_float, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::{DynamicImage, ImageFormat};
use libloading::{Library, Symbol};

use crate::config::ConfigOCRDll;

// ============================ 状态码 ============================

pub mod code {
    pub const OK: i32 = 100;
    pub const OK_NONE: i32 = 101;
    pub const ERR_NOT_INIT: i32 = 102;
    pub const ERR_ARG: i32 = 103;
    pub const ERR_PATH_EXIST: i32 = 200;
    pub const ERR_PATH_CONV: i32 = 201;
    pub const ERR_PATH_READ: i32 = 202;
    pub const ERR_PATH_DECODE: i32 = 203;
    pub const ERR_UNKNOWN: i32 = 299;
    pub const ERR_BASE64_DECODE: i32 = 300;
    pub const ERR_BASE64_IM_DECODE: i32 = 301;

    pub fn describe(c: i32) -> &'static str {
        match c {
            OK => "成功",
            OK_NONE => "成功（图片中无文字）",
            ERR_NOT_INIT => "引擎未初始化",
            ERR_ARG => "参数非法",
            ERR_PATH_EXIST => "图片路径不存在",
            ERR_PATH_CONV => "路径无法转换为 UTF-16",
            ERR_PATH_READ => "图片无法打开",
            ERR_PATH_DECODE => "图片无法解码",
            ERR_UNKNOWN => "未知错误",
            ERR_BASE64_DECODE => "base64 解码失败",
            ERR_BASE64_IM_DECODE => "base64 图片解码失败",
            _ => "未知状态码",
        }
    }
}

// ============================ C 结构体 ============================

/// 与 C 侧 `OCR_PARAM` 完全等价。
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcrParam {
    pub padding: c_int,
    pub max_side_len: c_int,
    pub box_score_thresh: c_float,
    pub box_thresh: c_float,
    pub un_clip_ratio: c_float,
    pub do_angle: c_int,
    pub most_angle: c_int,
    pub reserved: [c_int; 8],
}

impl Default for OcrParam {
    fn default() -> Self {
        Self {
            padding: 50,
            max_side_len: 1024,
            box_score_thresh: 0.5,
            box_thresh: 0.3,
            un_clip_ratio: 1.6,
            do_angle: -1,
            most_angle: -1,
            reserved: [0; 8],
        }
    }
}

/// 与 C 侧 `OCR_ITEM` 完全等价。
///
/// 注意：`text` 的生命周期由对应的 `Sequence` 持有，不要把它复制出去后独立使用。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OcrItem {
    pub text: *const c_char,
    pub score: c_float,
    pub box_score: c_float,
    /// 四点多边形，原图坐标：x0,y0,x1,y1,x2,y2,x3,y3
    pub bbox: [c_int; 8],
    pub angle_index: c_int,
    pub reserved: [c_int; 7],
}

impl OcrItem {
    pub(crate) fn zeroed() -> Self {
        Self {
            text: std::ptr::null(),
            score: 0.0,
            box_score: 0.0,
            bbox: [0; 8],
            angle_index: 0,
            reserved: [0; 7],
        }
    }

    /// 返回 UTF-8 文本（不 copy），`text` 为空时返回 `None`。
    pub fn text_str(&self) -> Option<&CStr> {
        if self.text.is_null() {
            None
        } else {
            Some(unsafe { CStr::from_ptr(self.text) })
        }
    }

    /// 四点多边形，顺序同 C 侧。
    pub fn polygon(&self) -> [(c_int, c_int); 4] {
        [
            (self.bbox[0], self.bbox[1]),
            (self.bbox[2], self.bbox[3]),
            (self.bbox[4], self.bbox[5]),
            (self.bbox[6], self.bbox[7]),
        ]
    }

    /// 是否被旋转了 180°。
    pub fn is_rotated(&self) -> bool {
        self.angle_index == 1
    }
}

// ============================ 句柄 & 函数指针类型 ============================

pub type EngineHandle = *mut c_void;
pub type SeqHandle = *mut c_void;

type FnInit = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    c_int,
) -> c_int;
type FnCreateEngine = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    c_int,
) -> EngineHandle;
type FnDestroyEngine = unsafe extern "C" fn(EngineHandle);
type FnSetDefaultEngine = unsafe extern "C" fn(EngineHandle) -> c_int;
type FnGetDefaultEngine = unsafe extern "C" fn() -> EngineHandle;
type FnBegin = unsafe extern "C" fn(*const c_char, *const OcrParam, *mut SeqHandle) -> c_int;
type FnSimpleBegin = unsafe extern "C" fn(*const c_char, *mut SeqHandle) -> c_int;
type FnBeginEx =
    unsafe extern "C" fn(EngineHandle, *const c_char, *const OcrParam, *mut SeqHandle) -> c_int;
type FnSimpleBeginEx = unsafe extern "C" fn(EngineHandle, *const c_char, *mut SeqHandle) -> c_int;
type FnStatus = unsafe extern "C" fn(SeqHandle) -> c_int;
type FnMessage = unsafe extern "C" fn(SeqHandle) -> *const c_char;
type FnCount = unsafe extern "C" fn(SeqHandle) -> c_int;
type FnNext = unsafe extern "C" fn(SeqHandle, c_int) -> *const c_char;
type FnNextItem = unsafe extern "C" fn(SeqHandle, c_int, *mut OcrItem) -> c_int;
type FnJson = unsafe extern "C" fn(SeqHandle) -> *const c_char;
type FnEnd = unsafe extern "C" fn(SeqHandle);
type FnParamInit = unsafe extern "C" fn(*mut OcrParam);
type FnGetVersion = unsafe extern "C" fn() -> *const c_char;

// ============================ 加载器 ============================

struct Inner {
    _lib: Library, // 必须保留，否则符号指针失效
    f_init: FnInit,
    f_create_engine: FnCreateEngine,
    f_destroy_engine: FnDestroyEngine,
    f_set_default_engine: FnSetDefaultEngine,
    f_get_default_engine: FnGetDefaultEngine,
    f_begin: FnBegin,
    f_simple_begin: FnSimpleBegin,
    f_begin_ex: FnBeginEx,
    f_simple_begin_ex: FnSimpleBeginEx,
    f_status: FnStatus,
    f_message: FnMessage,
    f_count: FnCount,
    f_next: FnNext,
    f_next_item: FnNextItem,
    f_json: FnJson,
    f_end: FnEnd,
    f_param_init: FnParamInit,
    f_get_version: FnGetVersion,
}

/// RapidOCR-json 的 DLL 实例。
///
/// 克隆开销仅为 `Arc` 引用计数；`Engine` / `Sequence` 内部持有一份 `RapidOcr`，
/// 因此可以放心把 `Engine` 分发给其它线程。
#[derive(Clone)]
pub struct RapidOcr(Arc<Inner>);

impl RapidOcr {
    /// 加载 `RapidOCR-json.dll`（Windows）或 `libRapidOCR-json.so`（Linux）。
    ///
    /// # 示例
    /// ```ignore
    /// let ocr = RapidOcr::load(Path::new("RapidOCR-json.dll")).expect("未找到 DLL");
    /// ```
    pub fn load(path: &std::path::Path) -> Result<Self, libloading::Error> {
        // SAFETY: 调用方保证 DLL 路径可信（不会被中途替换为恶意二进制）。
        let lib = unsafe { Library::new(path)? };

        macro_rules! resolve {
            ($name:literal, $ty:ty) => {{
                let sym: Symbol<$ty> = lib.get($name)?;
                *sym
            }};
        }

        unsafe {
            let inner = Inner {
                f_init: resolve!(b"OCRInit\0", FnInit),
                f_create_engine: resolve!(b"OCRCreateEngine\0", FnCreateEngine),
                f_destroy_engine: resolve!(b"OCRDestroyEngine\0", FnDestroyEngine),
                f_set_default_engine: resolve!(b"OCRSetDefaultEngine\0", FnSetDefaultEngine),
                f_get_default_engine: resolve!(b"OCRGetDefaultEngine\0", FnGetDefaultEngine),
                f_begin: resolve!(b"OCRBegin\0", FnBegin),
                f_simple_begin: resolve!(b"SimpleOCRBegin\0", FnSimpleBegin),
                f_begin_ex: resolve!(b"OCRBeginEx\0", FnBeginEx),
                f_simple_begin_ex: resolve!(b"SimpleOCRBeginEx\0", FnSimpleBeginEx),
                f_status: resolve!(b"OCRStatus\0", FnStatus),
                f_message: resolve!(b"OCRMessage\0", FnMessage),
                f_count: resolve!(b"OCRCount\0", FnCount),
                f_next: resolve!(b"OCRNext\0", FnNext),
                f_next_item: resolve!(b"OCRNextItem\0", FnNextItem),
                f_json: resolve!(b"OCRJson\0", FnJson),
                f_end: resolve!(b"OCREnd\0", FnEnd),
                f_param_init: resolve!(b"OCRParamInit\0", FnParamInit),
                f_get_version: resolve!(b"OCRGetVersion\0", FnGetVersion),
                _lib: lib,
            };

            Ok(Self(Arc::new(inner)))
        }
    }

    /// DLL 版本号。
    pub fn version(&self) -> &CStr {
        unsafe { CStr::from_ptr((self.0.f_get_version)()) }
    }

    /// 取一份默认参数（与 C 侧 `OCRParamInit` 一致）。
    pub fn param_init(&self) -> OcrParam {
        let mut p = OcrParam::default();
        unsafe { (self.0.f_param_init)(&mut p) };
        p
    }

    /// 初始化进程内 **默认引擎**。重复调用会释放旧引擎后重新加载。
    pub fn init_default_engine(
        &self,
        det_model: &str,
        cls_model: &str,
        rec_model: &str,
        keys: &str,
        num_threads: i32,
    ) -> Result<(), String> {
        let (det, cls, rec, keys) = cstrings4(det_model, cls_model, rec_model, keys)?;
        let ok = unsafe {
            (self.0.f_init)(
                det.as_ptr(),
                cls.as_ptr(),
                rec.as_ptr(),
                keys.as_ptr(),
                num_threads,
            )
        };
        if ok != 0 {
            Ok(())
        } else {
            Err("OCRInit 失败".into())
        }
    }

    /// 创建一个独立引擎（不影响默认引擎）。用完后由 `Engine::drop` 自动释放。
    pub fn create_engine(
        &self,
        det_model: &str,
        cls_model: &str,
        rec_model: &str,
        keys: &str,
        num_threads: i32,
    ) -> Result<Engine, String> {
        let (det, cls, rec, keys) = cstrings4(det_model, cls_model, rec_model, keys)?;
        let handle = unsafe {
            (self.0.f_create_engine)(
                det.as_ptr(),
                cls.as_ptr(),
                rec.as_ptr(),
                keys.as_ptr(),
                num_threads,
            )
        };
        if handle.is_null() {
            Err("OCRCreateEngine 失败".into())
        } else {
            Ok(Engine {
                ocr: self.clone(),
                handle,
                owned: true,
            })
        }
    }

    /// 设置默认引擎；`None` 表示清除默认引擎。
    pub fn set_default_engine(&self, engine: Option<&Engine>) -> bool {
        let h = engine.map_or(std::ptr::null_mut(), |e| e.handle);
        unsafe { (self.0.f_set_default_engine)(h) != 0 }
    }

    /// 取默认引擎句柄（未初始化时返回 `Engine::is_null()` 为真的包装）。
    pub fn get_default_engine(&self) -> Engine {
        let handle = unsafe { (self.0.f_get_default_engine)() };
        Engine {
            ocr: self.clone(),
            handle,
            owned: false,
        }
    }

    /// 用默认引擎识别一张图片，`param = None` 等价于默认参数。
    ///
    /// 注意：即使返回 `Ok(Sequence)`，也需要检查 `seq.status()`；
    /// 只要句柄非空，`Sequence` 的 `Drop` 会负责 `OCREnd`。
    pub fn recognize(
        &self,
        image_path: &str,
        param: Option<&OcrParam>,
    ) -> Result<Sequence, String> {
        let path = to_cstring(image_path)?;
        let p = param.map_or(std::ptr::null(), |p| p as *const OcrParam);
        let mut seq: SeqHandle = std::ptr::null_mut();
        unsafe { (self.0.f_begin)(path.as_ptr(), p, &mut seq) };
        if seq.is_null() {
            Err("OCRBegin 失败（未返回序列）".into())
        } else {
            Ok(Sequence {
                ocr: self.clone(),
                handle: seq,
            })
        }
    }

    /// 用默认引擎 + 默认参数识别一张图片。
    pub fn simple_recognize(&self, image_path: &str) -> Result<Sequence, String> {
        let path = to_cstring(image_path)?;
        let mut seq: SeqHandle = std::ptr::null_mut();
        unsafe { (self.0.f_simple_begin)(path.as_ptr(), &mut seq) };
        if seq.is_null() {
            Err("SimpleOCRBegin 失败（未返回序列）".into())
        } else {
            Ok(Sequence {
                ocr: self.clone(),
                handle: seq,
            })
        }
    }
}

// ============================ Engine（引擎句柄） ============================

/// 由 `RapidOcr::create_engine` 创建，或由 `get_default_engine` 借用的引擎。
///
/// - `owned = true`：drop 时调用 `OCRDestroyEngine`。
/// - `owned = false`：仅为默认引擎的“视图”，drop 时什么也不做。
pub struct Engine {
    ocr: RapidOcr,
    handle: EngineHandle,
    owned: bool,
}

impl Engine {
    pub fn as_ptr(&self) -> EngineHandle {
        self.handle
    }

    pub fn is_null(&self) -> bool {
        self.handle.is_null()
    }

    /// 多实例并发版本：对该引擎识别一张图片。
    pub fn recognize(
        &self,
        image_path: &str,
        param: Option<&OcrParam>,
    ) -> Result<Sequence, String> {
        if self.handle.is_null() {
            return Err("引擎句柄为空".into());
        }
        let path = to_cstring(image_path)?;
        let p = param.map_or(std::ptr::null(), |p| p as *const OcrParam);
        let mut seq: SeqHandle = std::ptr::null_mut();
        unsafe { (self.ocr.0.f_begin_ex)(self.handle, path.as_ptr(), p, &mut seq) };
        if seq.is_null() {
            Err("OCRBeginEx 失败（未返回序列）".into())
        } else {
            Ok(Sequence {
                ocr: self.ocr.clone(),
                handle: seq,
            })
        }
    }

    /// 多实例并发版本 + 默认参数。
    pub fn simple_recognize(&self, image_path: &str) -> Result<Sequence, String> {
        if self.handle.is_null() {
            return Err("引擎句柄为空".into());
        }
        let path = to_cstring(image_path)?;
        let mut seq: SeqHandle = std::ptr::null_mut();
        unsafe { (self.ocr.0.f_simple_begin_ex)(self.handle, path.as_ptr(), &mut seq) };
        if seq.is_null() {
            Err("SimpleOCRBeginEx 失败（未返回序列）".into())
        } else {
            Ok(Sequence {
                ocr: self.ocr.clone(),
                handle: seq,
            })
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if self.owned && !self.handle.is_null() {
            unsafe { (self.ocr.0.f_destroy_engine)(self.handle) };
        }
    }
}

// ============================ Sequence（识别结果） ============================

/// 一次识别的结果集，对应 C 侧 `OCR_SEQ`。
///
/// 内部所有 `&CStr` 返回值的生命周期都绑定到 `&self`，只要 `Sequence` 没被 drop 就一直有效。
pub struct Sequence {
    ocr: RapidOcr,
    handle: SeqHandle,
}

impl Sequence {
    pub fn status(&self) -> i32 {
        unsafe { (self.ocr.0.f_status)(self.handle) }
    }

    /// 状态码的文字说明（成功时为空串）。
    pub fn message(&self) -> &CStr {
        unsafe { CStr::from_ptr((self.ocr.0.f_message)(self.handle)) }
    }

    pub fn status_text(&self) -> &'static str {
        code::describe(self.status())
    }

    /// 是否识别成功（含“无文字”）。
    pub fn is_ok(&self) -> bool {
        matches!(self.status(), code::OK | code::OK_NONE)
    }

    /// 图片里确实有文字（`OCR_CODE_OK`）。
    pub fn has_text(&self) -> bool {
        self.status() == code::OK
    }

    pub fn count(&self) -> i32 {
        unsafe { (self.ocr.0.f_count)(self.handle) }
    }

    /// 第 `index` 条文本（0 基）。
    pub fn text(&self, index: i32) -> Option<&CStr> {
        unsafe {
            let p = (self.ocr.0.f_next)(self.handle, index);
            if p.is_null() {
                None
            } else {
                Some(CStr::from_ptr(p))
            }
        }
    }

    /// 第 `index` 条完整信息（文本 / 置信度 / 包围盒）。
    pub fn item(&self, index: i32) -> Option<OcrItem> {
        let mut it = OcrItem::zeroed();
        let ok = unsafe { (self.ocr.0.f_next_item)(self.handle, index, &mut it) };
        if ok != 0 { Some(it) } else { None }
    }

    /// 整份结果的 JSON（与命令行版格式一致）。
    pub fn json(&self) -> Option<&CStr> {
        unsafe {
            let p = (self.ocr.0.f_json)(self.handle);
            if p.is_null() {
                None
            } else {
                Some(CStr::from_ptr(p))
            }
        }
    }

    /// 便捷方法：一次取回全部 `OcrItem`（含指向内部 `text` 的裸指针）。
    pub fn items(&self) -> Vec<OcrItem> {
        (0..self.count()).filter_map(|i| self.item(i)).collect()
    }

    /// 便捷方法：一次取回全部文本（copy 成 `String`）。
    pub fn texts(&self) -> Vec<String> {
        (0..self.count())
            .filter_map(|i| self.text(i))
            .map(|c| c.to_string_lossy().into_owned())
            .collect()
    }
}

impl Drop for Sequence {
    fn drop(&mut self) {
        unsafe { (self.ocr.0.f_end)(self.handle) };
    }
}

// ============================ 内部工具 ============================

fn to_cstring(s: &str) -> Result<CString, String> {
    CString::new(s).map_err(|_| "字符串中包含 NUL 字节".to_string())
}

fn cstrings4(
    a: &str,
    b: &str,
    c: &str,
    d: &str,
) -> Result<(CString, CString, CString, CString), String> {
    Ok((
        to_cstring(a)?,
        to_cstring(b)?,
        to_cstring(c)?,
        to_cstring(d)?,
    ))
}

// ============================ 识别入口 ============================

/// `api = dll` 时创建引擎用的线程数（DLL 内部串行，这里给 4 个推理线程）。
const DLL_THREADS: i32 = 4;

/// 识别失败的原因。
#[derive(Debug)]
pub enum Error {
    /// 4 个模型文件里有找不到的。
    MissingModel {
        path: String,
        model_path: String,
        cwd: String,
    },
    /// 找不到 `RapidOCR-json.dll`。
    DllNotFound { tried: Vec<String> },
    /// DLL 加载失败（缺导出、位数不对等）。
    Load {
        path: PathBuf,
        source: libloading::Error,
    },
    /// 引擎创建失败（模型文件损坏或互不匹配）。
    CreateEngine { det: String, detail: String },
    /// 临时截图写不出来。
    TempImage { detail: String },
    /// 识别接口没有返回结果序列。
    Recognize { detail: String },
    /// DLL 返回了错误状态码。
    Server { status: i32, message: String },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingModel {
                path,
                model_path,
                cwd,
            } => write!(
                f,
                "找不到模型文件：{path}\n\
                 已按当前目录（{cwd}）和 exe 所在目录找过，[dll] 的 modelPath={model_path:?}。\n\
                 检查 modelPath 和 det/cls/rec/keys 是否指向 4 个模型文件。"
            ),
            Self::DllNotFound { tried } => {
                write!(f, "找不到 RapidOCR-json.dll，已查找：{}", tried.join("、"))
            }
            Self::Load { path, source } => {
                write!(f, "加载 DLL 失败（{}）：{source}", path.display())
            }
            Self::CreateEngine { det, detail } => {
                write!(f, "创建 OCR 引擎失败：{detail}（det={det}）")
            }
            Self::TempImage { detail } => write!(f, "保存临时截图失败：{detail}"),
            Self::Recognize { detail } => write!(f, "识别失败：{detail}"),
            Self::Server { status, message } => write!(
                f,
                "RapidOCR 识别失败（{}，code = {status}）：{message}",
                code::describe(*status)
            ),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Load { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// 用本机 `RapidOCR-json.dll` 识别一张裁剪图。
///
/// 返回 `Ok(Some(文本))` 表示识别到文字，`Ok(None)` 表示图片里没有文字
/// （DLL 的 `OCR_CODE_OK_NONE`），`Err` 才是失败。
pub fn recognize(models: &ConfigOCRDll, image: &DynamicImage) -> Result<Option<String>, Error> {
    let [det, cls, rec, keys] = models.model_paths().map(|path| locate_model(&path));
    if let Some(missing) = [&det, &cls, &rec, &keys]
        .into_iter()
        .find(|path| !Path::new(path).is_file())
    {
        return Err(Error::MissingModel {
            path: missing.clone(),
            model_path: models.model_path.clone(),
            cwd: std::env::current_dir()
                .map_or_else(|_| String::from("?"), |dir| dir.display().to_string()),
        });
    }

    let dll_path = find_rapidocr_dll()?;
    let ocr = RapidOcr::load(&dll_path).map_err(|source| Error::Load {
        path: dll_path.clone(),
        source,
    })?;
    let engine = ocr
        .create_engine(&det, &cls, &rec, &keys, DLL_THREADS)
        .map_err(|detail| Error::CreateEngine {
            det: det.clone(),
            detail,
        })?;
    if cfg!(debug_assertions) {
        eprintln!(
            "dll={} version={}",
            dll_path.display(),
            ocr.version().to_string_lossy()
        );
        eprintln!("models: {det} | {cls} | {rec} | {keys}");
    }

    let temp = TempImage::create(image).map_err(|detail| Error::TempImage { detail })?;
    let image_path = match temp.path().to_str() {
        Some(path) => path.to_string(),
        None => {
            return Err(Error::TempImage {
                detail: format!("临时文件路径不是 UTF-8：{}", temp.path().display()),
            });
        }
    };

    let seq = engine
        .simple_recognize(&image_path)
        .map_err(|detail| Error::Recognize { detail })?;
    match seq.status() {
        code::OK => Ok(Some(seq.texts().join(""))),
        code::OK_NONE => Ok(None),
        status => Err(Error::Server {
            status,
            message: seq.message().to_string_lossy().into_owned(),
        }),
    }
}

/// 找 `RapidOCR-json.dll`：先看当前目录，再看 exe 所在目录。
fn find_rapidocr_dll() -> Result<PathBuf, Error> {
    const NAME: &str = "RapidOCR-json.dll";
    let candidates = [
        std::env::current_dir().ok().map(|dir| dir.join(NAME)),
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join(NAME))),
    ];
    let mut tried: Vec<PathBuf> = Vec::new();
    for candidate in candidates.into_iter().flatten() {
        if candidate.is_file() {
            return Ok(candidate);
        }
        // 当前目录和 exe 目录经常是同一个，别在错误信息里重复列出来。
        if !tried.contains(&candidate) {
            tried.push(candidate);
        }
    }
    Err(Error::DllNotFound {
        tried: tried
            .iter()
            .map(|path| path.display().to_string())
            .collect(),
    })
}

/// 模型文件先按给定路径找；找不到再相对 exe 所在目录找一次。
///
/// 这样 `modelPath=.\models` 无论程序从哪个目录启动都能用。
fn locate_model(path: &str) -> String {
    if Path::new(path).is_file() {
        return path.to_string();
    }
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        let candidate = exe_dir.join(path);
        if candidate.is_file() {
            return candidate.display().to_string();
        }
    }
    path.to_string()
}

/// 临时截图：DLL 只认图片路径，识别完（哪怕出错）都要删掉。
///
/// 依次尝试 `%TEMP%`、当前目录、exe 所在目录：有的机器/沙箱不让写 `%TEMP%`，
/// 而装在 `Program Files` 里时 exe 目录又可能是只读的。
struct TempImage(PathBuf);

impl TempImage {
    /// 把一个 `DynamicImage` 写成临时 png，返回带自动删除的文件。
    fn create(image: &DynamicImage) -> Result<Self, String> {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let name = format!("get_chat_name2_{}_{unique}.png", std::process::id());
        let mut errors = Vec::new();
        for dir in temp_dirs() {
            let path = dir.join(&name);
            match image.save_with_format(&path, ImageFormat::Png) {
                Ok(()) => return Ok(Self(path)),
                Err(err) => errors.push(format!("{}：{err}", path.display())),
            }
        }
        Err(errors.join("；"))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

/// 临时文件候选目录，按优先级排列。
fn temp_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![std::env::temp_dir()];
    dirs.extend(std::env::current_dir());
    dirs.extend(
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf)),
    );
    dirs.dedup();
    dirs
}

impl Drop for TempImage {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_images_do_not_collide() {
        let image = DynamicImage::new_rgba8(4, 4);
        let first = TempImage::create(&image).expect("写临时图失败");
        let second = TempImage::create(&image).expect("写临时图失败");
        assert_ne!(first.path(), second.path());
        assert_eq!(
            first.path().extension().and_then(|e| e.to_str()),
            Some("png")
        );
        assert!(first.path().is_file());
    }

    #[test]
    fn temp_image_is_removed_on_drop() {
        let image = TempImage::create(&DynamicImage::new_rgba8(4, 4)).expect("写临时图失败");
        let path = image.path().to_path_buf();
        assert!(path.is_file());
        drop(image);
        assert!(!path.exists(), "临时文件没有被删掉：{}", path.display());
    }

    #[test]
    fn temp_dirs_start_with_temp_dir() {
        let dirs = temp_dirs();
        assert!(!dirs.is_empty());
        assert_eq!(dirs[0], std::env::temp_dir());
    }

    /// 走真实的 DLL：需要 `RapidOCR-json.dll` 和 `models/` 放在 get_chat_name2 目录下。
    ///
    /// ```text
    /// cargo test -- --ignored
    /// ```
    #[test]
    #[ignore = "需要 RapidOCR-json.dll 与 models/（放在 get_chat_name2 目录下）"]
    fn live_rapidocr_dll() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        if !manifest.join("RapidOCR-json.dll").is_file() || !manifest.join("models").is_dir() {
            println!("跳过：缺少 RapidOCR-json.dll 或 models/");
            return;
        }
        let image_path = manifest.join("11.png");
        if !image_path.is_file() {
            println!("跳过：没有 {}（放一张截图进去）", image_path.display());
            return;
        }
        let image = image::open(&image_path).expect("读不到 11.png");
        let text = recognize(&ConfigOCRDll::default(), &image).expect("识别失败");
        println!("{} => {text:?}", image_path.display());
        assert!(
            text.is_some_and(|text| !text.trim().is_empty()),
            "没有识别出文字"
        );
    }
}
