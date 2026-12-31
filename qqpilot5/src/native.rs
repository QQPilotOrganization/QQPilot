//! 原生 DLL 绑定层。
//!
//! QQPilot4 (C#) 用 `[DllImport]` 直接绑定了 VisionQQ_C 编译出来的五个 DLL；
//! 这里用 `libloading` 在运行时按相同顺序（先 exe 目录、再当前目录）加载，
//! 保证行为与 C# 版一致。
//!
//! 导出签名是从 C 源码逐个核对过的：
//!   * `InputEvent/dllmain.cpp` + `mouseEvent.cpp` + `keybdevent.cpp`
//!   * `Vision/dllmain.h` + `Vision/dllmain.cpp`
//!   * `ScreenCapture/dllmain.cpp`
//!   * `uploadFile/dllmain.cpp`
//!   * `Focus2/dllmain.cpp`

use std::path::PathBuf;
use std::sync::OnceLock;

use libloading::{Library, Symbol};

use crate::localization;
use crate::log;

/// `Vision/dllmain.h` 的 `typedef struct Point { unsigned x, y; }`。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: u32,
    pub y: u32,
}

/// Win32 `RECT`（C 侧 `rect()` 实际写入的是 x / y / width / height）。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// `Vision/color.h` 的 `struct Color { unsigned char r, g, b, a; }`。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

// --- 加载辅助 ---

/// 与 C# 版相同：先在可执行文件目录、再在当前工作目录找 DLL。
pub(crate) fn find_dll(name: &str) -> Result<PathBuf, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
    {
        candidates.push(dir.join(name));
    }
    if let Ok(dir) = std::env::current_dir() {
        candidates.push(dir.join(name));
    }
    for candidate in &candidates {
        if candidate.is_file() {
            return Ok(candidate.clone());
        }
    }
    let translate = localization::load();
    Err(format!(
        "{}: {name}",
        localization::get(&translate, "error.dll.notfound")
    ))
}

fn open_library(name: &str) -> Result<Library, String> {
    let translate = localization::load();
    let path = find_dll(name)?;
    // SAFETY: 只是加载一个动态库；DLL 自身的初始化由 DllMain 负责。
    unsafe { Library::new(&path) }.map_err(|e| {
        format!(
            "{} {}: {e}",
            localization::get(&translate, "error.dll.loadfailed"),
            path.display()
        )
    })
}

/// 取一个导出函数的地址并拷贝成普通函数指针。
///
/// # Safety
/// 调用方必须保证 `T` 与 DLL 中该符号的真实签名完全一致。
unsafe fn load_fn<T: Copy>(lib: &Library, dll: &str, name: &str) -> Result<T, String> {
    let translate = localization::load();
    let mut symbol_name = name.as_bytes().to_vec();
    symbol_name.push(0);
    // SAFETY: 由调用方保证签名匹配；symbol_name 已按 C 字符串以 NUL 结尾。
    let symbol: Symbol<T> = unsafe { lib.get(&symbol_name) }.map_err(|e| {
        format!(
            "{} {dll} -> {name}: {e}",
            localization::get(&translate, "error.dll.symbolmissing")
        )
    })?;
    Ok(*symbol)
}

// --- InputEvent.dll ---

type SmoothMouseGotoFn = unsafe extern "C" fn(u32, u32) -> bool;
type MouseGotoFn = unsafe extern "C" fn(u32, u32) -> bool;
type LClickFn = unsafe extern "C" fn(u32, u32) -> bool;
type ScrollFn = unsafe extern "C" fn(i32) -> bool;
type GetVkKeyFn = unsafe extern "C" fn(*const std::ffi::c_char) -> u16;
type HotKeyFn = unsafe extern "C" fn(u16, u16) -> bool;
type PressFn = unsafe extern "C" fn(u16) -> bool;
type KeyStateFn = unsafe extern "C" fn(u16) -> bool;
type SimpleActionFn = unsafe extern "C" fn() -> bool;
type DpiAwarenessFn = unsafe extern "C" fn() -> bool;

/// `InputEvent.dll`：鼠标与键盘注入。
pub struct InputEvent {
    smooth_mouse_goto: SmoothMouseGotoFn,
    l_click: LClickFn,
    scroll_down: ScrollFn,
    get_vk_key: GetVkKeyFn,
    hot_key: HotKeyFn,
    press: PressFn,
    // 预留给调用方（按住/弹起某个键），暂时还没有地方用
    #[allow(dead_code)]
    key_down: KeyStateFn,
    #[allow(dead_code)]
    key_up: KeyStateFn,
    mouse_down: SimpleActionFn,
    mouse_up: SimpleActionFn,
    dpi_awareness: DpiAwarenessFn,
    mouse_goto: MouseGotoFn,
    /// 必须最后析构：上面的函数指针都指向这块库的代码段。
    _lib: Library,
}

impl InputEvent {
    fn load() -> Result<Self, String> {
        let lib = open_library("InputEvent.dll")?;
        // SAFETY: 每个符号的签名都与 InputEvent.dll 的 C 导出逐一核对过。
        unsafe {
            Ok(Self {
                smooth_mouse_goto: load_fn(&lib, "InputEvent.dll", "SmoothMousegoto")?,
                l_click: load_fn(&lib, "InputEvent.dll", "Lclick")?,
                scroll_down: load_fn(&lib, "InputEvent.dll", "scrollDown")?,
                get_vk_key: load_fn(&lib, "InputEvent.dll", "getVkKey")?,
                hot_key: load_fn(&lib, "InputEvent.dll", "hotKey")?,
                press: load_fn(&lib, "InputEvent.dll", "press")?,
                key_down: load_fn(&lib, "InputEvent.dll", "keyDown")?,
                key_up: load_fn(&lib, "InputEvent.dll", "keyUp")?,
                mouse_down: load_fn(&lib, "InputEvent.dll", "LmouseDown")?,
                mouse_up: load_fn(&lib, "InputEvent.dll", "LmouseUp")?,
                dpi_awareness: load_fn(&lib, "InputEvent.dll", "DPIAwarenessPrologue")?,
                mouse_goto: load_fn(&lib, "InputEvent.dll", "Mousegoto")?,
                _lib: lib,
            })
        }
    }

    /// 对应 `GUIOperation.SmoothMousegoto`。
    pub fn smooth_mouse_goto(&self, x: u32, y: u32) -> bool {
        // SAFETY: 函数指针在构造时已解析，签名与 C 侧一致。
        unsafe { (self.smooth_mouse_goto)(x, y) }
    }

    pub fn mouse_goto(&self, x: u32, y: u32) -> bool {
        // SAFETY: 函数指针在构造时已解析，签名与 C 侧一致。
        unsafe { (self.mouse_goto)(x, y) }
    }
    /// 对应 `GUIOperation.Lclick`。
    pub fn l_click(&self, x: u32, y: u32) -> bool {
        // SAFETY: 同上。
        unsafe { (self.l_click)(x, y) }
    }

    /// 对应 `GUIOperation.ScrollDown`。
    pub fn scroll_down(&self, delta: i32) -> bool {
        // SAFETY: 同上。
        unsafe { (self.scroll_down)(delta) }
    }

    /// 对应 `GUIOperation.getVkKey`。
    pub fn get_vk_key(&self, key: &str) -> u16 {
        let Ok(name) = std::ffi::CString::new(key) else {
            return 0;
        };
        // SAFETY: name 是以 NUL 结尾的 C 字符串，生命周期覆盖本次调用。
        unsafe { (self.get_vk_key)(name.as_ptr()) }
    }

    /// 对应 `GUIOperation.press`。
    pub fn press(&self, vk: u16) -> bool {
        // SAFETY: 同上。
        unsafe { (self.press)(vk) }
    }

    /// 对应 `GUIOperation.hotKey`。
    pub fn hot_key(&self, modifier: u16, key: u16) -> bool {
        // SAFETY: 同上。
        unsafe { (self.hot_key)(modifier, key) }
    }

    /// 对应 `keyDown(WORD vkKey)`：把某个虚拟键**按下并保持**（不弹起）。
    ///
    /// 和 [`Self::press`] 的区别：`press` 是"按下 + 弹起"一次；`keyDown` / `keyUp`
    /// 用来按住不放（例如按住 Shift 再点鼠标），记得成对调用。
    #[allow(dead_code)]
    pub fn key_down(&self, vk: u16) -> bool {
        // SAFETY: 函数指针在构造时已解析，签名与 C 侧 `bool keyDown(WORD)` 一致。
        unsafe { (self.key_down)(vk) }
    }

    /// 对应 `keyUp(WORD vkKey)`：弹起某个虚拟键。
    #[allow(dead_code)]
    pub fn key_up(&self, vk: u16) -> bool {
        // SAFETY: 同上。
        unsafe { (self.key_up)(vk) }
    }
    /// 对应 `GUIOperation.LmouseDown`。
    pub fn mouse_down(&self) -> bool {
        // SAFETY: 同上。
        unsafe { (self.mouse_down)() }
    }

    /// 对应 `GUIOperation.LmouseUp`。
    pub fn mouse_up(&self) -> bool {
        // SAFETY: 同上。
        unsafe { (self.mouse_up)() }
    }

    /// 对应 `GUIOperation.Init` 里的 DPI 感知设置。
    pub fn dpi_awareness_prologue(&self) -> bool {
        // SAFETY: 同上。
        unsafe { (self.dpi_awareness)() }
    }
}

// --- Vision.dll ---

type ContainsRedDotFn = unsafe extern "C" fn(Rect, *const std::ffi::c_char) -> Point;
type ContainsBlueFn = unsafe extern "C" fn(*const std::ffi::c_char) -> Point;
type RectFn = unsafe extern "C" fn(u32, u32, u32, u32) -> Rect;
type MatchBeginScaledFn =
    unsafe extern "C" fn(*const std::ffi::c_char, *const std::ffi::c_char, i32, i32, f32) -> i32;
type MatchScalesBeginFn = unsafe extern "C" fn(
    *const std::ffi::c_char,
    *const std::ffi::c_char,
    i32,
    i32,
    *const f32,
    i32,
) -> i32;
type MatchNextFn = unsafe extern "C" fn(i32) -> Point;
type MatchEndFn = unsafe extern "C" fn();
type GetMostColorFn = unsafe extern "C" fn(*const std::ffi::c_char, f32) -> Color;
type InvertedFn = unsafe extern "C" fn(*const std::ffi::c_char) -> bool;

/// `Vision.dll`：红点检测与多尺度模板匹配。
pub struct VisionDll {
    contains_red_dot: ContainsRedDotFn,
    contains_blue: ContainsBlueFn,
    rect: RectFn,
    match_selected_scale_begin: MatchBeginScaledFn,
    match_scales_begin: MatchScalesBeginFn,
    match_next: MatchNextFn,
    match_end: MatchEndFn,
    get_most_color: GetMostColorFn,
    inverted: InvertedFn,
    _lib: Library,
}

impl VisionDll {
    fn load() -> Result<Self, String> {
        let lib = open_library("Vision.dll")?;
        // SAFETY: 每个符号的签名都与 Vision.dll 的 C 导出逐一核对过。
        unsafe {
            Ok(Self {
                contains_red_dot: load_fn(&lib, "Vision.dll", "containsRedDot")?,
                contains_blue: load_fn(&lib, "Vision.dll", "containsBlue")?,
                rect: load_fn(&lib, "Vision.dll", "rect")?,
                match_selected_scale_begin: load_fn(
                    &lib,
                    "Vision.dll",
                    "matchTemplatesSelectedScaleBegin",
                )?,
                match_scales_begin: load_fn(&lib, "Vision.dll", "matchTemplatesScalesBegin")?,
                match_next: load_fn(&lib, "Vision.dll", "matchTemplateNext")?,
                match_end: load_fn(&lib, "Vision.dll", "matchTemplateEnd")?,
                get_most_color: load_fn(&lib, "Vision.dll", "getMostColor")?,
                inverted: load_fn(&lib, "Vision.dll", "inverted")?,
                _lib: lib,
            })
        }
    }

    /// 对应 `NativeMethods.containsRedDot(rect, path)`。
    pub fn contains_red_dot(&self, rect: Rect, image_path: &str) -> Point {
        let Ok(path) = std::ffi::CString::new(image_path) else {
            return Point::default();
        };
        // SAFETY: path 是以 NUL 结尾的 C 字符串，生命周期覆盖本次调用。
        unsafe { (self.contains_red_dot)(rect, path.as_ptr()) }
    }

    /// 对应 `NativeMethods.containsBlue(path)`。
    pub fn contains_blue(&self, image_path: &str) -> Point {
        let Ok(path) = std::ffi::CString::new(image_path) else {
            return Point::default();
        };
        // SAFETY: 同上。
        unsafe { (self.contains_blue)(path.as_ptr()) }
    }

    /// 对应 `NativeMethods.rect`。
    pub fn rect(&self, x: u32, y: u32, width: u32, height: u32) -> Rect {
        // SAFETY: 纯值构造，无指针参数。
        unsafe { (self.rect)(x, y, width, height) }
    }

    /// 对应 `NativeMethods.matchTemplatesSelectedScaleBegin`。
    #[allow(dead_code)] // 单尺度调试用；正常匹配走 `match_scales_begin`（一次载图试多个倍数）
    pub fn match_selected_scale_begin(
        &self,
        image_path: &str,
        template_path: &str,
        tolerance: i32,
        max_count: i32,
        scale: f32,
    ) -> i32 {
        let (Ok(image), Ok(template)) = (
            std::ffi::CString::new(image_path),
            std::ffi::CString::new(template_path),
        ) else {
            return -2;
        };
        // SAFETY: 同上。
        unsafe {
            (self.match_selected_scale_begin)(
                image.as_ptr(),
                template.as_ptr(),
                tolerance,
                max_count,
                scale,
            )
        }
    }

    /// 对应 `NativeMethods.matchTemplatesScalesBegin`：一次调用试完整张倍数表。
    ///
    /// 大图只解码一遍；按 `scales` 的顺序依次匹配，凑够 `max_count` 个就停。
    pub fn match_scales_begin(
        &self,
        image_path: &str,
        template_path: &str,
        tolerance: i32,
        max_count: i32,
        scales: &[f32],
    ) -> i32 {
        let (Ok(image), Ok(template)) = (
            std::ffi::CString::new(image_path),
            std::ffi::CString::new(template_path),
        ) else {
            return -2;
        };
        if scales.is_empty() || scales.len() > i32::MAX as usize {
            return -4;
        }
        // SAFETY: 两个 C 字符串 + 切片指针的生命周期都覆盖本次调用，`scales.len()` 与指针配套。
        unsafe {
            (self.match_scales_begin)(
                image.as_ptr(),
                template.as_ptr(),
                tolerance,
                max_count,
                scales.as_ptr(),
                scales.len() as i32,
            )
        }
    }

    /// 对应 `NativeMethods.matchTemplateNext`。
    pub fn match_next(&self, index: i32) -> Point {
        // SAFETY: 纯值调用；索引由调用方按 DLL 返回的数量约束。
        unsafe { (self.match_next)(index) }
    }

    /// 对应 `NativeMethods.matchTemplateEnd`。
    pub fn match_end(&self) {
        // SAFETY: 释放 DLL 内部匹配上下文，与 Begin 成对调用。
        unsafe { (self.match_end)() }
    }

    /// 对应 `NativeMethods.getMostColor(path, resize)`：整张图里出现次数最多的颜色。
    ///
    /// `resize` 是采样比例（0~1），图片加载失败时 DLL 返回全 0。
    pub fn get_most_color(&self, image_path: &str, resize: f32) -> Color {
        let Ok(path) = std::ffi::CString::new(image_path) else {
            return Color::default();
        };
        // SAFETY: path 以 NUL 结尾，生命周期覆盖本次调用。
        unsafe { (self.get_most_color)(path.as_ptr(), resize) }
    }

    /// 对应 `NativeMethods.inverted(path)`：把图片反色（RGB）后原地写回。
    pub fn invert_image(&self, image_path: &str) -> bool {
        let Ok(path) = std::ffi::CString::new(image_path) else {
            return false;
        };
        // SAFETY: 同上。
        unsafe { (self.inverted)(path.as_ptr()) }
    }
}

// --- ScreenCapture.dll ---

type ScreenshotFn = unsafe extern "C" fn(i32, i32, i32, i32) -> i32;
type FullScreenshotFn = unsafe extern "C" fn() -> i32;

/// `ScreenCapture.dll`：抓屏到 `screenshot.png`。
pub struct ScreenCapture {
    screenshot: ScreenshotFn,
    full_screenshot: FullScreenshotFn,
    _lib: Library,
}

impl ScreenCapture {
    fn load() -> Result<Self, String> {
        let lib = open_library("ScreenCapture.dll")?;
        // SAFETY: 签名与 ScreenCapture/dllmain.cpp 的导出一致。
        unsafe {
            Ok(Self {
                screenshot: load_fn(&lib, "ScreenCapture.dll", "screenshot")?,
                full_screenshot: load_fn(&lib, "ScreenCapture.dll", "fullScreenshot")?,
                _lib: lib,
            })
        }
    }

    /// 对应 `NativeMethods.screenshot`。返回 1 表示失败。
    pub fn screenshot(&self, x: i32, y: i32, width: i32, height: i32) -> i32 {
        // SAFETY: 纯值调用。
        unsafe { (self.screenshot)(x, y, width, height) }
    }

    /// 对应 `NativeMethods.fullScreenshot`。返回 1 表示失败。
    pub fn full_screenshot(&self) -> i32 {
        // SAFETY: 纯值调用。
        unsafe { (self.full_screenshot)() }
    }
}

// --- uploadFile.dll ---

type UploadFn = unsafe extern "C" fn() -> i32;
type EscapeFn = unsafe extern "C" fn();
type UploadSelectedImageFn = unsafe extern "C" fn(*const u16) -> i32;
type UploadSelectedFilesFn = unsafe extern "C" fn(*const *const u16, usize) -> i32;
type WaitForDialogFn = unsafe extern "C" fn(bool, i32) -> bool;

/// `uploadFile.dll`：在"请选择"文件对话框里填路径并确认。
pub struct UploadFile {
    upload: UploadFn,
    escape: EscapeFn,
    upload_selected_image: UploadSelectedImageFn,
    upload_selected_files: UploadSelectedFilesFn,
    wait_for_dialog: WaitForDialogFn,
    _lib: Library,
}

impl UploadFile {
    fn load() -> Result<Self, String> {
        let lib = open_library("uploadFile.dll")?;
        // SAFETY: 签名与 uploadFile/dllmain.cpp 的导出一致。
        unsafe {
            Ok(Self {
                upload: load_fn(&lib, "uploadFile.dll", "upload")?,
                escape: load_fn(&lib, "uploadFile.dll", "escape")?,
                upload_selected_image: load_fn(&lib, "uploadFile.dll", "uploadSelectedImage")?,
                upload_selected_files: load_fn(&lib, "uploadFile.dll", "uploadSelectedFiles")?,
                wait_for_dialog: load_fn(&lib, "uploadFile.dll", "waitForDialog")?,
                _lib: lib,
            })
        }
    }

    /// 对应 `Upload.upload()`：从 `./Images` 随机挑一张图上传。
    pub fn upload(&self) -> i32 {
        // SAFETY: 纯值调用。
        unsafe { (self.upload)() }
    }

    /// 对应 `Upload.escape()`：关掉文件选择对话框。
    pub fn escape(&self) {
        // SAFETY: 纯值调用。
        unsafe { (self.escape)() }
    }

    /// 对应 `GUIOperation.UploadSelectedFile(file)`。
    ///
    /// C 侧签名是 `wchar_t*`，所以要传 UTF-16 且以 NUL 结尾。
    pub fn upload_selected_image(&self, file: &str) -> i32 {
        let mut wide: Vec<u16> = file.encode_utf16().collect();
        wide.push(0);
        // SAFETY: wide 以 0 结尾，生命周期覆盖本次调用。
        unsafe { (self.upload_selected_image)(wide.as_ptr()) }
    }

    /// 对应 C 侧 `int uploadSelectedFiles(const wchar_t** filenames, size_t count)`。
    ///
    /// 每个路径都转成以 NUL 结尾的 UTF-16，再把指针数组交给 DLL；DLL 会自己
    /// 填写“请选择”文件对话框并点“打开”。
    pub fn upload_selected_files(&self, files: &[String]) -> i32 {
        if files.is_empty() {
            return 0;
        }
        let wide_files: Vec<Vec<u16>> = files
            .iter()
            .map(|file| {
                let mut wide: Vec<u16> = file.encode_utf16().collect();
                wide.push(0);
                wide
            })
            .collect();
        let pointers: Vec<*const u16> = wide_files.iter().map(|file| file.as_ptr()).collect();
        // SAFETY: wide_files 和 pointers 在调用期间都存活；每个元素以 0 结尾。
        unsafe { (self.upload_selected_files)(pointers.as_ptr(), pointers.len()) }
    }

    /// 等待标题包含“请选择”的文件对话框出现（`should_exist = true`）或关闭
    /// （`should_exist = false`）。超时返回 `false`。
    pub fn wait_for_dialog(&self, should_exist: bool, timeout_ms: i32) -> bool {
        // SAFETY: 参数与 uploadFile/dllmain.cpp 的导出签名一致。
        unsafe { (self.wait_for_dialog)(should_exist, timeout_ms) }
    }
}

// --- audio.dll ---

/// C 侧：`bool playSound2(const char* file)`。
type PlaySoundFn = unsafe extern "C" fn(*const std::ffi::c_char) -> bool;

/// `audio.dll`：阻塞式播放一个音频文件（底层 miniaudio，wav/mp3/flac 都认）。
pub struct AudioDll {
    play_sound: PlaySoundFn,
    _lib: Library,
}

impl AudioDll {
    fn load() -> Result<Self, String> {
        let lib = open_library("audio.dll")?;
        // SAFETY: 签名与 `audio/dllmain.cpp` 的 `bool playSound2(const char*)` 一致。
        unsafe {
            Ok(Self {
                play_sound: load_fn(&lib, "audio.dll", "playSound2")?,
                _lib: lib,
            })
        }
    }

    /// 对应 `playSound2`：**阻塞**播放，声音播完才返回；加载或播放失败返回 `false`。
    pub fn play_sound(&self, file: &str) -> bool {
        let Ok(path) = std::ffi::CString::new(file) else {
            return false;
        };
        // SAFETY: path 以 NUL 结尾，生命周期覆盖本次调用。
        unsafe { (self.play_sound)(path.as_ptr()) }
    }
}

// --- Focus2.dll ---

/// C 侧：`int focus(wchar_t* window_name, bool always_on_top)`。
type FocusFn = unsafe extern "C" fn(*const u16, bool) -> i32;

/// `Focus2.dll`：把指定标题的窗口置顶/取消置顶并设成配置里的尺寸。
pub struct FocusQqWindow {
    focus: FocusFn,
    _lib: Library,
}

impl FocusQqWindow {
    fn load() -> Result<Self, String> {
        let lib = open_library("Focus2.dll")?;
        // SAFETY: `focus` 的 C 侧签名是 `int focus(wchar_t*, bool)`。
        unsafe {
            Ok(Self {
                focus: load_fn(&lib, "Focus2.dll", "focus")?,
                _lib: lib,
            })
        }
    }

    /// 对应 `Focus.focus(windowName, flag)`。
    ///
    /// 窗口标题要以 NUL 结尾的 UTF-16 传过去（C 侧是 `std::wstring`，按 `wchar_t*` 收）。
    /// 空标题会被 DLL 直接拒绝（返回 1，什么都不做）；命中时返回 0。
    ///
    /// 命中的窗口标题既可以是 `window_name` 本身，也可以是 Sandboxie 沙盒里的
    /// `[#] <window_name> [#]` —— 这是 DLL 内部拼的，调用方不用管。
    pub fn focus(&self, window_name: &str, always_on_top: bool) -> i32 {
        let mut wide: Vec<u16> = window_name.encode_utf16().collect();
        wide.push(0);
        // SAFETY: wide 以 0 结尾，生命周期覆盖本次调用。
        unsafe { (self.focus)(wide.as_ptr(), always_on_top) }
    }
}

// --- 全局实例 ---

/// 加载失败时直接终止进程，与 C# 版抛未捕获异常的可见结果一致，但错误信息更明确。
fn load_or_exit<T>(result: Result<T, String>) -> T {
    match result {
        Ok(value) => value,
        Err(message) => {
            log::error(message);
            std::process::exit(1);
        }
    }
}

macro_rules! lazy_library {
    ($name:ident, $ty:ty, $loader:expr, $doc:literal) => {
        #[doc = $doc]
        pub fn $name() -> &'static $ty {
            static INSTANCE: OnceLock<$ty> = OnceLock::new();
            INSTANCE.get_or_init(|| load_or_exit($loader))
        }
    };
}

lazy_library!(
    input_event,
    InputEvent,
    InputEvent::load(),
    "全局 `InputEvent.dll` 实例。"
);
lazy_library!(
    vision_dll,
    VisionDll,
    VisionDll::load(),
    "全局 `Vision.dll` 实例。"
);
lazy_library!(
    screen_capture,
    ScreenCapture,
    ScreenCapture::load(),
    "全局 `ScreenCapture.dll` 实例。"
);
lazy_library!(
    upload_file,
    UploadFile,
    UploadFile::load(),
    "全局 `uploadFile.dll` 实例。"
);
lazy_library!(
    focus_qq_window,
    FocusQqWindow,
    FocusQqWindow::load(),
    "全局 `Focus2.dll` 实例。"
);

lazy_library!(
    audio_dll,
    AudioDll,
    AudioDll::load(),
    "全局 `audio.dll` 实例。"
);

#[cfg(test)]
mod tests {
    use super::*;

    /// 逐一解析五个 DLL 的全部导出函数。
    ///
    /// 找不到 DLL 时自动跳过（例如在没拷贝原生依赖的开发机上跑 `cargo test`），
    /// 把 DLL 放到 `qqpilot5/` 或可执行文件旁边即可真正生效。
    #[test]
    fn every_export_resolves_against_real_dlls() {
        if find_dll("Vision.dll").is_err() {
            eprintln!("跳过：当前目录没有原生 DLL，无法校验导出函数");
            return;
        }

        InputEvent::load().expect("InputEvent.dll 导出函数缺失");
        VisionDll::load().expect("Vision.dll 导出函数缺失");
        ScreenCapture::load().expect("ScreenCapture.dll 导出函数缺失");
        UploadFile::load().expect("uploadFile.dll 导出函数缺失");
        FocusQqWindow::load().expect("Focus2.dll 导出函数缺失");
        AudioDll::load().expect("audio.dll 导出函数缺失");
    }

    /// `focus` 的 C 侧签名是 `int focus(wchar_t*, bool)`：空标题会被直接拒掉（返回 1）。
    ///
    /// 这条是"少传一个参数"的回归测试：按旧的 `int focus(bool)` 调，第一个参数会被
    /// DLL 当成 `wchar_t*` 解引用，直接崩在 `std::wstring` 的赋值里。
    /// 传空标题时 DLL 读完参数就返回，不会碰任何窗口，所以随便跑都安全；
    /// 传真标题会去改真实窗口的尺寸/置顶状态，测试里不能那么干。
    #[test]
    fn focus_rejects_an_empty_window_name() {
        if find_dll("Focus2.dll").is_err() {
            eprintln!("跳过：当前目录没有 Focus2.dll");
            return;
        }
        let focus = FocusQqWindow::load().expect("Focus2.dll 导出函数缺失");

        // 空字符串（以及只有 NUL 的那种）都应该走"不干活"的分支。
        // 返回 0 通常说明手上是旧版 DLL（签名还是 `int focus(bool)`）——
        // 那种情况下第一个参数会被当成 `wchar_t*` 解引用，行为完全不可信。
        assert_eq!(
            focus.focus("", true),
            1,
            "空标题应该被拒绝；返回值不是 1 一般是 Focus2.dll 太旧，\
             重新编译 VisionQQ_C/FocusQQWindow2 再试"
        );
        assert_eq!(focus.focus("", false), 1, "同上");
    }

    /// `keyDown` / `keyUp` 可以单独调用（按住不放，再弹起）。
    ///
    /// 用 F24（`0x87`）——绝大多数键盘上没有这个键，注入后不会影响任何程序；
    /// `press` 是"按下+弹起"一次，这两个则是分开的两步，用来按住修饰键。
    #[test]
    fn key_down_and_key_up_work() {
        if find_dll("InputEvent.dll").is_err() {
            eprintln!("跳过：当前目录没有 InputEvent.dll");
            return;
        }
        let input = InputEvent::load().expect("InputEvent.dll 导出函数缺失");

        const VK_F24: u16 = 0x87;
        assert!(input.key_down(VK_F24), "keyDown(F24) 失败");
        assert!(input.key_up(VK_F24), "keyUp(F24) 失败");
    }

    #[test]
    fn point_and_rect_match_the_c_layout() {
        assert_eq!(std::mem::size_of::<Point>(), 8);
        assert_eq!(std::mem::size_of::<Rect>(), 16);
        assert_eq!(std::mem::align_of::<Point>(), 4);
    }

    /// 校验 Win64 下"按值返回结构体"的 ABI：`rect()` 必须原样回传四个字段。
    #[test]
    fn struct_return_matches_the_win64_abi() {
        if find_dll("Vision.dll").is_err() {
            eprintln!("跳过：当前目录没有 Vision.dll");
            return;
        }
        let vision = VisionDll::load().expect("Vision.dll 加载失败");
        let rect = vision.rect(1, 2, 3, 4);
        assert_eq!((rect.left, rect.top, rect.right, rect.bottom), (1, 2, 3, 4));
    }

    /// `getVkKey` 读的是 C 字符串，必须传 NUL 结尾的 `char*`。
    /// （C# 版直接把 `Encoding.ASCII.GetBytes()` 的数组指针递过去，并没有保证结尾是 0。）
    #[test]
    fn get_vk_key_reads_a_nul_terminated_c_string() {
        if find_dll("InputEvent.dll").is_err() {
            eprintln!("跳过：当前目录没有 InputEvent.dll");
            return;
        }
        let input = InputEvent::load().expect("InputEvent.dll 加载失败");

        assert_eq!(input.get_vk_key("TAB"), 0x09); // VK_TAB
        assert_eq!(input.get_vk_key("CTRL"), 0x11); // VK_CONTROL
        assert_eq!(input.get_vk_key("ENTER"), 0x0D); // VK_RETURN
        assert_eq!(input.get_vk_key("c"), 0x43); // 单字符按大写字母返回
        assert_eq!(input.get_vk_key("NOPE"), 0); // 未知键名
    }
}
