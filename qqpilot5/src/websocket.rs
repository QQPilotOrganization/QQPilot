//! WebSocket 模式（仅在启用无障碍树时可用）。
//!
//! 架构：
//!   - 监听线程只做 TCP/WebSocket 握手，每个连接一个线程负责读写；
//!   - 所有会操作 QQ 界面的请求都通过 channel 发给主线程，由主线程串行执行；
//!   - 主线程在没有请求时定时扫描未读消息，打开会话、读取消息、退出会话，然后
//!     把所有消息通过 `NewMessage` 广播给已连接的客户端。
//!
//! 这样主线程是唯一的“界面操作者”，不需要一把覆盖所有 UI 动作的大锁；共享的
//! 只有客户端列表（`Mutex<HashMap<_, Sender<_>>>`）。一轮主动推送期间到达的
//! 请求会留在 channel 里，等退出会话以后才被处理。不依赖界面的请求（格式错误、
//! 未知 operation）在连接线程里直接回复。
//!
//! 协议见 `documentation/websocketAPI.md`。

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};
use tungstenite::{Message, accept};

use crate::chat_actions::{self, Layout};
use crate::config::Config;
use crate::log::{self, Color};
use crate::{accessibility, localization};

struct Client {
    sender: Sender<String>,
    authorized: Arc<AtomicBool>,
}

struct Clients {
    clients: Mutex<HashMap<u64, Client>>,
}

impl Clients {
    fn new() -> Self {
        Self {
            clients: Mutex::new(HashMap::new()),
        }
    }

    fn add(&self, id: u64, sender: Sender<String>, authorized: Arc<AtomicBool>) {
        self.clients
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id, Client { sender, authorized });
    }

    fn remove(&self, id: u64) {
        self.clients
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&id);
    }

    fn broadcast(&self, text: &str) {
        let senders: Vec<Sender<String>> = self
            .clients
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .values()
            .filter(|client| client.authorized.load(Ordering::Relaxed))
            .map(|client| client.sender.clone())
            .collect();
        for sender in senders {
            let _ = sender.send(text.to_string());
        }
    }
}

struct WsRequest {
    payload: Value,
    reply: Sender<String>,
}

fn error_value(why: impl Into<String>) -> Value {
    json!({ "ok": false, "why": why.into() })
}

fn is_authorized(payload: &Value, expected: &str) -> bool {
    expected.is_empty() || payload.get("authorization").and_then(Value::as_str) == Some(expected)
}

fn client_loop(
    mut stream: TcpStream,
    requests: Sender<WsRequest>,
    clients: Arc<Clients>,
    settings: &'static Config,
) {
    static NEXT_CLIENT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT_CLIENT.fetch_add(1, Ordering::Relaxed);
    let mut ws = match accept(&mut stream) {
        Ok(ws) => ws,
        Err(error) => {
            log::debug(format!("WebSocket 握手失败: {error}"));
            return;
        }
    };
    // 用短读超时轮询：既能及时读取客户端消息，也能及时把主线程/广播发来的
    // 文本通过这个连接写出去。
    if let Err(error) = ws
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(50)))
    {
        log::debug(format!("设置 WebSocket 读超时失败: {error}"));
    }

    let requires_auth = !settings.api_key.is_empty();
    let authorized = Arc::new(AtomicBool::new(!requires_auth));
    let (out_tx, out_rx) = mpsc::channel::<String>();
    clients.add(id, out_tx.clone(), authorized.clone());
    let translate = localization::load();
    log::print(localization::get(&translate, "info.ws.connected"));
    loop {
        loop {
            match out_rx.try_recv() {
                Ok(text) => {
                    if ws.send(Message::text(text)).is_err() {
                        clients.remove(id);
                        return;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    clients.remove(id);
                    return;
                }
            }
        }

        match ws.read() {
            Ok(Message::Text(text)) => {
                let was_authorized = authorized.load(Ordering::Relaxed);
                let payload: Value = match serde_json::from_str(text.as_str()) {
                    Ok(value) => value,
                    Err(error) => {
                        let why = if requires_auth && !was_authorized {
                            "未验证".to_string()
                        } else {
                            format!("无效的 JSON: {error}")
                        };
                        let _ = out_tx.send(error_value(why).to_string());
                        continue;
                    }
                };
                if !is_authorized(&payload, &settings.api_key) {
                    let _ = out_tx.send(error_value("未验证").to_string());
                    continue;
                }
                authorized.store(true, Ordering::Relaxed);
                let operation = payload
                    .get("operation")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if !matches!(operation, "GetChatNames" | "SendMessage" | "GetMessages") {
                    let _ = out_tx.send(error_value(format!("未知操作: {operation}")).to_string());
                    continue;
                }
                if requests
                    .send(WsRequest {
                        payload,
                        reply: out_tx.clone(),
                    })
                    .is_err()
                {
                    break;
                }
            }
            Ok(Message::Ping(payload)) => {
                if ws.send(Message::Pong(payload)).is_err() {
                    break;
                }
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(error))
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                // 没有可读数据：回到循环开头检查发送队列。
            }
            Err(error) => {
                log::debug(format!("WebSocket 读取结束: {error}"));
                break;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    clients.remove(id);
    log::print(localization::get(&translate, "info.ws.disconnected"));
}

/// 启动 WebSocket 服务器并进入主循环（阻塞直到 Ctrl+C）。
pub(crate) fn websocket_mode_main(
    settings: &'static Config,
    layout: &Layout,
    translate: &Value,
) -> Result<(), String> {
    let args = std::env::args();
    let mut use_remote_port = false;
    for arg in args.skip(1) {
        if arg == "--remote" && settings.api_key != "" {
            use_remote_port = true;

            log::set_color(Color::Red);
            log::print("======================================================");
            log::print("");
            // log::set_color(Color::Yellow);
            log::warn(localization::get(translate, "warn.ws.remote"));
            log::print("");
            log::set_color(Color::Red);
            log::print("======================================================");
        }
    }
    let selected_host = if use_remote_port {
        "0.0.0.0"
    } else {
        "127.0.0.1"
    };
    let port = settings.websocket_port;
    let listener = TcpListener::bind((selected_host, port))
        .map_err(|error| format!("绑定 {selected_host}:{port} 失败: {error}"))?;
    let clients = Arc::new(Clients::new());
    let (request_tx, request_rx) = mpsc::channel::<WsRequest>();

    {
        let clients = clients.clone();
        // 监听线程不需要 join：主线程退出（包括 Ctrl+C）时进程结束即可。
        thread::spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => {
                        let request_tx = request_tx.clone();
                        let clients = clients.clone();
                        thread::spawn(move || client_loop(stream, request_tx, clients, settings));
                    }
                    Err(error) => {
                        let translate2 = localization::load();
                        log::error(format!(
                            "{}: {error}",
                            localization::get(&translate2, "error.ws.accept")
                        ));
                        thread::sleep(Duration::from_millis(200));
                    }
                }
            }
        });
    }

    log::print(format!(
        "{}: ws://{selected_host}:{port}",
        localization::get(translate, "info.ws.launch")
    ));
    let mut own_name = settings.name.clone();
    let mut last_idle_scan = Instant::now() - Duration::from_secs(10);

    while !crate::CANCELLED.load(Ordering::Relaxed) {
        // 1. 处理排队中的请求（上一轮主动推送结束后才会走到这里）。
        match request_rx.try_recv() {
            Ok(request) => {
                let reply =
                    handle_request(&request.payload, settings, layout, translate, &mut own_name);
                let _ = request.reply.send(reply.to_string());
                continue;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => break,
        }

        // 2. 空闲时每 2 秒扫描一次未读消息；小睡期间也能及时响应请求。
        if last_idle_scan.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(20));
            continue;
        }
        last_idle_scan = Instant::now();

        let point = chat_actions::find_unread_point(settings, layout);
        if point == (0, 0) {
            continue;
        }
        thread::sleep(Duration::from_millis(500));
        // 防抖等待期间来了请求：先处理请求，不开启这一轮。
        match request_rx.try_recv() {
            Ok(request) => {
                let reply =
                    handle_request(&request.payload, settings, layout, translate, &mut own_name);
                let _ = request.reply.send(reply.to_string());
                continue;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => break,
        }
        let point = chat_actions::find_unread_point(settings, layout);
        if point == (0, 0) {
            continue;
        }

        if let Ok(name) = accessibility::self_name() {
            own_name = name;
        }
        log::print(format!(
            "{}: {point:?}",
            crate::localization::get(translate, "info.found.reddot")
        ));
        chat_actions::open_unread_chat(settings, point);
        thread::sleep(Duration::from_millis(1000));

        let chat_name = accessibility::current_chat()
            .ok()
            .flatten()
            .map(|chat| chat.name)
            .unwrap_or_default();
        let result =
            chat_actions::collect_open_chat_messages(settings, layout, &own_name, translate);
        // 这一轮到此结束：无论读取成功与否都退出会话，之后才处理新请求。
        chat_actions::exit_chat(settings, layout);

        match result {
            Ok(messages) if !messages.is_empty() => {
                let payload = json!({
                    "operation": "NewMessage",
                    "authorization": settings.api_key,
                    "chatName": chat_name,
                    "messages": new_message_values(&messages),
                });
                clients.broadcast(&payload.to_string());
                log::print(format!(
                    "{} {chat_name}: {}",
                    localization::get(translate, "info.ws.push.message"),
                    messages.len()
                ));
            }
            Ok(_) => {
                log::warn(crate::localization::get(
                    translate,
                    "warning.message.notextracted",
                ));
            }
            Err(error) => {
                log::warn(error);
            }
        }
    }
    Ok(())
}

fn handle_request(
    payload: &Value,
    settings: &'static Config,
    layout: &Layout,
    translate: &Value,
    own_name: &mut String,
) -> Value {
    match payload
        .get("operation")
        .and_then(Value::as_str)
        .unwrap_or("")
    {
        "GetChatNames" => match accessibility::chats() {
            Ok(chats) => json!({
                "chatNames": chats.into_iter().map(|chat| chat.name).collect::<Vec<_>>()
            }),
            Err(error) => error_value(error),
        },
        "GetMessages" => handle_get_messages(payload, settings, layout, translate, own_name),
        "SendMessage" => handle_send_message(payload, settings, layout, translate, own_name),
        other => error_value(format!("未知操作: {other}")),
    }
}

fn handle_get_messages(
    payload: &Value,
    settings: &'static Config,
    layout: &Layout,
    translate: &Value,
    own_name: &mut String,
) -> Value {
    let Some(identifier) = payload.get("identifier").and_then(Value::as_str) else {
        return error_value("缺少 identifier");
    };
    match accessibility::open_chat_by_title(identifier, settings.accessibility_direct_action) {
        Ok(true) => {}
        Ok(false) => return error_value("不存在的群聊"),
        Err(error) => return error_value(error),
    }
    if let Ok(name) = accessibility::self_name() {
        *own_name = name;
    }
    let result = chat_actions::collect_open_chat_messages(settings, layout, own_name, translate);
    chat_actions::exit_chat(settings, layout);
    match result {
        Ok(messages) => json!({
            "ok": true,
            "messages": get_message_values(&messages),
        }),
        Err(error) => error_value(error),
    }
}

fn handle_send_message(
    payload: &Value,
    settings: &'static Config,
    layout: &Layout,
    translate: &Value,
    own_name: &mut String,
) -> Value {
    let Some(identifier) = payload.get("identifier").and_then(Value::as_str) else {
        return error_value("缺少 identifier");
    };
    let Some(messages) = payload.get("messages").and_then(Value::as_array) else {
        return error_value("缺少 messages");
    };
    if messages.is_empty() {
        return error_value("messages 为空");
    }
    match accessibility::open_chat_by_title(identifier, settings.accessibility_direct_action) {
        Ok(true) => {}
        Ok(false) => return error_value("不存在的群聊"),
        Err(error) => return error_value(error),
    }
    if let Ok(name) = accessibility::self_name() {
        *own_name = name;
    }

    let mut error_message = None;
    for (index, message) in messages.iter().enumerate() {
        let content = message.get("content").and_then(Value::as_str).unwrap_or("");
        let images = {
            let images = string_array(message, "image");
            if images.is_empty() {
                string_array(message, "images")
            } else {
                images
            }
        };
        let audios = string_array(message, "audios");
        let files = string_array(message, "files");

        let mut image_paths = Vec::new();
        let mut audio_paths = Vec::new();
        let mut file_paths = Vec::new();
        let mut cleanup = Vec::new();
        let result = (|| -> Result<(), String> {
            for (i, data) in images.iter().enumerate() {
                let path = save_ws_file(data, "image", index * 1000 + i)?;
                cleanup.push(path.clone());
                image_paths.push(path);
            }
            for (i, data) in audios.iter().enumerate() {
                let path = save_ws_file(data, "audio", index * 1000 + i)?;
                cleanup.push(path.clone());
                audio_paths.push(path);
            }
            for (i, data) in files.iter().enumerate() {
                let path = save_ws_file(data, "file", index * 1000 + i)?;
                cleanup.push(path.clone());
                file_paths.push(path);
            }
            chat_actions::send_current_chat(
                settings,
                layout,
                translate,
                content,
                &image_paths,
                &audio_paths,
                &file_paths,
            )
        })();
        for path in cleanup {
            let _ = fs::remove_file(path);
        }
        if let Err(error) = result {
            error_message = Some(error);
            break;
        }
        thread::sleep(Duration::from_millis(300));
    }

    chat_actions::exit_chat(settings, layout);
    match error_message {
        Some(error) => error_value(error),
        None => json!({ "ok": true }),
    }
}

fn string_array(object: &Value, key: &str) -> Vec<String> {
    object
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// 把本地图片文件编码成 base64（对应文档里的 `image` 字段）。
fn images_as_base64(paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .filter_map(|path| fs::read(path).ok())
        .map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes))
        .collect()
}

fn new_message_values(messages: &[crate::chat_content::ChatContent]) -> Vec<Value> {
    messages
        .iter()
        .map(|message| {
            json!({
                "time": message.time,
                "name": message.username,
                "realName": message.username,
                "content": message.text,
                "ownByMySelf": message.own_by_myself,
                "image": images_as_base64(&message.image_paths),
            })
        })
        .collect()
}

fn get_message_values(messages: &[crate::chat_content::ChatContent]) -> Vec<Value> {
    messages
        .iter()
        .map(|message| {
            json!({
                "time": message.time,
                "name": message.username,
                "realName": message.username,
                "content": message.text,
                "ownByMySelf": message.own_by_myself,
                "image": images_as_base64(&message.image_paths),
                "audios": [],
                "files": [],
            })
        })
        .collect()
}

/// 解析 data URL（`data:mime;base64,....`）或裸 base64，写入当前目录的 `temp/`
/// 并返回绝对路径（上传 DLL 需要绝对路径才能在文件对话框里定位文件）。
fn save_ws_file(data: &str, kind: &str, index: usize) -> Result<String, String> {
    let (bytes, mime) = decode_ws_data(data)?;
    let extension = extension_for(kind, mime.as_deref(), &bytes);
    let dir = std::path::absolute(PathBuf::from("temp"))
        .map_err(|error| format!("获取 temp 目录绝对路径失败: {error}"))?;
    fs::create_dir_all(&dir).map_err(|error| format!("创建 temp 目录失败: {error}"))?;
    let path = dir.join(format!(
        "ws_{kind}_{}_{}_{}.{extension}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default(),
        index
    ));
    fs::write(&path, &bytes).map_err(|error| format!("写入临时文件失败: {error}"))?;
    Ok(path.to_string_lossy().into_owned())
}

fn decode_ws_data(data: &str) -> Result<(Vec<u8>, Option<String>), String> {
    let engine = base64::engine::general_purpose::STANDARD;
    let (body, mime) = if let Some(rest) = data.strip_prefix("data:") {
        let Some((meta, body)) = rest.split_once(',') else {
            return Err("无效的 data URL".to_string());
        };
        let mime = meta.split(';').next().map(ToString::to_string);
        (body, mime.filter(|value| !value.is_empty()))
    } else {
        (data, None)
    };
    let cleaned: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = engine
        .decode(cleaned.as_bytes())
        .map_err(|error| format!("base64 解码失败: {error}"))?;
    Ok((bytes, mime))
}

fn extension_for(kind: &str, mime: Option<&str>, bytes: &[u8]) -> String {
    if kind == "image" {
        if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
            return "png".to_string();
        }
        if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return "jpg".to_string();
        }
        if bytes.starts_with(b"GIF8") {
            return "gif".to_string();
        }
        if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            return "webp".to_string();
        }
    }
    let from_mime = match (kind, mime) {
        ("image", Some("image/jpeg")) => Some("jpg"),
        ("image", Some("image/png")) => Some("png"),
        ("image", Some("image/gif")) => Some("gif"),
        ("image", Some("image/webp")) => Some("webp"),
        ("audio", Some("audio/wav" | "audio/x-wav")) => Some("wav"),
        ("audio", Some("audio/mpeg")) => Some("mp3"),
        ("audio", Some("audio/ogg")) => Some("ogg"),
        ("audio", Some("audio/webm")) => Some("webm"),
        ("file", Some("text/plain")) => Some("txt"),
        ("file", Some("application/json")) => Some("json"),
        ("file", Some("application/pdf")) => Some("pdf"),
        ("file", Some("application/zip")) => Some("zip"),
        ("file", Some("text/csv")) => Some("csv"),
        _ => None,
    };
    from_mime
        .unwrap_or(match kind {
            "image" => "png",
            "audio" => "wav",
            _ => "bin",
        })
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_data_url_and_raw_base64() {
        let (bytes, mime) = decode_ws_data("data:text/plain;base64,SGVsbG8=").unwrap();
        assert_eq!(bytes, b"Hello");
        assert_eq!(mime.as_deref(), Some("text/plain"));
        let (bytes, mime) =
            decode_ws_data(&base64::engine::general_purpose::STANDARD.encode(b"World")).unwrap();
        assert_eq!(bytes, b"World");
        assert_eq!(mime, None);
        assert!(decode_ws_data("data:text/plain,not-base64").is_err());
    }

    #[test]
    fn extension_sniffs_image_magic() {
        assert_eq!(
            extension_for("image", None, &[0x89, b'P', b'N', b'G']),
            "png"
        );
        assert_eq!(
            extension_for("image", None, &[0xFF, 0xD8, 0xFF, 0x00]),
            "jpg"
        );
        assert_eq!(extension_for("audio", Some("audio/mpeg"), b""), "mp3");
        assert_eq!(extension_for("file", Some("application/json"), b""), "json");
    }

    #[test]
    fn authorization_requires_matching_key_when_configured() {
        let payload = json!({"operation":"GetChatNames", "authorization":"secret"});
        assert!(is_authorized(&payload, "secret"));
        assert!(!is_authorized(&payload, "wrong"));
        assert!(!is_authorized(
            &json!({"operation":"GetChatNames"}),
            "secret"
        ));
        assert!(is_authorized(&json!({"operation":"GetChatNames"}), ""));
    }

    #[test]
    fn saved_ws_file_path_is_absolute() {
        let data = base64::engine::general_purpose::STANDARD.encode(b"x");
        let path = save_ws_file(&data, "file", 0).unwrap();
        assert!(std::path::Path::new(&path).is_absolute(), "{path}");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn auth_rejects_messages_until_authorized() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut settings = Config::default();
        settings.api_key = "test-secret".to_string();
        let settings: &'static Config = Box::leak(Box::new(settings));
        let clients = Arc::new(Clients::new());
        let clients_for_test = clients.clone();
        let (request_tx, request_rx) = mpsc::channel::<WsRequest>();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            client_loop(stream, request_tx, clients, settings);
        });
        let (mut ws, _) = tungstenite::connect(format!("ws://127.0.0.1:{port}")).unwrap();
        thread::sleep(Duration::from_millis(100));

        // 未鉴权的连接不应该收到主动推送。
        clients_for_test.broadcast(
            &json!({"operation":"NewMessage", "authorization":"test-secret", "chatName":"demo"})
                .to_string(),
        );
        ws.send(Message::text("not json")).unwrap();
        let message = ws.read().unwrap();
        let value: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        assert_eq!(value["ok"], false);
        assert_eq!(value["why"], "未验证");

        ws.send(Message::text(
            json!({"operation":"GetChatNames", "authorization":"wrong"}).to_string(),
        ))
        .unwrap();
        let message = ws.read().unwrap();
        let value: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        assert_eq!(value["why"], "未验证");

        ws.send(Message::text(
            json!({"operation":"GetChatNames", "authorization":"test-secret"}).to_string(),
        ))
        .unwrap();
        let request = request_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("authorized request forwarded");
        assert_eq!(request.payload["operation"], "GetChatNames");
        request
            .reply
            .send(json!({"chatNames":["demo"]}).to_string())
            .unwrap();
        let message = ws.read().unwrap();
        let value: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        assert_eq!(value["chatNames"][0], "demo");

        // 已鉴权后才收到广播；后续每个请求仍要求正确的 authorization。
        clients_for_test.broadcast(
            &json!({"operation":"NewMessage", "authorization":"test-secret", "chatName":"demo"})
                .to_string(),
        );
        let message = ws.read().unwrap();
        let value: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        assert_eq!(value["operation"], "NewMessage");

        ws.send(Message::text(
            json!({"operation":"GetChatNames"}).to_string(),
        ))
        .unwrap();
        let message = ws.read().unwrap();
        let value: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        assert_eq!(value["why"], "未验证");

        ws.send(Message::text(
            json!({"operation":"NotAnOperation", "authorization":"test-secret"}).to_string(),
        ))
        .unwrap();
        let message = ws.read().unwrap();
        let value: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        assert!(value["why"].as_str().unwrap().contains("未知操作"));

        drop(ws);
        server.join().unwrap();
    }

    #[test]
    #[ignore = "需要占用本地 WebSocket 端口并启动服务器"]
    fn live_server_answers_directly() {
        let settings = crate::config::get();
        let layout = Layout::from_config(settings);
        let translate = crate::localization::load();
        let handle = thread::spawn(move || {
            let _ = websocket_mode_main(settings, &layout, &translate);
        });
        thread::sleep(Duration::from_millis(500));
        let (mut socket, _) =
            tungstenite::connect(format!("ws://127.0.0.1:{}", settings.websocket_port))
                .expect("connect to local ws server");
        socket.send(Message::text("not json")).unwrap();
        let reply = socket.read().unwrap();
        let value: Value = serde_json::from_str(reply.to_text().unwrap()).unwrap();
        assert_eq!(value["ok"], false);
        assert!(value["why"].as_str().unwrap().contains("JSON"));

        socket
            .send(Message::text(
                json!({"operation":"NotAnOperation"}).to_string(),
            ))
            .unwrap();
        let reply = socket.read().unwrap();
        let value: Value = serde_json::from_str(reply.to_text().unwrap()).unwrap();
        assert_eq!(value["ok"], false);
        assert!(value["why"].as_str().unwrap().contains("未知操作"));

        crate::CANCELLED.store(true, Ordering::SeqCst);
        let _ = handle.join();
        crate::CANCELLED.store(false, Ordering::SeqCst);
    }
}
