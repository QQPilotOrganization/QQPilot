//! Umi-OCR 的本地 HTTP 接口客户端（`POST /api/ocr`）。
//!
//! 接口文档见 https://github.com/hiroi-sora/Umi-OCR/blob/main/docs/http/api_ocr.md：把截图的 Base64 丢进去，拿回识别文本。
//! 请求体只有两项，其余参数全部可选、由 Umi-OCR 用默认值补齐：
//!
//! ```json
//! { "base64": "……", "options": { "data.format": "text" } }
//! ```
//!

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 识别接口路径。
const OCR_PATH: &str = "/api/ocr";
/// `code == 100`：识别成功。
const CODE_SUCCESS: i64 = 100;
/// `code == 101`：图片里没有文字 —— 这不算错误，只是没有结果。
const CODE_NO_TEXT: i64 = 101;
/// 单次请求的总超时。本地识别一般几百毫秒，这里给首次加载模型留足余量。
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Serialize)]
struct Request<'a> {
    base64: &'a str,
    options: Options<'a>,
}

#[derive(Serialize)]
struct Options<'a> {
    /// 让 Umi-OCR 直接返回纯文本，省得自己拼 `data` 里每个文本块的 `text` + `end`。
    #[serde(rename = "data.format")]
    data_format: &'static str,
    /// 语言/模型库。PaddleOCR 引擎填 `models/config_chinese.txt` 这样的路径，
    /// RapidOCR 引擎填 `简体中文` 这样的名字 —— 每个引擎的可选值不同，
    /// 所以只在调用方显式配置了 `ocrLanguage` 时才发送，否则交给 Umi-OCR 用默认值。
    #[serde(rename = "ocr.language", skip_serializing_if = "Option::is_none")]
    language: Option<&'a str>,
}

#[derive(Deserialize)]
struct Response {
    code: i64,
    /// 成功时是文本（`data.format=text`）或文本块数组（`data.format=dict`）；
    /// 失败时是错误原因字符串。
    #[serde(default)]
    data: Value,
}

/// 识别失败的原因。
#[derive(Debug)]
pub enum Error {
    /// 连不上、超时、TLS 之类传输层的问题。
    Request { url: String, source: ureq::Error },
    /// HTTP 状态不是 2xx。Umi-OCR 自己总是回 200，出现这个多半是端口被别的程序占了。
    Http { status: u16, body: String },
    /// 响应不是合法的 JSON。
    Decode {
        url: String,
        source: serde_json::Error,
    },
    /// 返回码既不是 100 也不是 101（比如 300 图片解码失败、902 引擎崩溃）。
    Server {
        url: String,
        code: i64,
        message: String,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Request { url, source } => write!(
                f,
                "无法请求 Umi-OCR（{url}）：{source}\n\
                 请确认 Umi-OCR 已启动，并在「全局设置 → 通用」里开启了 HTTP 服务，端口和 serverUrl 一致。"
            ),
            Self::Http { status, body } => write!(f, "Umi-OCR 返回了 HTTP {status}：{body}"),
            Self::Decode { url, source } => {
                write!(f, "无法解析 Umi-OCR（{url}）的响应：{source}")
            }
            Self::Server { url, code, message } => {
                write!(f, "Umi-OCR 识别失败（{url}，code = {code}）：{message}")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Request { source, .. } => Some(source),
            Self::Decode { source, .. } => Some(source),
            Self::Http { .. } | Self::Server { .. } => None,
        }
    }
}

/// 把 `serverUrl` 拼成识别接口的完整地址。
///
/// 允许三种写法：`http://localhost:1224`、`http://localhost:1224/`、
/// 以及已经写全的 `http://localhost:1224/api/ocr`。
pub fn endpoint(server_url: &str) -> String {
    let base = server_url.trim().trim_end_matches('/');
    if base.to_ascii_lowercase().ends_with(OCR_PATH) {
        base.to_string()
    } else {
        format!("{base}{OCR_PATH}")
    }
}

/// 识别一张 Base64 编码的图片。
///
/// 返回 `Ok(Some(文本))` 表示识别出了文字，`Ok(None)` 表示图片里没有文字
/// （Umi-OCR 的 `code == 101`），`Err` 才是真的失败。
pub fn recognize(
    agent: &ureq::Agent,
    server_url: &str,
    image_base64: &str,
    language: Option<&str>,
) -> Result<Option<String>, Error> {
    let url = endpoint(server_url);
    let request = Request {
        base64: image_base64,
        options: Options {
            data_format: "text",
            language: language.filter(|value| !value.trim().is_empty()),
        },
    };
    let mut response = agent
        .post(&url)
        .config()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .build()
        .send_json(&request)
        .map_err(|source| Error::Request {
            url: url.clone(),
            source,
        })?;
    let status = response.status();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|source| Error::Request {
            url: url.clone(),
            source,
        })?;
    if !status.is_success() {
        return Err(Error::Http {
            status: status.as_u16(),
            body,
        });
    }
    parse_response(&url, &body)
}

/// 解析 `/api/ocr` 的响应。
///
/// 注意返回的是 UTF-8 文本，但 Umi-OCR 只在文档里提示过：某些 http 库会把
/// 字符串里的 `\\n` 转成真实换行，导致 JSON 解析失败，所以这里带一层兜底。
fn parse_response(url: &str, body: &str) -> Result<Option<String>, Error> {
    let decode = |source| Error::Decode {
        url: url.to_string(),
        source,
    };
    let value: Value = parse_json(body).map_err(decode)?;
    let response: Response = serde_json::from_value(value).map_err(decode)?;
    match response.code {
        CODE_SUCCESS => Ok(extract_text(&response.data)),
        CODE_NO_TEXT => Ok(None),
        code => Err(Error::Server {
            url: url.to_string(),
            code,
            message: describe(&response.data),
        }),
    }
}

/// 先按标准 JSON 解析；失败的话把所有裸控制字符转义后再试一次。
fn parse_json(raw: &str) -> serde_json::Result<Value> {
    match serde_json::from_str(raw) {
        Ok(value) => Ok(value),
        Err(err) => {
            let escaped = escape_control_chars(raw);
            if escaped == raw {
                Err(err)
            } else {
                serde_json::from_str(&escaped)
            }
        }
    }
}

/// 把 JSON 里非法出现（且只可能出现在字符串里）的裸控制字符转成转义写法。
///
/// 结构性的 `{}[]:,"` 之间不会有控制字符，所以逐个替换是安全的。
fn escape_control_chars(raw: &str) -> String {
    let mut escaped = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            ch if (ch as u32) < 0x20 => escaped.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => escaped.push(ch),
        }
    }
    escaped
}

/// 从 `data` 字段里取文本：`text` 格式是字符串，`dict` 格式是文本块数组。
fn extract_text(data: &Value) -> Option<String> {
    let text = match data {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => {
            let mut text = String::new();
            for block in blocks {
                if let Some(line) = block.get("text").and_then(Value::as_str) {
                    text.push_str(line);
                    // `end` 是本行的结束符（空、空格或换行），拼上才能还原段落结构。
                    if let Some(end) = block.get("end").and_then(Value::as_str) {
                        text.push_str(end);
                    }
                }
            }
            text
        }
        _ => return None,
    };
    (!text.trim().is_empty()).then_some(text)
}

/// 失败时 `data` 一般是错误原因字符串，兜底转成文本。
fn describe(data: &Value) -> String {
    match data {
        Value::String(message) => message.clone(),
        Value::Null => String::from("响应里没有 data 字段"),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    const URL: &str = "http://localhost:1224/api/ocr";

    #[test]
    fn endpoint_appends_path() {
        assert_eq!(endpoint("http://localhost:1224"), URL);
        assert_eq!(
            endpoint("http://localhost:1225/"),
            URL.replace("1224", "1225")
        );
        assert_eq!(endpoint("  http://localhost:1224  "), URL);
    }

    #[test]
    fn endpoint_keeps_existing_path() {
        assert_eq!(endpoint(URL), URL);
        assert_eq!(endpoint("http://localhost:1224/api/ocr/"), URL);
    }

    #[test]
    fn request_sends_text_format_without_language() {
        let request = Request {
            base64: "abc",
            options: Options {
                data_format: "text",
                language: None,
            },
        };
        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["base64"], "abc");
        assert_eq!(json["options"]["data.format"], "text");
        // 没配 ocrLanguage 时不应该带 ocr.language，否则会让 Umi-OCR 校验失败。
        assert!(json["options"].get("ocr.language").is_none());
    }

    #[test]
    fn request_sends_language_when_configured() {
        let request = Request {
            base64: "abc",
            options: Options {
                data_format: "text",
                language: Some("简体中文"),
            },
        };
        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["options"]["ocr.language"], "简体中文");
    }

    #[test]
    fn parses_text_format() {
        let body = r#"{"code":100,"data":"测试群","time":0.32,"timestamp":1796652388.29}"#;
        assert_eq!(
            parse_response(URL, body).unwrap(),
            Some("测试群".to_string())
        );
    }

    #[test]
    fn parses_dict_format() {
        let body = r#"{"code":100,"data":[
            {"text":"第一行","score":0.99,"box":[[0,0],[1,1],[1,1],[0,0]],"end":"\n"},
            {"text":"第二行","score":0.97,"box":[[0,0],[1,1],[1,1],[0,0]],"end":""}
        ]}"#;
        assert_eq!(
            parse_response(URL, body).unwrap(),
            Some(String::from("第一行\n第二行"))
        );
    }

    #[test]
    fn no_text_is_not_an_error() {
        let body = r#"{"code":101,"data":"No text found in image.","time":0.03}"#;
        assert_eq!(parse_response(URL, body).unwrap(), None);
    }

    #[test]
    fn blank_text_is_treated_as_no_text() {
        let body = r#"{"code":100,"data":"  \n "}"#;
        assert_eq!(parse_response(URL, body).unwrap(), None);
    }

    #[test]
    fn error_code_carries_message() {
        let body = r#"{"code":902,"data":"向识别器进程传入指令失败，疑似子进程已崩溃"}"#;
        let error = parse_response(URL, body).unwrap_err();
        assert!(matches!(error, Error::Server { code: 902, .. }));
        let message = error.to_string();
        assert!(message.contains("902"), "{message}");
        assert!(message.contains("子进程已崩溃"), "{message}");
    }

    #[test]
    fn tolerates_raw_newlines_inside_strings() {
        // 某些 http 库会把 \\n 变成真实换行，此时标准 JSON 解析会失败。
        let body = "{\"code\":100,\"data\":\"第一行\n第二行\"}";
        assert_eq!(
            parse_response(URL, body).unwrap(),
            Some(String::from("第一行\n第二行"))
        );
    }

    #[test]
    fn invalid_json_is_an_error() {
        let error = parse_response(URL, "{").unwrap_err();
        assert!(matches!(error, Error::Decode { .. }));
    }

    /// 走真实网络：需要本机开着 Umi-OCR。
    ///
    /// ```text
    /// cargo test -- --ignored
    /// UMI_OCR_TEST_URL=http://127.0.0.1:1225 cargo test -- --ignored
    /// ```
    #[test]
    #[ignore = "需要本机运行 Umi-OCR（默认连 1224，可用 UMI_OCR_TEST_URL 指定）"]
    fn live_recognize_cropped_jpg() {
        let url = std::env::var("UMI_OCR_TEST_URL")
            .unwrap_or_else(|_| String::from("http://127.0.0.1:1224"));
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        // 优先用固定的测试图；没有就退回调试时存下来的 cropped.jpg。
        let path = match std::env::var("UMI_OCR_TEST_IMAGE") {
            Ok(image) => std::path::PathBuf::from(image),
            Err(_) if manifest.join("11.png").is_file() => manifest.join("11.png"),
            Err(_) => manifest.join("cropped.jpg"),
        };
        let image = match std::fs::read(&path) {
            Ok(image) => image,
            Err(err) => {
                println!("跳过：读不到 {}（{err}）", path.display());
                return;
            }
        };
        let base64 = STANDARD.encode(&image);
        let language = std::env::var("UMI_OCR_TEST_LANGUAGE").ok();
        let text = match recognize(&crate::build_agent(), &url, &base64, language.as_deref()) {
            Ok(text) => text,
            // Umi-OCR 没启动时直接跳过，别把 `--ignored` 跑成一片红。
            Err(Error::Request { source, .. }) => {
                println!("跳过：连不上 {url}（{source}）");
                return;
            }
            Err(err) => panic!("请求 Umi-OCR 失败：{err}"),
        };
        println!("{} => {text:?}", path.display());
        assert!(
            text.is_some_and(|text| !text.trim().is_empty()),
            "Umi-OCR 没有识别出文字"
        );
    }
}
