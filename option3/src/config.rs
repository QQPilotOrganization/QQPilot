//! 配置文件读写层：`config.ini` / `system.txt` / `tokencount.txt`。
//!
//! 对应 C# 的 `Form1_Load`（读取并填充界面）与 `Form1.SaveConfig`（写回）。
//! 界面代码只跟 [`Settings`] 打交道，不直接碰文件。

use std::fs;
use std::path::Path;

use configparser::ini::{Ini, WriteOptions};

use crate::localization;

/// 主配置文件。
pub const CONFIG_FILE: &str = "config.ini";
/// 系统提示词文件。
pub const SYSTEM_FILE: &str = "system.txt";
/// token 累计用量的记录文件。
pub const TOKEN_FILE: &str = "tokencount.txt";
/// config.ini 里 `[general]` 节的名字。
const SECTION: &str = "general";
/// 对应 C# 的 `NULSTr`：文本框内容为空时用它占位，避免写出空值。
pub const NULLSTR: &str = "None";

/// 界面上可编辑的全部配置项。
///
/// 字段严格对应 C# 版 `Form1_Load` 读取、`SaveConfig` 写回的那批键；
/// `scale` / `nt_data` / `system` 等键不归这个界面管，写回时会原样保留。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub version: String,
    pub name: String,
    pub width: i32,
    pub height: i32,
    pub max_image_count: i32,
    pub model_name: String,
    pub is_vision_model: bool,
    pub api_key: String,
    pub server_url: String,
    pub scroll: i32,
    pub with_image: bool,
    pub auto_login: bool,
    pub auto_focusing: bool,
    pub send_image_possibility: i32,
    pub at_detect: bool,
    pub remote_server_timeout: i32,
    pub force_ollama_api: bool,
    /// 只允许 7 或 8。
    pub tab_times: i32,

    pub sleep: u32,
    pub mouse_smooth_move: bool,
    /// 点击时是否加随机偏移（避免每次都点同一个像素）。
    pub random_offset: bool,
    /// 普通点击的随机偏移幅度：上下左右各最多这么多像素。
    pub random_offset_max: u32,
    /// 红点点击往左上角偏移的幅度：最多这么多像素。
    pub red_dot_offset: u32,
    pub max_output: u16,
    pub simulate_output_speed: bool,
    pub rest_schedule: String,
    pub tab_after_match_template_failed: bool,
    pub api_key_in_env: bool,

    /// 模型把图片/音频/文件以 http(s) 链接给出时，是否下载到本地再上传。
    pub remote_images: bool,
    pub remote_audios: bool,
    pub remote_files: bool,

    /// 模型没有给出文字回答时，是否仍然上传一张图片。
    pub upload_image_when_answer_is_none: bool,
    /// 把运行日志附在消息后面一起发送（调试用）。
    pub send_log: bool,
    /// 解析 LLM 幻觉导致的结构化输出（只取 `[content]` 段）。
    pub deserialized_structured_output_caused_by_illusions: bool,
    /// 启用无障碍树模式。
    pub accessibility_tree: bool,
    /// 无障碍模式下直接用 UIA 触发元素，不用鼠标点击。
    pub accessibility_direct_action: bool,
    /// 框选时用真实用户名维护“文字 -> 用户名”对应表（尽力而为）。
    pub accessibility_best_effort_usernames: bool,
    /// 快速模式：只从无障碍树读取文本消息。
    pub accessibility_fast_mode: bool,
    /// 将当前聊天名称追加到提示词结尾。
    pub accessibility_add_chat_name: bool,
    /// WebSocket 监听端口（127.0.0.1）。
    pub websocket_port: u16,
}

impl Default for Settings {
    /// 出厂默认值，与仓库里 config.ini 的取值一致。
    fn default() -> Self {
        Self {
            version: "latest".to_string(),
            name: String::new(),
            width: 1285,
            height: 720,
            max_image_count: 12,
            model_name: "qwen3.5:0.8b".to_string(),
            is_vision_model: true,
            api_key: String::new(),
            server_url: "builtin".to_string(),
            scroll: 5,
            with_image: false,
            auto_login: false,
            auto_focusing: true,
            send_image_possibility: 86,
            at_detect: false,
            remote_server_timeout: 300,
            force_ollama_api: false,
            tab_times: 8,
            sleep: 0,
            mouse_smooth_move: false,
            random_offset: false,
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
            accessibility_tree: false,
            accessibility_direct_action: true,
            accessibility_best_effort_usernames: true,
            accessibility_fast_mode: false,
            accessibility_add_chat_name: false,
            websocket_port: 8765,
        }
    }
}

impl Settings {
    /// 读取 config.ini。缺失的键回落到默认值，不会像 C# 版那样直接抛异常。
    pub fn load() -> Self {
        Self::load_from(CONFIG_FILE)
    }

    pub fn load_from(path: impl AsRef<Path>) -> Self {
        let mut ini = Ini::new();
        let _ = ini.load(path.as_ref());
        let d = Self::default();
        let get_i32 = |key: &str, fallback: i32| {
            ini.get(SECTION, key)
                .and_then(|v| v.trim().parse::<i32>().ok())
                .unwrap_or(fallback)
        };
        let get_u32 = |key: &str, fallback: u32| {
            ini.get(SECTION, key)
                .and_then(|v| v.trim().parse::<u32>().ok())
                .unwrap_or(fallback)
        };
        let get_u16 = |key: &str, fallback: u16| {
            ini.get(SECTION, key)
                .and_then(|v| v.trim().parse::<u16>().ok())
                .unwrap_or(fallback)
        };
        let get_bool = |key: &str, fallback: bool| {
            ini.get(SECTION, key)
                .map(|v| v.eq_ignore_ascii_case("true"))
                .unwrap_or(fallback)
        };
        let get_str = |key: &str, fallback: &str| {
            ini.get(SECTION, key)
                .unwrap_or_else(|| fallback.to_string())
        };

        Self {
            version: get_str("version", &d.version),
            name: get_str("name", &d.name),
            width: get_i32("width", d.width),
            height: get_i32("height", d.height),
            max_image_count: get_i32("maximagecount", d.max_image_count),
            model_name: get_str("modelname", &d.model_name),
            is_vision_model: get_bool("isvisionmodel", d.is_vision_model),
            api_key: get_str("api_key", &d.api_key),
            server_url: get_str("server_url", &d.server_url),
            scroll: get_i32("scroll", d.scroll),
            with_image: get_bool("withimage", d.with_image),
            auto_login: get_bool("autologin", d.auto_login),
            auto_focusing: get_bool("autofocusing", d.auto_focusing),
            send_image_possibility: get_i32("sendimagepossibility", d.send_image_possibility),
            at_detect: get_bool("atdetect", d.at_detect),
            remote_server_timeout: get_i32("remote_server_timeout", d.remote_server_timeout),
            force_ollama_api: get_bool("forceollamaapi", d.force_ollama_api),
            tab_times: get_i32("tab_times", d.tab_times),
            sleep: get_u32("sleep", d.sleep),
            mouse_smooth_move: get_bool("mouse_smooth_move", d.mouse_smooth_move),
            random_offset: get_bool("random_offset", d.random_offset),
            random_offset_max: get_u32("random_offset_max", d.random_offset_max),
            red_dot_offset: get_u32("red_dot_offset", d.red_dot_offset),
            max_output: get_u16("max_output", 500).min(500),
            simulate_output_speed: get_bool("simulate_output_speed", d.simulate_output_speed),
            rest_schedule: get_str("rest_schedule", &d.rest_schedule),
            tab_after_match_template_failed: get_bool(
                "tab_after_match_template_failed",
                d.tab_after_match_template_failed,
            ),
            api_key_in_env: get_bool("api_key_in_env", d.api_key_in_env),

            remote_images: get_bool("remote_images", d.remote_images),
            remote_audios: get_bool("remote_audios", d.remote_audios),
            remote_files: get_bool("remote_files", d.remote_files),

            upload_image_when_answer_is_none: get_bool(
                "upload_image_when_answer_is_none",
                d.upload_image_when_answer_is_none,
            ),
            send_log: get_bool("send_log", d.send_log),
            deserialized_structured_output_caused_by_illusions: get_bool(
                "deserialized_structured_output_caused_by_illusions",
                d.deserialized_structured_output_caused_by_illusions,
            ),
            accessibility_tree: get_bool("accessibility_tree", d.accessibility_tree),
            accessibility_direct_action: get_bool(
                "accessibility_direct_action",
                d.accessibility_direct_action,
            ),
            accessibility_best_effort_usernames: get_bool(
                "accessibility_best_effort_usernames",
                d.accessibility_best_effort_usernames,
            ),
            accessibility_fast_mode: get_bool(
                "accessibility_fast_mode",
                d.accessibility_fast_mode,
            ),
            accessibility_add_chat_name: get_bool(
                "accessibility_add_chat_name",
                d.accessibility_add_chat_name,
            ),
            websocket_port: get_u16("websocket_port", d.websocket_port).max(1),
        }
    }

    /// 写回 config.ini 与 system.txt（对应 `Form1.SaveConfig`）。
    ///
    /// config.ini 会先读进来再改这几个键，所以 `scale` 等界面不管理的键、以及
    /// 文件里已有的键顺序都会被保留下来。
    pub fn save(&self, system_text: &str) -> Result<(), String> {
        self.save_to(Path::new(CONFIG_FILE), system_text, Path::new(SYSTEM_FILE))
    }

    pub fn save_to(
        &self,
        config_path: &Path,
        system_text: &str,
        system_path: &Path,
    ) -> Result<(), String> {
        let mut ini = Ini::new();
        if config_path.exists()
            && let Err(e) = ini.load(config_path)
        {
            return Err(format!(
                "{} {}: {e}",
                localization::text("error.config.read"),
                config_path.display()
            ));
        }

        // WebSocket 启用方式已改为 `server_url = websocket`；保存时清掉旧版本留下的开关。
        ini.remove_key(SECTION, "websocket_mode");

        let values: [(&str, String); 40] = [
            ("version", self.version.clone()),
            ("name", self.name.clone()),
            ("width", self.width.to_string()),
            ("height", self.height.to_string()),
            ("maximagecount", self.max_image_count.to_string()),
            ("modelname", self.model_name.clone()),
            ("isvisionmodel", bool_text(self.is_vision_model)),
            ("api_key", self.api_key.clone()),
            ("server_url", self.server_url.clone()),
            ("scroll", self.scroll.to_string()),
            ("withimage", bool_text(self.with_image)),
            ("autologin", bool_text(self.auto_login)),
            ("autofocusing", bool_text(self.auto_focusing)),
            (
                "sendimagepossibility",
                self.send_image_possibility.to_string(),
            ),
            ("atdetect", bool_text(self.at_detect)),
            (
                "remote_server_timeout",
                self.remote_server_timeout.to_string(),
            ),
            ("forceollamaapi", bool_text(self.force_ollama_api)),
            ("tab_times", self.tab_times.to_string()),
            ("sleep", self.sleep.to_string()),
            ("mouse_smooth_move", bool_text(self.mouse_smooth_move)),
            ("random_offset", bool_text(self.random_offset)),
            ("random_offset_max", self.random_offset_max.to_string()),
            ("red_dot_offset", self.red_dot_offset.to_string()),
            ("max_output", self.max_output.to_string()),
            (
                "simulate_output_speed",
                bool_text(self.simulate_output_speed),
            ),
            ("rest_schedule", self.rest_schedule.to_string()),
            (
                "tab_after_match_template_failed",
                bool_text(self.tab_after_match_template_failed),
            ),
            ("api_key_in_env", bool_text(self.api_key_in_env)),
            ("remote_images", bool_text(self.remote_images)),
            ("remote_audios", bool_text(self.remote_audios)),
            ("remote_files", bool_text(self.remote_files)),
            (
                "upload_image_when_answer_is_none",
                bool_text(self.upload_image_when_answer_is_none),
            ),
            ("send_log", bool_text(self.send_log)),
            (
                "deserialized_structured_output_caused_by_illusions",
                bool_text(self.deserialized_structured_output_caused_by_illusions),
            ),
            ("accessibility_tree", bool_text(self.accessibility_tree)),
            (
                "accessibility_direct_action",
                bool_text(self.accessibility_direct_action),
            ),
            (
                "accessibility_best_effort_usernames",
                bool_text(self.accessibility_best_effort_usernames),
            ),
            (
                "accessibility_fast_mode",
                bool_text(self.accessibility_fast_mode),
            ),
            (
                "accessibility_add_chat_name",
                bool_text(self.accessibility_add_chat_name),
            ),
            ("websocket_port", self.websocket_port.to_string()),
        ];
        for (key, value) in values {
            ini.set(SECTION, key, Some(value));
        }

        // 与仓库里 config.ini 的排版保持一致：`key = value`。
        let mut options = WriteOptions::default();
        options.space_around_delimiters = true;
        ini.pretty_write(config_path, &options).map_err(|e| {
            format!(
                "{} {}: {e}",
                localization::text("error.config.write"),
                config_path.display()
            )
        })?;

        fs::write(system_path, system_text).map_err(|e| {
            format!(
                "{} {}: {e}",
                localization::text("error.config.write"),
                system_path.display()
            )
        })?;

        Ok(())
    }
}

/// C# 的 `bool.ToString().ToLower()`。
fn bool_text(value: bool) -> String {
    if value { "true" } else { "false" }.to_string()
}

/// 读取 system.txt，去掉 UTF-8 BOM（C# 的 `File.ReadAllText` 会自动去掉）。
pub fn load_system_text() -> String {
    fs::read_to_string(SYSTEM_FILE)
        .map(|text| text.trim_start_matches('\u{feff}').to_string())
        .unwrap_or_default()
}

/// 对应 `TokenCount.Text = File.ReadAllText("tokencount.txt")`。
pub fn load_token_count() -> Option<String> {
    fs::read_to_string(TOKEN_FILE)
        .ok()
        .map(|text| text.trim().trim_start_matches('\u{feff}').to_string())
}

/// 对应 `ResetTokenConuter`：把计数器清成 0。
pub fn reset_token_count() -> Result<String, String> {
    fs::write(TOKEN_FILE, "0")
        .map_err(|e| format!("{}: {e}", localization::text("error.token.reset")))?;
    Ok("0".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试用的临时目录。
    ///
    /// 放在 `target/test-tmp` 而不是 `%TEMP%`：本机对 `%TEMP%` 下新建目录会直接
    /// `Access denied`（沙箱/杀软），而 `target` 一定可写，出了问题也好翻。
    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-tmp")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("创建临时目录失败");
        dir
    }

    #[test]
    fn round_trips_and_keeps_untouched_keys() {
        let dir = temp_dir("option3-config-roundtrip");
        let config = dir.join("config.ini");
        let system = dir.join("system.txt");
        // scale / nt_data / system 不归界面管，必须原样保留。
        fs::write(
            &config,
            "[general]\nversion = 1.5.19\nwidth = 1285\nscale = 1.75\nnt_data = None\n\
             [other]\nkeep = me\n",
        )
        .unwrap();

        let mut settings = Settings::load_from(&config);
        settings.width = 1600;
        settings.model_name = "gpt-x".to_string();
        settings.with_image = true;
        // 远程附件开关：三个都是新加的，顺带验证读-写-再读
        settings.remote_audios = true;
        settings.remote_files = true;
        settings.save_to(&config, "系统提示", &system).unwrap();

        let written = fs::read_to_string(&config).unwrap();
        assert!(
            written.contains("scale = 1.75"),
            "scale 被弄丢了:\n{written}"
        );
        assert!(
            written.contains("nt_data = None"),
            "nt_data 被弄丢了:\n{written}"
        );
        assert!(written.contains("[other]"), "其它节被弄丢了:\n{written}");
        assert!(written.contains("keep = me"), "其它键被弄丢了:\n{written}");
        assert!(written.contains("width = 1600"));
        assert!(written.contains("withimage = true"));
        assert!(written.contains("modelname = gpt-x"));
        assert!(
            written.contains("remote_images = true"),
            "remote_images 没写进去:\n{written}"
        );
        assert!(
            written.contains("remote_audios = true"),
            "remote_audios 没写进去:\n{written}"
        );
        assert!(
            written.contains("remote_files = true"),
            "remote_files 没写进去:\n{written}"
        );
        assert_eq!(fs::read_to_string(&system).unwrap(), "系统提示");

        let reloaded = Settings::load_from(&config);
        assert_eq!(reloaded.width, 1600);
        assert_eq!(reloaded.model_name, "gpt-x");
        assert!(reloaded.with_image);
        // 没动过的字段也要保持一致
        assert_eq!(reloaded.scroll, settings.scroll);
        assert_eq!(reloaded.version, settings.version);
        // 远程附件开关原样读回来
        assert!(reloaded.remote_images);
        assert!(reloaded.remote_audios);
        assert!(reloaded.remote_files);
    }

    /// 两个新开关：默认值、写盘、再读回都要对得上。
    #[test]
    fn new_switches_round_trip() {
        let dir = temp_dir("option3-config-new-switches");
        let config = dir.join("config.ini");
        let system = dir.join("system.txt");

        let defaults = Settings::default();
        assert!(defaults.upload_image_when_answer_is_none);
        assert!(!defaults.send_log);

        let mut settings = defaults.clone();
        settings.upload_image_when_answer_is_none = false;
        settings.send_log = true;
        settings.save_to(&config, "系统提示", &system).unwrap();

        let written = fs::read_to_string(&config).unwrap();
        assert!(
            written.contains("upload_image_when_answer_is_none = false"),
            "upload_image_when_answer_is_none 没写进去:\n{written}"
        );
        assert!(
            written.contains("send_log = true"),
            "send_log 没写进去:\n{written}"
        );

        let reloaded = Settings::load_from(&config);
        assert!(!reloaded.upload_image_when_answer_is_none);
        assert!(reloaded.send_log);
    }

    #[test]
    fn hallucination_guard_round_trip() {
        let dir = temp_dir("option3-config-hallucination-guard");
        let config = dir.join("config.ini");
        let system = dir.join("system.txt");

        let mut settings = Settings::default();
        assert!(settings.deserialized_structured_output_caused_by_illusions);
        settings.deserialized_structured_output_caused_by_illusions = false;
        settings.save_to(&config, "系统提示", &system).unwrap();

        let written = fs::read_to_string(&config).unwrap();
        assert!(
            written.contains(
                "deserialized_structured_output_caused_by_illusions = false"
            ),
            "deserialized_structured_output_caused_by_illusions 没写进去:\n{written}"
        );

        let reloaded = Settings::load_from(&config);
        assert!(!reloaded.deserialized_structured_output_caused_by_illusions);
    }

    #[test]
    fn accessibility_tree_round_trip() {
        let dir = temp_dir("option3-config-accessibility-tree");
        let config = dir.join("config.ini");
        let system = dir.join("system.txt");
        // 旧版本的独立 WebSocket 开关保存时应被清掉。
        fs::write(&config, "[general]\nwebsocket_mode = true\n").unwrap();

        let mut settings = Settings::default();
        assert!(!settings.accessibility_tree);
        assert!(settings.accessibility_direct_action);
        assert!(settings.accessibility_best_effort_usernames);
        assert!(!settings.accessibility_fast_mode);
        assert!(!settings.accessibility_add_chat_name);
        assert_eq!(settings.websocket_port, 8765);
        settings.accessibility_tree = true;
        settings.accessibility_direct_action = false;
        settings.accessibility_best_effort_usernames = false;
        settings.accessibility_fast_mode = true;
        settings.accessibility_add_chat_name = true;
        settings.server_url = "websocket".to_string();
        settings.websocket_port = 9001;
        settings.save_to(&config, "系统提示", &system).unwrap();

        let written = fs::read_to_string(&config).unwrap();
        assert!(
            !written.contains("websocket_mode"),
            "旧 websocket_mode 应被移除:\n{written}"
        );
        assert!(
            written.contains("accessibility_tree = true"),
            "accessibility_tree 没写进去:\n{written}"
        );
        assert!(
            written.contains("accessibility_direct_action = false"),
            "accessibility_direct_action 没写进去:\n{written}"
        );
        assert!(
            written.contains("accessibility_best_effort_usernames = false"),
            "accessibility_best_effort_usernames 没写进去:\n{written}"
        );
        assert!(
            written.contains("accessibility_fast_mode = true"),
            "accessibility_fast_mode 没写进去:\n{written}"
        );
        assert!(
            written.contains("accessibility_add_chat_name = true"),
            "accessibility_add_chat_name 没写进去:\n{written}"
        );
        assert!(
            written.contains("server_url = websocket"),
            "server_url = websocket 没写进去:\n{written}"
        );
        assert!(
            written.contains("websocket_port = 9001"),
            "websocket_port 没写进去:\n{written}"
        );

        let reloaded = Settings::load_from(&config);
        assert!(reloaded.accessibility_tree);
        assert!(!reloaded.accessibility_direct_action);
        assert!(!reloaded.accessibility_best_effort_usernames);
        assert!(reloaded.accessibility_fast_mode);
        assert!(reloaded.accessibility_add_chat_name);
        assert_eq!(reloaded.server_url, "websocket");
        assert_eq!(reloaded.websocket_port, 9001);
    }

    /// 随机点击偏移的三项设置：默认值、写盘、再读回都要对得上。
    #[test]
    fn random_offset_round_trip() {
        let dir = temp_dir("option3-config-random-offset");
        let config = dir.join("config.ini");
        let system = dir.join("system.txt");

        let defaults = Settings::default();
        assert!(!defaults.random_offset);
        assert_eq!(defaults.random_offset_max, 10);
        assert_eq!(defaults.red_dot_offset, 20);

        let mut settings = defaults.clone();
        settings.random_offset = false;
        settings.random_offset_max = 30;
        settings.red_dot_offset = 5;
        settings.save_to(&config, "系统提示", &system).unwrap();

        let written = fs::read_to_string(&config).unwrap();
        assert!(
            written.contains("random_offset = false"),
            "random_offset 没写进去:\n{written}"
        );
        assert!(
            written.contains("random_offset_max = 30"),
            "random_offset_max 没写进去:\n{written}"
        );
        assert!(
            written.contains("red_dot_offset = 5"),
            "red_dot_offset 没写进去:\n{written}"
        );

        let reloaded = Settings::load_from(&config);
        assert!(!reloaded.random_offset);
        assert_eq!(reloaded.random_offset_max, 30);
        assert_eq!(reloaded.red_dot_offset, 5);
    }

    #[test]
    fn missing_keys_fall_back_to_defaults() {
        let dir = temp_dir("option3-config-defaults");
        let config = dir.join("config.ini");
        fs::write(&config, "[general]\nwidth = 800\n").unwrap();

        let settings = Settings::load_from(&config);
        assert_eq!(settings.width, 800);
        assert_eq!(settings.height, Settings::default().height);
        assert_eq!(settings.tab_times, Settings::default().tab_times);
    }

    #[test]
    fn only_literal_true_counts_as_true() {
        let dir = temp_dir("option3-config-bool");
        let config = dir.join("config.ini");
        fs::write(
            &config,
            "[general]\nwithimage = yes\nautologin = 1\natdetect = True\n",
        )
        .unwrap();

        let settings = Settings::load_from(&config);
        assert!(!settings.with_image);
        assert!(!settings.auto_login);
        assert!(settings.at_detect);
    }

    #[test]
    fn missing_file_uses_defaults() {
        let dir = temp_dir("option3-config-absent");
        let settings = Settings::load_from(dir.join("nope.ini"));
        assert_eq!(settings, Settings::default());
    }
}
