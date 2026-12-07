//! GUI/输入操作封装（对应 C# 的 `GUIOperation.cs`）。
//!
//! 所有坐标都是"实际屏幕坐标"；相对坐标 -> 实际坐标的换算在
//! [`crate::positions`] 里完成，本模块只负责调用原生 DLL。

use std::thread;
use std::time::Duration;

use crate::clipboard;
use crate::config;
use crate::localization;
use crate::log::{self, Color};
use crate::native;
use crate::positions::{PointI, RectI};
use crate::send::send_message;
use crate::sleep;
pub const SEP: &str = "[[NEXT]]";

// static config:std::sync::OnceLock<config::Config> T;
/// 对应 `GUIOperation.Init()`：设置 DPI 感知并按需加载 DLL。
pub fn init() -> bool {
    let l = localization::load();
    let success: bool = native::input_event().dpi_awareness_prologue();
    if !success {
        println!("{}", localization::get(&l, "warning.dpi"));
    }
    success
}

// --- 鼠标 ---
pub fn clear_input_section() {
    hot_key("ctrl", "a");
    sleep::ms(200);
    press_key("backspace");
    sleep::ms(200);
}

fn mouse_move_selector(x: u32, y: u32) {
    if config::get().mouse_smooth_move {
        native::input_event().smooth_mouse_goto(x, y);
    } else {
        native::input_event().mouse_goto(x, y);
    }
}
/// 对应 `GUIOperation.Click(x, y)`：先平滑移动再左键单击。
pub fn click(x: i32, y: i32) -> bool {
    native::input_event().l_click(x as u32, y as u32)
}

/// 对应 `GUIOperation.getAreaCenter`。
///
pub fn get_area_center(area: RectI) -> PointI {
    let pos1 = area.0 + ((area.2 - area.0) % 2);
    let pos2 = area.1 + ((area.3 - area.1) % 2);
    (pos1, pos2)
}

/// 对应 `GUIOperation.ClickCenter`。
pub fn click_center(area: RectI) -> bool {
    let (x, y) = get_area_center(area);
    click(x, y)
}

/// 对应 `GUIOperation.Goto`。
pub fn goto(x: i32, y: i32) {
    mouse_move_selector(x as u32, y as u32);
}

/// 对应 `GUIOperation.GotoCenter`。
pub fn goto_center(area: RectI) {
    let (x, y) = get_area_center(area);
    goto(x, y);
}

/// 对应 `GUIOperation.ScrollDown`。
pub fn scroll_down(delta: i32) -> bool {
    native::input_event().scroll_down(delta)
}

/// 对应 `GUIOperation.DragFromToSimple`：按下 -> 移动到终点 -> 等待 `scroll` 秒 -> 抬起。
pub fn drag_from_to_simple(x1: i32, y1: i32, x2: i32, y2: i32) {
    let input = native::input_event();
    mouse_move_selector(x1 as u32, y1 as u32);
    thread::sleep(Duration::from_millis(100));
    input.mouse_down();
    thread::sleep(Duration::from_millis(100));
    mouse_move_selector(x2 as u32, y2 as u32);
    thread::sleep(Duration::from_secs(config::get().scroll.max(0) as u64));
    input.mouse_up();
}

pub fn mouse_down(x1: i32, y1: i32) {
    let input = native::input_event();
    mouse_move_selector(x1 as u32, y1 as u32);
    thread::sleep(Duration::from_millis(100));
    input.mouse_down();
}

pub fn mouse_up(x2: i32, y2: i32) {
    let input = native::input_event();
    mouse_move_selector(x2 as u32, y2 as u32);
    thread::sleep(Duration::from_secs(config::get().scroll.max(0) as u64));
    input.mouse_up();
}
// --- 键盘 ---

pub fn press_key(key_name: &str) {
    let translate = localization::load();
    let vk = native::input_event().get_vk_key(&key_name.to_uppercase());
    if vk == 0 {
        log::error(format!(
            "{}: {key_name}",
            localization::get(&translate, "error.key.modifier")
        ));
    }
    // assert!(
    //     vk != 0,
    //     "{}: {key_name}",
    //     localization::get(&translate, "error.key.unknown")
    // );
    native::input_event().press(vk);
}

// pub fn key_down(key_name: &str) {
//     let translate = localization::load();
//     let vk = native::input_event().get_vk_key(&key_name.to_uppercase());
//     if vk == 0 {
//         log::error(format!(
//             "{}: {key_name}",
//             localization::get(&translate, "error.key.modifier")
//         ));
//     }
//     // assert!(
//     //     vk != 0,
//     //     "{}: {key_name}",
//     //     localization::get(&translate, "error.key.unknown")
//     // );
//     native::input_event().key_down(vk);
// }

// pub fn key_up(key_name: &str) {
//     let translate = localization::load();
//     let vk = native::input_event().get_vk_key(&key_name.to_uppercase());
//     if vk == 0 {
//         log::error(format!(
//             "{}: {key_name}",
//             localization::get(&translate, "error.key.modifier")
//         ));
//     }
//     // assert!(
//     //     vk != 0,
//     //     "{}: {key_name}",
//     //     localization::get(&translate, "error.key.unknown")
//     // );
//     native::input_event().key_up(vk);
// }

/// 对应 `GUIOperation.HotKey`。
pub fn hot_key(modifier: &str, key: &str) {
    let translate = localization::load();
    let input = native::input_event();
    let mod_vk = input.get_vk_key(&modifier.to_uppercase());
    let key_vk = input.get_vk_key(&key.to_uppercase());
    // assert!(
    //     mod_vk != 0,
    //     "{}: {modifier}",
    //     localization::get(&translate, "error.key.modifier")
    // );
    if mod_vk == 0 {
        log::error(format!(
            "{}: {modifier}",
            localization::get(&translate, "error.key.modifier")
        ));
    }
    // assert!(
    //     key_vk != 0,
    //     "{}: {key}",
    //     localization::get(&translate, "error.key.press")
    // );
    if key_vk == 0 {
        log::error(format!(
            "{}: {key}",
            localization::get(&translate, "error.key.modifier")
        ));
    }
    input.hot_key(mod_vk, key_vk);
}

/// 对应 `GUIOperation.Tab`。
pub fn tab() {
    press_key("TAB");
}

/// 目标窗口的标题。`Focus2.dll` 按标题认窗口，Sandboxie 里查到的是
/// `[#] QQ [#]`，DLL 会把两种都算命中，所以这里只填原始标题。
const QQ_WINDOW_NAME: &str = "QQ";

/// 对应 `GUIOperation.Focus_`：把 QQ 窗口置顶/取消置顶并设成配置里的尺寸。
pub fn focus() {
    native::focus_qq_window().focus(QQ_WINDOW_NAME, config::get().auto_focusing);
}

// --- 输入框 ---

/// 对应 `GUIOperation.SendText`：按 `[[NEXT]]` 分段；每段再按 `max_output` 切成多条消息，
/// 每条消息内按 `\n` 分行发送（最后一行交给"发送"按钮）。
pub fn send_text(text: &str, comment_section: RectI, max_output: u16) {
    let translate = localization::load();
    log::set_color(Color::Green);
    log::print(format!(
        "{}{text}",
        localization::get(&translate, "info.sendmessage")
    ));

    for message in split_into_messages(text, usize::from(max_output)) {
        let inputs: Vec<&str> = message.split('\n').collect();
        for line in &inputs[..inputs.len() - 1] {
            paste_text_to_section(line, comment_section);
            press_key("ENTER");
            thread::sleep(Duration::from_millis(200));
        }

        paste_text_to_section(inputs[inputs.len() - 1], comment_section);
        click_center(comment_section);
        thread::sleep(Duration::from_millis(200));
        send_message();
    }
}

/// 把整段文本切成"逐条发送的消息"：先按 [`SEP`] 分段，再把每段按 `max_output` 切块。
///
/// 返回的每条消息里都不会残留 `SEP`（以前是把切好的块又用 `SEP` 拼回去，结果
/// `[[NEXT]]` 被原样粘贴进了聊天内容）。
fn split_into_messages(text: &str, max_output: usize) -> Vec<String> {
    text.split(SEP)
        .flat_map(|item| split_into_char_chunks(item, max_output))
        .collect()
}

/// 按字符数把一段文本切成若干块；`chunk_size` 为 0 时按 1 处理（不 panic）。
fn split_into_char_chunks(s: &str, chunk_size: usize) -> Vec<String> {
    let chunk_size = chunk_size.max(1);
    let mut chunks = Vec::with_capacity(s.len() / chunk_size + 1);
    let mut current = String::new();
    let mut count = 0;
    for c in s.chars() {
        if count == chunk_size {
            chunks.push(std::mem::take(&mut current));
            count = 0;
        }
        current.push(c);
        count += 1;
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}
/// 对应 `GUIOperation.PasteTextToSection`。
fn paste_text_to_section(text: &str, section: RectI) {
    if config::get().simulate_output_speed {
        for c in text.chars() {
            clipboard::set_text(&c.to_string());
            thread::sleep(Duration::from_millis(200));
            hot_key("ctrl", "v");
            thread::sleep(Duration::from_millis(300));
        }
    } else {
        clipboard::set_text(text);
        thread::sleep(Duration::from_millis(200));
        click_center(section);
        hot_key("ctrl", "v");
        thread::sleep(Duration::from_millis(800));
    }
}
#[cfg(test)]
mod tests {
    use super::{SEP, split_into_char_chunks, split_into_messages};
    use crate::native;

    #[test]
    fn move_test() {
        native::input_event().smooth_mouse_goto(100, 100);
        native::input_event().mouse_goto(50, 800);
    }

    #[test]
    fn chunk_by_chars() {
        assert_eq!(split_into_char_chunks("abcdef", 2), ["ab", "cd", "ef"]);
        assert_eq!(split_into_char_chunks("abcdef", 4), ["abcd", "ef"]);
        assert_eq!(split_into_char_chunks("abc", 10), ["abc"]);
        assert_eq!(split_into_char_chunks("", 10), Vec::<String>::new());
        // 按字符而不是字节切，中文不会切坏
        assert_eq!(split_into_char_chunks("中文测试", 2), ["中文", "测试"]);
        // chunk_size 为 0 不能 panic
        assert_eq!(split_into_char_chunks("ab", 0), ["a", "b"]);
    }

    #[test]
    fn messages_keep_sep_and_stay_within_limit() {
        let text = "aaaa[[NEXT]]bbbb";
        let messages = split_into_messages(text, 2);
        assert_eq!(messages, ["aa", "aa", "bb", "bb"]);
        // SEP 只能用来分段，绝不能出现在真正发出去的内容里
        assert!(messages.iter().all(|m| !m.contains(SEP)));
        // 每条消息都不超过上限
        assert!(messages.iter().all(|m| m.chars().count() <= 2));
    }
}
