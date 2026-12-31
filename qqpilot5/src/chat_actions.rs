//! HTTP 模式（`main` 里的自动回复循环）与 WebSocket 模式共用的界面动作。
//!
//! 这里只负责“找到未读会话 → 打开 → 读取消息 → 退出会话 → 发送”这些会操作 QQ
//! 界面的动作；所有调用都应该在同一个线程（主线程）里进行：无障碍树的 COM
//! 对象、鼠标键盘输入不能并发交错。

use crate::accessibility;
use crate::chat_content::ChatContent;
use crate::clipboard;
use crate::config;
use crate::conversation;
use crate::gui_operation;
use crate::localization;
use crate::log;
use crate::positions::{PointI, RectI};
use crate::sleep;
use crate::vision;
use serde_json::Value;

/// 按配置里的窗口尺寸换算出来的一组界面坐标。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Layout {
    pub chat_list: RectI,
    pub conversation: RectI,
    pub comment_section: RectI,
    pub start_dragging: PointI,
    pub end_dragging: PointI,
    pub chat_button: PointI,
    pub at_place: RectI,
    pub upload_image_possible: RectI,
    pub copy_button_possible: RectI,
    pub record_audio_possible: RectI,
    pub recording_audio_possible: RectI,
    pub upload_file_possible: RectI,
}

impl Layout {
    pub(crate) fn from_config(settings: &config::Config) -> Self {
        let size: (i32, i32) = (
            (settings.width as f32 * settings.scale) as i32,
            (settings.height as f32 * settings.scale) as i32,
        );
        Self {
            chat_list: crate::positions::to_actual_size(
                crate::positions::CHAT_LIST_BBOX_RELATIVE_SIZE,
                size,
            ),
            conversation: crate::positions::to_actual_size(
                crate::positions::CONVERSATION_BBOX_RELATIVE_SIZE,
                size,
            ),
            comment_section: crate::positions::to_actual_size(
                crate::positions::COMMENT_SECTION_BBOX_RELATIVE_SIZE,
                size,
            ),
            start_dragging: crate::positions::to_actual_point(
                crate::positions::START_DRAGGING_RELATIVE_POSITION,
                size,
            ),
            end_dragging: crate::positions::to_actual_point(
                crate::positions::END_DRAGGING_RELATIVE_POSITION,
                size,
            ),
            chat_button: crate::positions::to_actual_point(
                crate::positions::CHAT_BUTTON_RELATIVE_POSITION,
                size,
            ),
            at_place: crate::positions::to_actual_size(
                crate::positions::AT_PLACE_BBOX_RELATIVE_SIZE,
                size,
            ),
            upload_image_possible: crate::positions::to_actual_size(
                crate::positions::UPLOAD_IMAGE_POSSIBLE_BBOX_RELATIVE_SIZE,
                size,
            ),
            copy_button_possible: crate::positions::to_actual_size(
                crate::positions::COPY_BUTTON_POSSIBLE_BBOX_RELATIVE_SIZE,
                size,
            ),
            record_audio_possible: crate::positions::to_actual_size(
                crate::positions::RECORD_AUDIO_POSSIBLE_BBOX_RELATIVE_SIZE,
                size,
            ),
            recording_audio_possible: crate::positions::to_actual_size(
                crate::positions::RECORDING_AUDIO_POSSIBLE_BBOX_RELATIVE_SIZE,
                size,
            ),
            upload_file_possible: crate::positions::to_actual_size(
                crate::positions::UPLOAD_FILE_POSSIBLE_BBOX_RELATIVE_SIZE,
                size,
            ),
        }
    }
}

/// 红点检测：无障碍模式下读树上的未读角标，否则用原来的颜色匹配。
pub(crate) fn find_unread_point(settings: &config::Config, layout: &Layout) -> (u32, u32) {
    if settings.accessibility_tree {
        return match accessibility::unread_chat_point(settings.at_detect) {
            Ok(Some((x, y))) => (x.max(0) as u32, y.max(0) as u32),
            Ok(None) => (0, 0),
            Err(error) => {
                log::debug(format!("无障碍树读取未读消息失败: {error}"));
                (0, 0)
            }
        };
    }
    let mut contain = if settings.at_detect {
        vision::screenshot(layout.at_place);
        sleep::ms(200);
        vision::contains_red_dot(vision::rect((
            0,
            0,
            layout.at_place.2 - layout.at_place.0,
            layout.at_place.3 - layout.at_place.1,
        )))
    } else {
        vision::screenshot(layout.chat_list);
        sleep::ms(200);
        vision::contains_red_dot(vision::rect((
            0,
            0,
            layout.chat_list.2 - layout.chat_list.0,
            layout.chat_list.3 - layout.chat_list.1,
        )))
    };
    if contain == (0, 0) {
        return (0, 0);
    }
    contain.0 += (if settings.at_detect {
        layout.at_place.0
    } else {
        layout.chat_list.0
    })
    .unsigned_abs();
    contain.1 += (if settings.at_detect {
        layout.at_place.1
    } else {
        layout.chat_list.1
    })
    .unsigned_abs();
    contain
}

/// 打开一条未读会话：无障碍直接触发优先，失败退回点击红点坐标。
pub(crate) fn open_unread_chat(settings: &config::Config, point: (u32, u32)) {
    let opened_by_invoke = if settings.accessibility_tree && settings.accessibility_direct_action {
        match accessibility::invoke_unread_chat(settings.at_detect) {
            Ok(opened) => opened,
            Err(error) => {
                log::debug(format!(
                    "无障碍树直接触发未读会话失败，回退鼠标点击: {error}"
                ));
                false
            }
        }
    } else {
        false
    };
    if !opened_by_invoke {
        gui_operation::click_red_dot(point.0 as i32, point.1 as i32);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CopyAction {
    /// 已经通过无障碍树的 InvokePattern 触发“复制”。
    Invoked,
    /// 需要鼠标点击该屏幕坐标（按钮中心）。
    Click((i32, i32)),
    /// 没找到复制按钮。
    Unavailable,
}

/// 快速模式：把无障碍树里的文本消息转换成给模型/WebSocket 用的 [`ChatContent`]。
pub(crate) fn build_fast_chat_contents(
    messages: Vec<accessibility::TreeMessage>,
    own_name: &str,
) -> Vec<ChatContent> {
    messages
        .into_iter()
        .filter(|message| !message.offscreen)
        .filter_map(|message| {
            let text = message.text.trim();
            if text.is_empty() {
                return None;
            }
            let username = accessibility::lookup_username(text).unwrap_or_else(|| {
                if message.own_by_myself {
                    own_name.trim().to_string()
                } else if !message.sender.trim().is_empty() {
                    message.sender.trim().to_string()
                } else {
                    "未知".to_string()
                }
            });
            Some(ChatContent::new(
                username,
                Vec::new(),
                text.to_string(),
                message.time,
                message.own_by_myself,
            ))
        })
        .collect()
}

fn wait_copy_button(timeout: std::time::Duration) -> Option<(i32, i32)> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match accessibility::copy_button_rect() {
            Ok(Some((left, top, right, bottom))) => {
                return Some(((left + right) / 2, (top + bottom) / 2));
            }
            Ok(None) => {}
            Err(error) => {
                log::debug(format!("无障碍树读取复制按钮失败: {error}"));
                return None;
            }
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        sleep::ms(200);
    }
}

fn wait_invoke_copy_button(timeout: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match accessibility::invoke_copy_button() {
            Ok(true) => return true,
            Ok(false) => {}
            Err(error) => {
                log::debug(format!("无障碍树直接触发复制按钮失败: {error}"));
                return false;
            }
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        sleep::ms(200);
    }
}

/// 读取当前已经打开的会话的全部消息。
///
/// 快速模式直接用无障碍树文本；否则沿用拖选 + 复制，并可在框选前后维护
/// “文字 -> 用户名”对应表。
pub(crate) fn collect_open_chat_messages(
    settings: &config::Config,
    layout: &Layout,
    character_name: &str,
    translate: &Value,
) -> Result<Vec<ChatContent>, String> {
    let accessibility_tree = settings.accessibility_tree;
    let fast_mode = accessibility_tree && settings.accessibility_fast_mode;
    let learn_usernames =
        accessibility_tree && !fast_mode && settings.accessibility_best_effort_usernames;

    if fast_mode {
        let messages = accessibility::chat_messages()
            .map_err(|error| format!("无障碍树快速模式读取消息失败: {error}"))?;
        let contents = build_fast_chat_contents(messages, character_name);
        if contents.is_empty() {
            return Err(localization::get(translate, "warning.message.notextracted"));
        }
        return Ok(contents);
    }

    // “尽力提供用户名”：框选前先读一次树上的消息列表。
    let messages_before = if learn_usernames {
        match accessibility::chat_messages() {
            Ok(messages) => Some(messages),
            Err(error) => {
                log::debug(format!("无障碍树读取框选前的消息列表失败: {error}"));
                None
            }
        }
    } else {
        None
    };

    gui_operation::drag_from_to_simple(
        layout.start_dragging.0,
        layout.start_dragging.1,
        layout.end_dragging.0,
        layout.end_dragging.1,
    );
    sleep::ms(500);

    // 框选后再读一次，作为匹配用户名的第二次快照。
    let messages_after = if learn_usernames {
        match accessibility::chat_messages() {
            Ok(messages) => Some(messages),
            Err(error) => {
                log::debug(format!("无障碍树读取框选后的消息列表失败: {error}"));
                None
            }
        }
    } else {
        None
    };

    gui_operation::goto_center(layout.conversation);
    sleep::ms(500);

    clipboard::set_text("");

    let copy_action: CopyAction = if accessibility_tree {
        if settings.accessibility_direct_action {
            if wait_invoke_copy_button(std::time::Duration::from_secs(3)) {
                CopyAction::Invoked
            } else {
                wait_copy_button(std::time::Duration::from_secs(1))
                    .map(CopyAction::Click)
                    .unwrap_or(CopyAction::Unavailable)
            }
        } else {
            wait_copy_button(std::time::Duration::from_secs(3))
                .map(CopyAction::Click)
                .unwrap_or(CopyAction::Unavailable)
        }
    } else {
        vision::screenshot(layout.copy_button_possible);
        sleep::ms(1000);
        let copy_points = vision::find_templates(vision::SCREENSHOT_FILE, "./copy.png", 30, 1)
            .unwrap_or_else(|_| {
                panic!(
                    "{}",
                    localization::get(translate, "error.matchtemplate.failed")
                )
            });
        copy_points
            .first()
            .map(|&(x, y)| {
                CopyAction::Click((
                    x as i32 + layout.copy_button_possible.0,
                    y as i32 + layout.copy_button_possible.1,
                ))
            })
            .unwrap_or(CopyAction::Unavailable)
    };
    if copy_action == CopyAction::Unavailable && settings.tab_after_match_template_failed {
        log::print(localization::get(translate, "error.matchtemplate.failed"));
        for _ in 0..(settings.scroll * 2) {
            sleep::ms(400);
            gui_operation::scroll_down(480);
        }
        sleep::ms(400);

        gui_operation::click_center(layout.comment_section);
        for _ in 0..settings.tab_times {
            gui_operation::tab();
            sleep::ms(400);
        }
        gui_operation::press_key("enter");
        sleep::ms(200);
    } else if let CopyAction::Click((x, y)) = copy_action {
        sleep::ms(800);
        gui_operation::click_precise(x, y);
        sleep::ms(1500);
    } else if copy_action == CopyAction::Invoked {
        sleep::ms(1500);
    } else {
        return Err(localization::get(translate, "warning.message.notextracted"));
    }

    let chat_content_text = clipboard::get_text();
    if chat_content_text.is_empty() {
        return Err(localization::get(translate, "warning.message.notextracted"));
    }

    let parsed = conversation::parse_chat_log(&chat_content_text, character_name);
    if learn_usernames {
        match (messages_before.as_ref(), messages_after.as_ref()) {
            (Some(before), Some(after)) => {
                let matched = accessibility::learn_usernames_from_copy(&parsed, before, after);
                log::debug(format!("无障碍用户名对应表：本次匹配 {matched} 条消息"));
            }
            _ => {
                log::debug("无障碍用户名对应表：框选前或框选后的消息列表读取失败，跳过本次学习");
            }
        }
    }
    Ok(parsed)
}

/// 对应原 `Program.GoBack`：退出当前会话。
pub(crate) fn exit_chat(settings: &config::Config, layout: &Layout) {
    // 存在问题：朝下滚动，第一个聊天名称会点击到预期外的位置，要先向上滚动回去，滚动多少不知道，所以停用。
    // if settings.accessibility_tree && go_back_accessibility() {
    //     crate::sleep::ms_output((settings.sleep * 1000) as u64);
    //     return;
    // }
    let mut count = 0;
    loop {
        gui_operation::click(
            layout.chat_button.0 + (100.0 * settings.scale) as i32,
            layout.chat_button.1 + (80.0 * settings.scale) as i32,
        );
        sleep::ms(3000);

        if count > 2 {
            break;
        }
        count += 1;

        vision::screenshot(layout.upload_image_possible);
        sleep::ms(1500);
        let upload_points =
            vision::find_templates(vision::SCREENSHOT_FILE, "./uploadImage.png", 30, 1)
                .unwrap_or_default();
        if !upload_points.is_empty() {
            log::print(format!("({},{})", upload_points[0].0, upload_points[0].1));
            continue;
        }
        if settings.remote_audios {
            vision::screenshot(layout.recording_audio_possible);
            let points = vision::find_templates(vision::SCREENSHOT_FILE, "./recording.png", 30, 1)
                .unwrap_or_default();
            if !points.is_empty() {
                log::print(format!("({},{})", points[0].0, points[0].1));
                continue;
            }
        }
        vision::screenshot(layout.copy_button_possible);
        sleep::ms(1500);
        let copy_points = vision::find_templates(vision::SCREENSHOT_FILE, "./copy.png", 30, 1)
            .unwrap_or_default();
        if !copy_points.is_empty() {
            log::print(format!("({},{})", copy_points[0].0, copy_points[0].1));
            continue;
        }

        break;
    }
    crate::sleep::ms_output((settings.sleep * 1000) as u64);
}

#[allow(dead_code)]
fn go_back_accessibility() -> bool {
    match accessibility::in_conversation() {
        Ok(true) => {}
        Ok(false) => return true,
        Err(error) => {
            log::debug(format!("无障碍树判断会话状态失败: {error}"));
            return false;
        }
    }
    for attempt in 0..=2 {
        let point = match accessibility::first_chat_name_point() {
            Ok(Some(point)) => point,
            Ok(None) => {
                log::debug("无障碍树里没有找到第一个聊天名称".to_string());
                return false;
            }
            Err(error) => {
                log::debug(format!("无障碍树读取第一个聊天名称失败: {error}"));
                return false;
            }
        };
        gui_operation::click(point.0, point.1);
        sleep::ms(3000);
        match accessibility::in_conversation() {
            Ok(false) => return true,
            Ok(true) => {
                if attempt == 2 {
                    return false;
                }
            }
            Err(error) => {
                log::debug(format!("无障碍树判断是否退出会话失败: {error}"));
                return false;
            }
        }
    }
    false
}

/// 在当前已经打开的会话里发送一条消息（文本 + 附件本地路径）。
///
/// 文本直接复用 `gui_operation::send_text`；附件复用 HTTP 模式同一套上传流程。
pub(crate) fn send_current_chat(
    settings: &config::Config,
    layout: &Layout,
    translate: &Value,
    content: &str,
    images: &[String],
    audios: &[String],
    files: &[String],
) -> Result<(), String> {
    let has_content = !content.trim().is_empty();
    if !has_content && images.is_empty() && audios.is_empty() && files.is_empty() {
        return Err("消息内容为空".to_string());
    }
    gui_operation::click_center(layout.comment_section);
    gui_operation::clear_input_section();
    if has_content {
        gui_operation::send_text(content, layout.comment_section, settings.max_output);
    }
    crate::upload_attachments(
        settings.scale,
        translate,
        layout.upload_image_possible,
        layout.record_audio_possible,
        layout.recording_audio_possible,
        layout.upload_file_possible,
        images,
        audios,
        files,
    );
    sleep::ms(1000);
    Ok(())
}
