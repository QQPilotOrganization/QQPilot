//! 统一配置模块。
//!
//! QQPilot4 (C#) 把这几个文件散落在四个地方各自解析：
//!   * `Program.Main`      —— width / height / scale / scroll / withimage / autologin / ...
//!   * `GUIOperation.Init` —— scroll / autofocusing（与上面重复读一次 config.ini）
//!   * `Vision` 静态构造器 —— width / height / scale（第三次读 config.ini）
//!   * `Answer` 构造函数   —— modelname / server_url / api_key / extra.json / system.txt
//!
//! 这里合并成"一次加载、一个类型"，后续要加/改配置项只需要动这一个文件：
//!   1. 在 [`Config`] 里加字段；
//!   2. 在 [`Config::default`] 里写出厂默认值；
//!   3. 在 [`Config::load`] 里加一行读取。

use std::fmt::Display;
use std::fs;
use std::path::Path;
use std::str::FromStr;
use std::sync::OnceLock;

use configparser::ini::Ini;
use serde_json::{Map, Value};

use crate::localization;
use crate::log::{self, Level};

/// config.ini 的位置（相对于进程当前工作目录，与 C# 版一致）。
pub const CONFIG_FILE: &str = "config.ini";
/// 附加请求参数文件。
pub const EXTRA_FILE: &str = "extra.json";
/// 系统提示词文件。
pub const SYSTEM_PROMPT_FILE: &str = "system.txt";

/// config.ini 里的节名。
const SECTION: &str = "general";

/// 全部运行时配置。
#[derive(Debug, Clone)]
pub struct Config {
    // --- 窗口 / 坐标 ---
    /// config.ini 的 version，仅用于启动时打印。
    pub version: String,
    /// 自己的角色名，用于判断聊天记录里哪条消息是自己发的。
    pub name: String,
    /// 窗口逻辑宽度。
    pub width: i32,
    /// 窗口逻辑高度。
    pub height: i32,
    /// DPI 缩放系数（由 ScaleToINI.exe 写入）。
    pub scale: f32,

    // --- 交互节奏 ---
    /// 拖拽后等待的秒数。
    pub scroll: i32,
    /// 发送前按 Tab 的次数。
    pub tab_times: i32,

    // --- 行为开关 ---
    /// 是否允许发送图片。
    pub with_image: bool,
    /// 启动时是否尝试自动登录。
    pub auto_login: bool,
    /// 是否让 QQ 窗口保持置顶。
    pub auto_focusing: bool,
    /// 是否用 @ 区域代替聊天列表检测红点。
    pub at_detect: bool,
    /// 发送图片的百分比概率（0-100）。
    pub send_image_possibility: i32,

    // --- 模型 / 接口 ---
    /// 模型是否支持图片输入。
    pub is_vision_model: bool,
    /// 单次请求最多携带的图片数量。
    pub max_image_count: usize,
    /// 模型名。
    pub model_name: String,
    /// 接口地址：`builtin` / `ollama` / 自定义 base url。
    pub server_url: String,
    /// Bearer Token。
    pub api_key: String,
    /// HTTP 超时秒数。
    pub remote_server_timeout: u64,
    /// 强制使用 Ollama `/api/chat` 协议。
    pub force_ollama_api: bool,
    // --- 原本读自独立文件的内容，一并集中到这里 ---
    /// system.txt 的内容。
    pub system_prompt: String,
    /// extra.json 的内容，会合并进请求体。
    pub extra: Map<String, Value>,

    pub sleep: u32,
    pub mouse_smooth_move: bool,
    /// 点击时是否加随机偏移（避免每次都点同一个像素）。
    pub random_offset: bool,
    /// 普通点击的随机偏移幅度：上下左右各最多这么多像素。
    pub random_offset_max: u32,
    /// 红点点击往左上角偏移的幅度：最多这么多像素。
    pub red_dot_offset: u32,
    /// 最大输出，输出到此换行开始下一轮输出
    pub max_output: u16,
    /// 模拟输出速度，逐字复制粘贴
    pub simulate_output_speed: bool,
    /// 休息时间表，结构(1,2,3,4,5)以下小时不工作
    pub rest_schedule: String,
    /// 模板匹配失败后使用1.4的tab选取
    pub tab_after_match_template_failed: bool,
    /// 环境变量的api-key
    pub api_key_in_env: bool,

    /// 允许远程图片
    pub remote_images: bool,
    /// 允许远程音频
    pub remote_audios: bool,
    /// 允许远程文件
    pub remote_files: bool,

    /// 答案为空必定上传图片，要求打开包含图片
    pub upload_image_when_answer_is_none: bool,

    /// 发送上一次回复至今的日志
    pub send_log: bool,

    /// 解析LLM幻觉导致的结构化输出
    pub deserialized_structured_output_caused_by_illusions: bool,

    /// 启用无障碍树模式：红点、复制按钮和自身昵称改从 UI Automation 树读取。
    pub accessibility_tree: bool,
    /// 无障碍模式下直接用 UIA 的 InvokePattern/ScrollItemPattern 触发元素，不用鼠标点击。
    pub accessibility_direct_action: bool,
    /// 无障碍模式下，框选时用真实用户名维护“消息文字 -> 用户名”对应表（尽力而为）。
    pub accessibility_best_effort_usernames: bool,
    /// 快速模式：不拖选复制，只从无障碍树读取文本消息。
    pub accessibility_fast_mode: bool,
    /// 将当前聊天名称追加到提示词结尾。
    pub accessibility_add_chat_name: bool,
    /// WebSocket 监听端口（仅 127.0.0.1）。
    pub websocket_port: u16,
}

impl Default for Config {
    /// 出厂默认值，与仓库里 config.ini 的取值保持一致。
    fn default() -> Self {
        Self {
            version: "latest".to_string(),
            name: String::new(),
            width: 1285,
            height: 720,
            scale: 1.0,
            scroll: 5,
            tab_times: 8,
            with_image: false,
            auto_login: false,
            auto_focusing: true,
            at_detect: false,
            send_image_possibility: 86,
            is_vision_model: true,
            max_image_count: 12,
            model_name: "qwen3.5:0.8b".to_string(),
            server_url: "builtin".to_string(),
            api_key: String::new(),
            remote_server_timeout: 300,
            force_ollama_api: false,
            system_prompt: String::new(),
            extra: Map::new(),
            sleep: 0,
            mouse_smooth_move: false,
            random_offset: true,
            random_offset_max: 10,
            red_dot_offset: 20,
            max_output: 500,
            simulate_output_speed: false,
            rest_schedule: String::from("0,1,2,3,4,5,6,7,8"),
            tab_after_match_template_failed: false,
            api_key_in_env: false,

            remote_images: true,
            remote_audios: false,
            remote_files: false,
            upload_image_when_answer_is_none: true,
            send_log: false,
            deserialized_structured_output_caused_by_illusions: true,
            accessibility_tree: true,
            accessibility_direct_action: true,
            accessibility_best_effort_usernames: false,
            accessibility_fast_mode: false,
            accessibility_add_chat_name: true,
            websocket_port: 8765,
        }
    }
}

impl Config {
    /// `server_url = websocket` 表示进入 WebSocket 服务器模式。
    pub fn is_websocket_mode(&self) -> bool {
        self.server_url.trim().eq_ignore_ascii_case("websocket")
    }

    /// 读取 config.ini / extra.json / system.txt。
    ///
    /// 缺失的键会回落到默认值并打一条 WARN，不会像 C# 版那样直接抛异常退出。
    pub fn load(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref();
        let mut ini = Ini::new();
        let translate = localization::load();
        if let Err(e) = ini.load(path.to_string_lossy().to_string()) {
            log::print_with(
                format!(
                    "{} {}: {e}",
                    localization::get(&translate, "error.config.readfailed"),
                    path.display()
                ),
                Level::Error,
            );
        }
        let d = Self::default();
        let api_key_in_env = get_bool(&ini, "api_key_in_env", d.api_key_in_env);
        Self {
            version: get_str(&ini, "version", &d.version),
            name: get_str(&ini, "name", &d.name),
            width: get_int(&ini, "width", d.width),
            height: get_int(&ini, "height", d.height),
            scale: get_num(&ini, "scale", d.scale),
            scroll: get_int(&ini, "scroll", d.scroll),
            tab_times: get_int(&ini, "tab_times", d.tab_times),
            with_image: get_bool(&ini, "withimage", d.with_image),
            auto_login: get_bool(&ini, "autologin", d.auto_login),
            auto_focusing: get_bool(&ini, "autofocusing", d.auto_focusing),
            at_detect: get_bool(&ini, "atdetect", d.at_detect),
            send_image_possibility: get_int(&ini, "sendimagepossibility", d.send_image_possibility),
            is_vision_model: get_bool(&ini, "isvisionmodel", d.is_vision_model),
            max_image_count: get_int(&ini, "maximagecount", d.max_image_count as i32).max(0)
                as usize,
            model_name: get_str(&ini, "modelname", &d.model_name),
            server_url: get_str(&ini, "server_url", &d.server_url),
            remote_server_timeout: get_int(
                &ini,
                "remote_server_timeout",
                d.remote_server_timeout as i32,
            )
            .max(1) as u64,
            force_ollama_api: get_bool(&ini, "forceollamaapi", d.force_ollama_api),
            system_prompt: load_system_prompt(SYSTEM_PROMPT_FILE),
            extra: load_extra(EXTRA_FILE),
            sleep: get_u32(&ini, "sleep", d.sleep),
            mouse_smooth_move: get_bool(&ini, "mouse_smooth_move", d.mouse_smooth_move),
            random_offset: get_bool(&ini, "random_offset", d.random_offset),
            random_offset_max: get_u32(&ini, "random_offset_max", d.random_offset_max),
            red_dot_offset: get_u32(&ini, "red_dot_offset", d.red_dot_offset),
            max_output: get_u16(&ini, "max_output", d.max_output).min(500),
            simulate_output_speed: get_bool(&ini, "simulate_output_speed", d.simulate_output_speed),
            rest_schedule: get_str(&ini, "rest_schedule", &d.rest_schedule),
            tab_after_match_template_failed: get_bool(
                &ini,
                "tab_after_match_template_failed",
                d.tab_after_match_template_failed,
            ),
            api_key_in_env,
            //apikey在这里设置完成了,程序中大部分情况下不会用到api_key_in_env的选项
            api_key: if !api_key_in_env {
                get_str(&ini, "api_key", &d.api_key)
            } else {
                std::env::var("QQPILOT_LLM_API_KEY").unwrap_or_else(|_| {
                    panic!(
                        "{}",
                        localization::get(&translate, "error.env.notfound.QQPILOT_LLM_API_KEY")
                    )
                })
            },

            remote_images: get_bool(&ini, "remote_images", d.remote_images),
            remote_audios: get_bool(&ini, "remote_audios", d.remote_audios),
            remote_files: get_bool(&ini, "remote_files", d.remote_files),
            upload_image_when_answer_is_none: get_bool(
                &ini,
                "upload_image_when_answer_is_none",
                d.upload_image_when_answer_is_none,
            ),
            send_log: get_bool(&ini, "send_log", d.send_log),
            deserialized_structured_output_caused_by_illusions: get_bool(
                &ini,
                "deserialized_structured_output_caused_by_illusions",
                d.deserialized_structured_output_caused_by_illusions,
            ),
            accessibility_tree: get_bool(&ini, "accessibility_tree", d.accessibility_tree),
            accessibility_direct_action: get_bool(
                &ini,
                "accessibility_direct_action",
                d.accessibility_direct_action,
            ),
            accessibility_best_effort_usernames: get_bool(
                &ini,
                "accessibility_best_effort_usernames",
                d.accessibility_best_effort_usernames,
            ),
            accessibility_fast_mode: get_bool(
                &ini,
                "accessibility_fast_mode",
                d.accessibility_fast_mode,
            ),
            accessibility_add_chat_name: get_bool(
                &ini,
                "accessibility_add_chat_name",
                d.accessibility_add_chat_name,
            ),
            websocket_port: get_u16(&ini, "websocket_port", d.websocket_port).max(1),
        }
    }
}

static CONFIG: OnceLock<Config> = OnceLock::new();

/// 加载配置（整个进程只真正读一次盘）；重复调用返回同一份。
pub fn init() -> &'static Config {
    CONFIG.get_or_init(|| Config::load(CONFIG_FILE))
}

/// [`init`] 的别名，供各处随手取用。
pub fn get() -> &'static Config {
    init()
}

/// 只在配置**已经加载完**时返回；加载过程中返回 `None`。
///
/// 给日志这种"配置加载期间也会被调用"的模块用：在 `get_or_init` 的闭包里再调
/// [`get`] 会重入 `OnceLock`，std 的实现会直接死锁。
pub fn try_get() -> Option<&'static Config> {
    CONFIG.get()
}

// --- INI 读取辅助 ---

/// 原样取出值：键不存在返回 `None`，`key =` 这种空值返回 `Some("")`。
fn raw(ini: &Ini, key: &str) -> Option<String> {
    ini.get(SECTION, key)
}

fn warn_missing(key: &str, default: &impl Display) {
    let translate = localization::load();
    let t = |k: &str| localization::get(&translate, k);
    log::print_with(
        format!(
            "{} {key}, {} {default}",
            t("warning.config.missingkey"),
            t("warning.config.usedefault")
        ),
        Level::Warn,
    );
}

fn get_str(ini: &Ini, key: &str, default: &str) -> String {
    match raw(ini, key) {
        Some(v) => v,
        None => {
            warn_missing(key, &default);
            default.to_string()
        }
    }
}

fn parse_or_warn<T: FromStr + Display>(key: &str, value: &str, default: T) -> T {
    match value.trim().parse::<T>() {
        Ok(v) => v,
        Err(_) => {
            let translate = localization::load();
            let t = |k: &str| localization::get(&translate, k);
            log::print_with(
                format!(
                    "{} {key}: {value:?}, {} {default}",
                    t("warning.config.badvalue"),
                    t("warning.config.usedefault")
                ),
                Level::Warn,
            );
            default
        }
    }
}
fn get_u32(ini: &Ini, key: &str, default: u32) -> u32 {
    match raw(ini, key) {
        Some(v) => parse_or_warn(key, &v, default),
        None => {
            warn_missing(key, &default);
            default
        }
    }
}
fn get_u16(ini: &Ini, key: &str, default: u16) -> u16 {
    match raw(ini, key) {
        Some(v) => parse_or_warn(key, &v, default),
        None => {
            warn_missing(key, &default);
            default
        }
    }
}
fn get_int(ini: &Ini, key: &str, default: i32) -> i32 {
    match raw(ini, key) {
        Some(v) => parse_or_warn(key, &v, default),
        None => {
            warn_missing(key, &default);
            default
        }
    }
}

fn get_num(ini: &Ini, key: &str, default: f32) -> f32 {
    match raw(ini, key) {
        Some(v) => parse_or_warn(key, &v, default),
        None => {
            warn_missing(key, &default);
            default
        }
    }
}

/// C# 版用 `value.Equals("true", OrdinalIgnoreCase)`，这里保持一致：
/// 只认 `true`/`TRUE`/`True`，`yes`/`1` 都算 false。
fn get_bool(ini: &Ini, key: &str, default: bool) -> bool {
    match raw(ini, key) {
        Some(v) => v.eq_ignore_ascii_case("true"),
        None => {
            warn_missing(key, &default);
            default
        }
    }
}

// --- 原本独立读取的两个文件 ---

/// 读取 system.txt，去掉 UTF-8 BOM（C# 的 `File.ReadAllText` 会自动去掉）。
fn load_system_prompt(path: &str) -> String {
    match fs::read_to_string(path) {
        Ok(s) => s.trim_start_matches('\u{feff}').to_string(),
        Err(_) => String::new(),
    }
}

/// 读取 extra.json 的顶层对象；文件缺失或格式错误时返回空表（与 C# 版一致，静默忽略）。
fn load_extra(path: &str) -> Map<String, Value> {
    let Ok(text) = fs::read_to_string(path) else {
        return Map::new();
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        Ok(_) => {
            let translate = localization::load();
            log::print_with(
                format!(
                    "{}: {path}",
                    localization::get(&translate, "warning.config.badjson")
                ),
                Level::Warn,
            );
            Map::new()
        }
        Err(e) => {
            let translate = localization::load();
            log::print_with(
                format!(
                    "{} {path}: {e}",
                    localization::get(&translate, "warning.config.parsefailed")
                ),
                Level::Warn,
            );
            Map::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// 测试用的临时文件放在 `target/test-tmp`：有的机器（沙箱 / 杀软）不让在
    /// `%TEMP%` 下新建文件，会直接 `Access denied`，而 `target` 一定可写。
    fn temp_path(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-tmp");
        fs::create_dir_all(&dir).expect("创建临时目录失败");
        dir.join(name)
    }

    fn write_temp(name: &str, content: &str) -> PathBuf {
        let path = temp_path(name);
        fs::write(&path, content).expect("写入临时配置文件失败");
        path
    }

    #[test]
    fn parses_shipped_style_config() {
        let path = write_temp(
            "qqpilot5-config-ok1.ini",
            "[general]\nversion = 9.9.9\nname=neko\nwidth = 1285\nheight = 720\n\
             scale=1.25\nscroll = 9\ntab_times = 3\nwithimage = TRUE\nautologin = false\n\
             autofocusing = true\natdetect = true\nsendimagepossibility = 42\n\
             isvisionmodel = true\nmaximagecount = 7\nmodelname = qwen3.5:0.8b\n\
             server_url = builtin\napi_key = abcd\nremote_server_timeout = 300\n\
             forceollamaapi=true\nsleep=300\nrandom_offset = false\n\
             random_offset_max = 7\nred_dot_offset = 13\n",
        );

        let config = Config::load(&path);
        assert_eq!(config.version, "9.9.9");
        assert_eq!(config.name, "neko");
        assert_eq!(config.width, 1285);
        assert_eq!(config.scale, 1.25);
        assert_eq!(config.scroll, 9);
        assert_eq!(config.tab_times, 3);
        assert!(config.with_image);
        assert!(!config.auto_login);
        assert!(config.auto_focusing);
        assert!(config.at_detect);
        assert_eq!(config.send_image_possibility, 42);
        assert!(config.is_vision_model);
        assert_eq!(config.max_image_count, 7);
        assert_eq!(config.model_name, "qwen3.5:0.8b");
        assert_eq!(config.server_url, "builtin");
        assert_eq!(config.api_key, "abcd");
        assert_eq!(config.remote_server_timeout, 300);
        assert_eq!(config.sleep, 300);
        assert!(config.force_ollama_api);
        assert!(!config.random_offset);
        assert_eq!(config.random_offset_max, 7);
        assert_eq!(config.red_dot_offset, 13);
    }

    #[test]
    fn random_offset_defaults() {
        // 开关默认打开；普通点击 ±10、红点左上 20
        let default = Config::default();
        assert!(default.random_offset);
        assert_eq!(default.random_offset_max, 10);
        assert_eq!(default.red_dot_offset, 20);
    }

    #[test]
    fn hallucination_guard_defaults_on_and_can_be_disabled() {
        assert!(Config::default().deserialized_structured_output_caused_by_illusions);

        let path = write_temp(
            "qqpilot5-config-hallucination-guard.ini",
            "[general]\ndeserialized_structured_output_caused_by_illusions = false\n",
        );
        assert!(!Config::load(&path).deserialized_structured_output_caused_by_illusions);
    }

    #[test]
    fn accessibility_tree_defaults_on_and_can_be_disabled() {
        let default = Config::default();
        assert!(default.accessibility_tree);
        assert!(default.accessibility_direct_action);
        assert!(!default.accessibility_best_effort_usernames);
        assert!(!default.accessibility_fast_mode);
        assert!(default.accessibility_add_chat_name);

        let path = write_temp(
            "qqpilot5-config-accessibility-tree.ini",
            "[general]\naccessibility_tree = false\naccessibility_direct_action = false\n\
             accessibility_best_effort_usernames = true\naccessibility_fast_mode = true\n\
             accessibility_add_chat_name = false\n",
        );
        let config = Config::load(&path);
        assert!(!config.accessibility_tree);
        assert!(!config.accessibility_direct_action);
        assert!(config.accessibility_best_effort_usernames);
        assert!(config.accessibility_fast_mode);
        assert!(!config.accessibility_add_chat_name);
    }

    #[test]
    fn missing_keys_fall_back_to_defaults() {
        let path = write_temp("qqpilot5-config-sparse.ini", "[general]\nwidth = 900\n");
        let config = Config::load(&path);
        let default = Config::default();

        assert_eq!(config.width, 900);
        assert_eq!(config.height, default.height);
        assert_eq!(config.scroll, default.scroll);
        assert_eq!(config.model_name, default.model_name);
    }

    #[test]
    fn only_literal_true_counts_as_true() {
        // 与 C# 的 `value.Equals("true", OrdinalIgnoreCase)` 一致：yes / 1 都不算 true。
        let path = write_temp(
            "qqpilot5-config-bool.ini",
            "[general]\nwithimage = yes\nautologin = 1\natdetect = True\n",
        );
        let config = Config::load(&path);
        assert!(!config.with_image);
        assert!(!config.auto_login);
        assert!(config.at_detect);
    }

    #[test]
    fn unparsable_number_falls_back_to_default() {
        let path = write_temp("qqpilot5-config-badnum.ini", "[general]\nwidth = abc\n");
        let config = Config::load(&path);
        assert_eq!(config.width, Config::default().width);
    }

    #[test]
    fn sleep_keeps_positive_values() {
        let path = write_temp("qqpilot5-config-sleep.ini", "[general]\nsleep = 20\n");
        assert_eq!(Config::load(&path).sleep, 20);
    }

    #[test]
    fn missing_file_uses_all_defaults() {
        let path = temp_path("qqpilot5-config-does-not-exist.ini");
        let _ = fs::remove_file(&path);
        let config = Config::load(&path);
        assert_eq!(config.width, Config::default().width);
        assert_eq!(config.server_url, Config::default().server_url);
    }
    static CHANGING_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn get_api_key_in_config() {
        let path = write_temp("qqpilot5-config-ok.ini", "[general]\napi_key=123456789");
        let config = Config::load(&path);
        assert_eq!(config.api_key, "123456789");
    }
    #[test]
    fn get_api_key_in_env() {
        // 另一个用例是 #[should_panic]，会把锁毒化；这里穿过毒化继续用，否则顺序一变就假失败
        let _guard = CHANGING_ENV.lock().unwrap_or_else(|e| e.into_inner());

        unsafe { std::env::set_var("QQPILOT_LLM_API_KEY", "2358989") };
        let path = write_temp(
            "qqpilot5-config-env.ini",
            "[general]\napi_key=123456789\napi_key_in_env=true",
        );
        let config = Config::load(&path);
        assert_eq!(config.api_key, "2358989");
    }
    #[test]
    #[should_panic]
    fn get_api_key_in_env_not_exist() {
        // 另一个用例是 #[should_panic]，会把锁毒化；这里穿过毒化继续用，否则顺序一变就假失败
        let _guard = CHANGING_ENV.lock().unwrap_or_else(|e| e.into_inner());

        unsafe { std::env::set_var("QQPILOT_LLM_API_KEY", "2358989") };
        unsafe {
            std::env::remove_var("QQPILOT_LLM_API_KEY");
        };
        let path = write_temp(
            "qqpilot5-config-env-not-exist.ini",
            "[general]\napi_key=123456789\napi_key_in_env=true",
        );
        Config::load(&path);
    }
}
