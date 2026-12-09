//! `config.ini` 里这个工具需要的几项：窗口宽高和缩放。
//!
//! 坐标口径和 qqpilot5 一致：
//!
//! ```text
//! 实际像素 = 相对坐标 × (width × scale, height × scale)
//! ```
//!
//! 也就是把相对矩形当成"QQ 窗口内部的相对位置"，并假定窗口左上角在屏幕 (0,0)。

use std::path::Path;

use configparser::ini::Ini;

/// 配置文件里的节名。
const GENERAL: &str = "general";
const DLL: &str = "dll";

/// 与 qqpilot5 / option3 一致的出厂值。
const DEFAULT_WIDTH: i32 = 1285;
const DEFAULT_HEIGHT: i32 = 720;
const DEFAULT_SCALE: f64 = 1.0;
const API_KEY_ENV_STR: &str = "GET_CHAT_NAME_API_KEY";
const MODELNAME: &str = "modelName";
const SERVERURL: &str = "serverUrl";
const APIKEY: &str = "apiKey";
const API_PROTOCOL: &str = "api";
const OCR_LANGUAGE: &str = "ocrLanguage";

const DLL_MODEL_PATH: &str = "modelPath";
const DLL_MODEL_DET: &str = "det";
const DLL_MODEL_CLS: &str = "cls";
const DLL_MODEL_REC: &str = "rec";
const DLL_MODEL_KEYS: &str = "keys";
/// 界面换算要用的配置。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    /// 窗口宽度（逻辑像素）。
    pub width: i32,
    /// 窗口高度（逻辑像素）。
    pub height: i32,
    /// DPI 缩放（1.0 = 100%）。
    pub scale: f64,
}

/// 截图交给谁识别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ApiProtocol {
    /// `api = cc`：OpenAI 兼容的 Chat Completion 接口，让多模态模型做 OCR。
    #[default]
    ChatCompletion,
    /// `api = umiocr`：本机 Umi-OCR 的 HTTP 接口（`POST /api/ocr`）。
    UmiOcr,
    /// `api = dll`：本机 `RapidOCR-json.dll`，离线识别，不需要网络和外部进程。
    Dll,
}

impl ApiProtocol {
    /// 配置文件里的写法 → 枚举。大小写和 `-`、`_`、空格都不敏感。
    pub fn parse(value: &str) -> Option<Self> {
        let normalized: String = value
            .chars()
            .filter(|ch| !matches!(ch, '-' | '_' | ' '))
            .collect::<String>()
            .to_ascii_lowercase();
        match normalized.as_str() {
            "cc" | "chatcompletion" => Some(Self::ChatCompletion),
            "umiocr" | "umi" => Some(Self::UmiOcr),
            "dll" | "rapidocr" => Some(Self::Dll),
            _ => None,
        }
    }

    /// 写回配置文件时的写法。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ChatCompletion => "cc",
            Self::UmiOcr => "umiocr",
            Self::Dll => "dll",
        }
    }
}

impl std::fmt::Display for ApiProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConfigOCR {
    /// Chat Completion 用的模型名。`api = umiocr` 时用不到，可以留空。
    pub model_name: String,
    pub api_key: String,
    /// Chat Completion 的接口地址，或 Umi-OCR 服务的地址（如 `http://localhost:1224`）。
    pub server_url: String,
    pub api: ApiProtocol,
    /// 可选：Umi-OCR 的 `ocr.language` 参数。留空则不发，由 Umi-OCR 用默认语言。
    pub ocr_language: Option<String>,
    pub config_ocr_dll: Option<ConfigOCRDll>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigOCRDll {
    /// 模型所在目录，可以是相对路径（相对当前目录）或绝对路径。
    pub model_path: String,
    pub det: String,
    pub cls: String,
    pub rec: String,
    pub keys: String,
}
impl ConfigOCRDll {
    pub fn new(model_path: String, det: String, cls: String, rec: String, keys: String) -> Self {
        Self {
            model_path,
            det,
            cls,
            rec,
            keys,
        }
    }

    /// 读 `[dll]` 段，缺项回落到默认值。
    pub fn load(ini: &Ini) -> Self {
        let default = Self::default();
        Self::new(
            ini.get(DLL, DLL_MODEL_PATH).unwrap_or(default.model_path),
            ini.get(DLL, DLL_MODEL_DET).unwrap_or(default.det),
            ini.get(DLL, DLL_MODEL_CLS).unwrap_or(default.cls),
            ini.get(DLL, DLL_MODEL_REC).unwrap_or(default.rec),
            ini.get(DLL, DLL_MODEL_KEYS).unwrap_or(default.keys),
        )
    }

    /// 把 `[dll]` 里的一个文件名拼成 DLL 要的完整路径。
    ///
    /// DLL 的 `OCRCreateEngine` 要的是 4 个文件的**完整路径**，只给文件名会加载失败；
    /// 但已经带目录的写法（`models\\x.onnx`、`D:\\…\\x.onnx`）原样保留。
    pub fn resolve(&self, name: &str) -> String {
        let file = Path::new(name);
        let model_path = self.model_path.trim();
        if file.is_absolute() || model_path.is_empty() || file.components().count() > 1 {
            name.to_string()
        } else {
            Path::new(model_path)
                .join(file)
                .to_string_lossy()
                .into_owned()
        }
    }

    /// 4 个模型文件的完整路径：det / cls / rec / keys。
    pub fn model_paths(&self) -> [String; 4] {
        [
            self.resolve(&self.det),
            self.resolve(&self.cls),
            self.resolve(&self.rec),
            self.resolve(&self.keys),
        ]
    }
}
impl Default for Config {
    fn default() -> Self {
        Self {
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            scale: DEFAULT_SCALE,
        }
    }
}
impl Default for ConfigOCR {
    fn default() -> Self {
        Self {
            model_name: String::from("model Name"),
            api_key: String::from("sk-1*******************************2"),
            server_url: String::from("https://example.com/v1"),
            api: ApiProtocol::default(),
            ocr_language: None,
            config_ocr_dll: None,
        }
    }
}
impl Default for ConfigOCRDll {
    fn default() -> Self {
        Self {
            model_path: String::from(".\\models"),
            det: String::from("ch_PP-OCRv4_det_infer.onnx"),
            cls: String::from("ch_ppocr_mobile_v2.0_cls_infer.onnx"),
            rec: String::from("rec_ch_PP-OCRv4_infer.onnx"),
            keys: String::from("dict_chinese.txt"),
        }
    }
}
impl ConfigOCR {
    pub fn to_ini(&self, path: &str) -> Result<(), Box<dyn std::error::Error>> {
        let mut config = Ini::new();
        config.set(GENERAL, MODELNAME, Some(self.model_name.clone()));
        config.set(GENERAL, APIKEY, Some(self.api_key.clone()));
        config.set(GENERAL, SERVERURL, Some(self.server_url.clone()));
        config.set(GENERAL, API_PROTOCOL, Some(self.api.as_str().to_string()));
        if let Some(language) = self
            .ocr_language
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            config.set(GENERAL, OCR_LANGUAGE, Some(language.to_string()));
        }
        if self.api == ApiProtocol::Dll {
            let dll = self.config_ocr_dll.clone().unwrap_or_default();
            config.set(DLL, DLL_MODEL_PATH, Some(dll.model_path));
            config.set(DLL, DLL_MODEL_DET, Some(dll.det));
            config.set(DLL, DLL_MODEL_CLS, Some(dll.cls));
            config.set(DLL, DLL_MODEL_REC, Some(dll.rec));
            config.set(DLL, DLL_MODEL_KEYS, Some(dll.keys));
        }
        let write_options = configparser::ini::WriteOptions::new_with_params(true, 2, 1);
        config.pretty_write(path, &write_options)?;
        Ok(())
    }
}
impl ConfigOCR {
    pub fn load(path: &Path) -> Self {
        let mut ini = Ini::new();
        let _ = ini.load(path);
        // modelName 只有 api=cc 时才用得到，umiocr 可以整条省略。
        let model_name = ini.get(GENERAL, MODELNAME).unwrap_or_default();

        // serverUrl 只有 cc / umiocr 用得到，dll 可以整条省略（用时再校验）。
        let server_url = ini.get(GENERAL, SERVERURL).unwrap_or_default();

        let api_key = ini
            .get(GENERAL, APIKEY)
            .filter(|value| !value.is_empty())
            .map(|value| {
                if value == "!INENV!" {
                    std::env::var(API_KEY_ENV_STR).unwrap_or(value)
                } else {
                    value
                }
            })
            .unwrap_or(String::from("None"));

        // 不写 `api` 时按老配置走 Chat Completion。
        let api_value = ini.get(GENERAL, API_PROTOCOL).unwrap_or_default();
        let api = match api_value.trim() {
            "" => ApiProtocol::default(),
            value => ApiProtocol::parse(value)
                .unwrap_or_else(|| panic!("`api` 配置无效：{value:?}，可选 cc、umiocr 或 dll")),
        };

        let ocr_language = ini
            .get(GENERAL, OCR_LANGUAGE)
            .filter(|value| !value.trim().is_empty());
        let config_ocr_dll = if api == ApiProtocol::Dll {
            Some(ConfigOCRDll::load(&ini))
        } else {
            None
        };
        Self {
            model_name,
            server_url,
            api_key,
            api,
            ocr_language,
            config_ocr_dll,
        }
    }
}

impl Config {
    /// 读配置文件。
    ///
    /// 文件不存在、键缺失、值写坏都回落到默认值 —— 与 qqpilot5 的行为一致，
    /// 这里不报错，只是让调用方拿到的永远是一组能用的数字。
    pub fn load(path: &Path) -> Self {
        let mut ini = Ini::new();
        let _ = ini.load(path);
        let default = Self::default();

        let width = ini
            .get(GENERAL, "width")
            .and_then(|value| value.trim().parse::<i32>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(default.width);
        let height = ini
            .get(GENERAL, "height")
            .and_then(|value| value.trim().parse::<i32>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(default.height);
        let scale = ini
            .get(GENERAL, "scale")
            .and_then(|value| value.trim().parse::<f64>().ok())
            .filter(|value| *value > 0.0)
            .unwrap_or(default.scale);

        Self {
            width,
            height,
            scale,
        }
    }

    /// 实际像素尺寸：`(width × scale, height × scale)`。
    pub fn pixel_size(&self) -> (f64, f64) {
        (
            self.width as f64 * self.scale,
            self.height as f64 * self.scale,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试用的临时目录：放 `target/test-tmp` 而不是 %TEMP%（有的机器不让写 %TEMP%）。
    fn temp_file(name: &str, content: &str) -> std::path::PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-tmp");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn missing_file_uses_defaults() {
        let config = Config::load(Path::new("this-file-does-not-exist.ini"));
        assert_eq!(config, Config::default());
    }

    #[test]
    fn reads_width_height_and_scale() {
        let path = temp_file(
            "lr-ok.ini",
            "[general]\nwidth = 1285\nheight = 720\nscale = 1.5\n",
        );
        let config = Config::load(&path);
        assert_eq!(config.width, 1285);
        assert_eq!(config.height, 720);
        assert!((config.scale - 1.5).abs() < 1e-9);
        assert_eq!(config.pixel_size(), (1927.5, 1080.0));
    }

    #[test]
    fn broken_values_fall_back() {
        let path = temp_file(
            "lr-broken.ini",
            "[general]\nwidth = abc\nheight = -5\nscale = 0\n",
        );
        let config = Config::load(&path);
        assert_eq!(config, Config::default());
    }

    #[test]
    fn other_sections_do_not_leak_in() {
        let path = temp_file("lr-section.ini", "[other]\nwidth = 999\nscale = 2\n");
        let config = Config::load(&path);
        assert_eq!(config, Config::default());
    }
    static CHANGING_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[test]
    fn api_key_in_env() {
        let _guard = CHANGING_ENV.lock().unwrap();
        unsafe { std::env::set_var(API_KEY_ENV_STR, "12312312") };
        let path = temp_file(
            "api-key.ini",
            "[general]\nmodelName = abc\nserverUrl = d\napiKey=!INENV!\n",
        );
        let config = ConfigOCR::load(&path);
        assert_eq!(config.api_key, "12312312");
    }
    #[test]
    fn api_key_in_config() {
        let _guard = CHANGING_ENV.lock().unwrap();
        unsafe { std::env::set_var(API_KEY_ENV_STR, "12312312") };
        let path = temp_file(
            "api-key.ini",
            "[general]\nmodelName = abc\nserverUrl = d\napiKey=123456\n",
        );
        let config = ConfigOCR::load(&path);
        assert_eq!(config.api_key, "123456");
    }
    #[test]

    fn api_key_in_env_then_config() {
        let _guard = CHANGING_ENV.lock().unwrap();
        unsafe { std::env::set_var(API_KEY_ENV_STR, "12312312") };
        unsafe { std::env::remove_var(API_KEY_ENV_STR) };
        let path = temp_file(
            "api-key.ini",
            "[general]\nmodelName = abc\nserverUrl = d\napiKey=!INENV!\n",
        );
        let config = ConfigOCR::load(&path);
        assert_eq!(config.api_key, "!INENV!");
    }

    #[test]
    fn api_defaults_to_chat_completion() {
        let path = temp_file(
            "api-none.ini",
            "[general]\nmodelName = abc\nserverUrl = d\n",
        );
        let config = ConfigOCR::load(&path);
        assert_eq!(config.api, ApiProtocol::ChatCompletion);
        assert_eq!(config.api.as_str(), "cc");
        assert_eq!(config.ocr_language, None);
    }

    #[test]
    fn api_umiocr_is_recognized() {
        let path = temp_file(
            "api-umi.ini",
            "[general]\nserverUrl = http://localhost:1225\napi = Umi-OCR\nocrLanguage = 简体中文\n",
        );
        let config = ConfigOCR::load(&path);
        assert_eq!(config.api, ApiProtocol::UmiOcr);
        // umiocr 不需要模型名，整条 modelName 省略也能读
        assert_eq!(config.model_name, "");
        assert_eq!(config.ocr_language.as_deref(), Some("简体中文"));
    }

    #[test]
    fn api_aliases_are_normalized() {
        assert_eq!(ApiProtocol::parse("cc"), Some(ApiProtocol::ChatCompletion));
        assert_eq!(
            ApiProtocol::parse(" ChatCompletion "),
            Some(ApiProtocol::ChatCompletion)
        );
        assert_eq!(ApiProtocol::parse("umi_ocr"), Some(ApiProtocol::UmiOcr));
        assert_eq!(ApiProtocol::parse("UMI"), Some(ApiProtocol::UmiOcr));
        assert_eq!(ApiProtocol::parse("paddle"), None);
    }

    #[test]
    #[should_panic(expected = "可选 cc、umiocr 或 dll")]
    fn unknown_api_panics() {
        let path = temp_file("api-bad.ini", "[general]\nserverUrl = d\napi = paddle\n");
        let _ = ConfigOCR::load(&path);
    }

    #[test]
    fn to_ini_round_trip() {
        let config = ConfigOCR {
            model_name: String::from("m"),
            api_key: String::from("k"),
            server_url: String::from("http://localhost:1224"),
            api: ApiProtocol::UmiOcr,
            ocr_language: Some(String::from("简体中文")),
            config_ocr_dll: None,
        };
        let path = temp_file("round-trip.ini", "");
        config.to_ini(path.to_str().unwrap()).unwrap();
        assert_eq!(ConfigOCR::load(&path), config);
    }

    #[test]
    fn to_ini_omits_blank_language() {
        let config = ConfigOCR {
            ocr_language: Some(String::from("  ")),
            ..ConfigOCR::default()
        };
        let path = temp_file("blank-language.ini", "");
        config.to_ini(path.to_str().unwrap()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.to_lowercase().contains("ocrlanguage"), "{text}");
        assert_eq!(ConfigOCR::load(&path).api, ApiProtocol::ChatCompletion);
    }

    #[test]
    fn api_dll_reads_model_section() {
        let path = temp_file(
            "api-dll.ini",
            "[general]\nserverUrl = http://localhost:1224\napi = dll\n\n[dll]\nmodelPath = .\\models\ndet = det.onnx\n",
        );
        let config = ConfigOCR::load(&path);
        assert_eq!(config.api, ApiProtocol::Dll);
        let dll = config.config_ocr_dll.expect("api=dll 时必须读到 [dll] 段");
        assert_eq!(dll.model_path, ".\\models");
        assert_eq!(dll.det, "det.onnx");
        // 没写的项回落到默认值
        assert_eq!(dll.cls, ConfigOCRDll::default().cls);
        // 交给 DLL 的必须是完整路径，不能只是文件名
        assert_eq!(
            dll.model_paths()[0],
            Path::new(".\\models")
                .join("det.onnx")
                .to_string_lossy()
                .into_owned()
        );
    }

    #[test]
    fn api_dll_needs_no_server_url() {
        let path = temp_file(
            "api-dll-only.ini",
            "[general]\napi = dll\n\n[dll]\nmodelPath = .\\models\n",
        );
        let config = ConfigOCR::load(&path);
        assert_eq!(config.api, ApiProtocol::Dll);
        assert_eq!(config.server_url, "");
        assert!(config.config_ocr_dll.is_some());
    }

    #[test]
    fn api_dll_is_case_insensitive() {
        let path = temp_file(
            "api-dll-case.ini",
            "[general]\nserverUrl = d\napi = RapidOCR\n",
        );
        assert_eq!(ConfigOCR::load(&path).api, ApiProtocol::Dll);
    }

    #[test]
    fn other_apis_ignore_dll_section() {
        let path = temp_file(
            "api-cc-dll.ini",
            "[general]\nmodelName = m\nserverUrl = d\napi = cc\n\n[dll]\nmodelPath = x\n",
        );
        assert_eq!(ConfigOCR::load(&path).config_ocr_dll, None);
    }

    #[test]
    fn dll_model_paths_resolve() {
        let dll = ConfigOCRDll::new(
            String::from(".\\models"),
            String::from("det.onnx"),
            String::from("sub\\cls.onnx"),
            String::from("D:\\models\\rec.onnx"),
            String::from("dict_chinese.txt"),
        );
        // 只给文件名 → 拼上 modelPath
        assert_eq!(dll.resolve("det.onnx"), ".\\models\\det.onnx");
        // 已经带目录 / 绝对路径 → 原样保留
        assert_eq!(dll.resolve("sub\\cls.onnx"), "sub\\cls.onnx");
        assert_eq!(dll.resolve("D:\\models\\rec.onnx"), "D:\\models\\rec.onnx");
        // modelPath 为空 → 原样保留
        let no_dir = ConfigOCRDll::new(
            String::new(),
            String::from("det.onnx"),
            String::from("cls.onnx"),
            String::from("rec.onnx"),
            String::from("keys.txt"),
        );
        assert_eq!(no_dir.model_paths()[0], "det.onnx");
    }

    #[test]
    fn to_ini_writes_dll_section() {
        let config = ConfigOCR {
            api: ApiProtocol::Dll,
            config_ocr_dll: Some(ConfigOCRDll::default()),
            ..ConfigOCR::default()
        };
        let path = temp_file("dll-round-trip.ini", "");
        config.to_ini(path.to_str().unwrap()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.to_lowercase().contains("[dll]"), "{text}");
        assert!(text.to_lowercase().contains("modelpath"), "{text}");
        let loaded = ConfigOCR::load(&path);
        assert_eq!(loaded.api, ApiProtocol::Dll);
        assert_eq!(loaded.config_ocr_dll, Some(ConfigOCRDll::default()));
    }
}
