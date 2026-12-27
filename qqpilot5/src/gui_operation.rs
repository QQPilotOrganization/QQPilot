//! GUI/输入操作封装（对应 C# 的 `GUIOperation.cs`）。
//!
//! 所有坐标都是"实际屏幕坐标"；相对坐标 -> 实际坐标的换算在
//! [`crate::positions`] 里完成，本模块只负责调用原生 DLL。

use std::thread;
use std::time::Duration;

use rand::Rng;

use crate::clipboard;
use crate::config;
use crate::localization;
use crate::log::{self, Color};
use crate::native;
use crate::positions::{PointI, RectI};
use crate::send::send_message;
use crate::sleep;
pub const SEP: &str = "[[NEXT]]";

/// 随机偏移范围：`(min_x, min_y, max_x, max_y)`，单位像素。
///
/// 返回的 `(x', y')` 满足 `x - min_x <= x' <= x + max_x`、
/// `y - min_y <= y' <= y + max_y`；贴到屏幕边缘时按 0 截断。
pub fn random_offset(x: u32, y: u32, min_x_min_y_max_x_max_y: (u8, u8, u8, u8)) -> (u32, u32) {
    let (min_x, min_y, max_x, max_y) = min_x_min_y_max_x_max_y;
    let mut rng = rand::rng();
    let entropy_x: u32 = rng.random();
    let entropy_y: u32 = rng.random();
    // let (entropy_x, entropy_y) = (n2,n3);
    (
        offset_axis(x, min_x, max_x, entropy_x),
        offset_axis(y, min_y, max_y, entropy_y),
    )
}

/// 普通点击用的默认偏移：以 `(x, y)` 为中心，上下左右各最多
/// `config.ini` 里 `random_offset_max` 个像素（默认 10）。
pub fn default_random_offset(x: u32, y: u32) -> (u32, u32) {
    let max = offset_max(config::get().random_offset_max);
    random_offset(x, y, (max, max, max, max))
}

/// 红点用的偏移：只往**左上角**偏，最多 `config.ini` 里 `red_dot_offset`
/// 个像素（默认 20）。
pub fn red_dot_offset(x: u32, y: u32) -> (u32, u32) {
    let max = offset_max(config::get().red_dot_offset);
    // (min_x, min_y, max_x, max_y) = (max, max, 0, 0)：只往左、只往上。
    random_offset(x, y, (max, max, 0, 0))
}

/// 单轴偏移：在 `[value - minus, value + plus]` 里均匀取一个点。
fn offset_axis(value: u32, minus: u8, plus: u8, entropy: u32) -> u32 {
    let span = u32::from(minus) + u32::from(plus);
    if span == 0 {
        return value;
    }
    let delta = entropy % (span + 1); // 0..=span
    let target = i64::from(value) - i64::from(minus) + i64::from(delta);
    target.clamp(0, i64::from(u32::MAX)) as u32
}

/// 把配置里的 u32 收敛成 range 用的 u8（0 表示不偏移）。
fn offset_max(value: u32) -> u8 {
    value.min(u32::from(u8::MAX)) as u8
}

/// 用系统自带的 `RtlGenRandom`（`SystemFunction036`）取两个 u32，不引入随机数库。
///
/// 取不到随机数时返回 `(0, 0)`（等于"不偏移"）：这只是抗检测用的抖动，
/// 不值得为了它让程序崩溃。
// fn random_u32_pair() -> (u32, u32) {
//     let mut rng=rand::rng();
//     let n2: u32 =rng.random_range(1..=6);
//     let mut buffer = [0u8; 8];
//     // SAFETY: 只写入我们自己持有的 8 字节缓冲区，长度与缓冲区大小一致。
//     let ok = unsafe { RtlGenRandom(buffer.as_mut_ptr().cast(), buffer.len() as u32) };
//     if !ok {
//         return (0, 0);
//     }
//     let x = u32::from_ne_bytes(buffer[..4].try_into().expect("4 字节"));
//     let y = u32::from_ne_bytes(buffer[4..].try_into().expect("4 字节"));
//     (x, y)
// }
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
/// 对应 `GUIOperation.Click(x, y)`：左键单击，坐标带随机偏移。
///
/// 偏移由 `config.ini` 的 `random_offset` / `random_offset_max` 控制；
/// 模板匹配出来的"图标左上角"这类小目标请改用 [`click_precise`]，
/// 否则偏移可能把点击带出图标。
pub fn click(x: i32, y: i32) -> bool {
    let (x, y) = if config::get().random_offset {
        default_random_offset(x as u32, y as u32)
    } else {
        (x as u32, y as u32)
    };
    native::input_event().l_click(x, y)
}

/// 不做随机偏移的点击：给模板匹配出来的图标左上角等小目标用。
pub fn click_precise(x: i32, y: i32) -> bool {
    native::input_event().l_click(x as u32, y as u32)
}

/// 红点的点击：往**左上角**随机偏移（红点在聊天列表项的角上，左上偏移仍落在同一项里）。
pub fn click_red_dot(x: i32, y: i32) -> bool {
    let (x, y) = if config::get().random_offset {
        red_dot_offset(x as u32, y as u32)
    } else {
        (x as u32, y as u32)
    };
    native::input_event().l_click(x, y)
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
/// 模拟输出时单个字符的输入方式。
#[derive(Debug, PartialEq, Eq)]
enum SimulatedInput {
    /// 通过剪贴板逐个粘贴。
    Paste(char),
    /// 用真实空格键输入：剪贴板里只放一个空格时 QQ 会忽略这次粘贴。
    Space,
}

/// 把一行文本拆成逐字输入的动作，保留开头、结尾和连续的空格。
fn simulated_inputs(text: &str) -> Vec<SimulatedInput> {
    text.chars()
        .map(|c| {
            if c == ' ' {
                SimulatedInput::Space
            } else {
                SimulatedInput::Paste(c)
            }
        })
        .collect()
}

/// 对应 `GUIOperation.PasteTextToSection`。
fn paste_text_to_section(text: &str, section: RectI) {
    if config::get().simulate_output_speed {
        for input in simulated_inputs(text) {
            match input {
                SimulatedInput::Paste(c) => send_char(c),
                SimulatedInput::Space => {
                    press_key("space");
                    thread::sleep(Duration::from_millis(300));
                }
            }
        }
    } else {
        clipboard::set_text(text);
        thread::sleep(Duration::from_millis(200));
        click_center(section);
        hot_key("ctrl", "v");
        thread::sleep(Duration::from_millis(800));
    }
}

fn send_char(c: char) {
    clipboard::set_text(&c.to_string());
    thread::sleep(Duration::from_millis(200));
    hot_key("ctrl", "v");
    thread::sleep(Duration::from_millis(300));
}
#[cfg(test)]
mod tests {
    use super::{
        SEP, SimulatedInput, default_random_offset, offset_axis, random_offset, red_dot_offset,
        simulated_inputs, split_into_char_chunks, split_into_messages,
    };
    use crate::{config, native};

    #[test]
    fn move_test() {
        native::input_event().smooth_mouse_goto(100, 100);
        native::input_event().mouse_goto(50, 800);
    }

    #[test]
    fn offset_axis_covers_the_whole_range() {
        // entropy = 0 取下限，= span 取上限，中间线性落点
        assert_eq!(offset_axis(100, 10, 5, 0), 90);
        assert_eq!(offset_axis(100, 10, 5, 10), 100);
        assert_eq!(offset_axis(100, 10, 5, 15), 105);
        // 上下都不偏移时原样返回
        assert_eq!(offset_axis(100, 0, 0, 12345), 100);
    }

    #[test]
    fn offset_axis_saturates_at_screen_edge() {
        // 5 - 20 会变成负数，按 0 截断
        assert_eq!(offset_axis(5, 20, 0, 0), 0);
        assert_eq!(offset_axis(5, 20, 0, 20), 5);
    }

    #[test]
    fn random_offset_stays_inside_requested_range() {
        for _ in 0..200 {
            let (x, y) = random_offset(500, 400, (10, 5, 20, 3));
            assert!((490..=520).contains(&x), "x 超出范围: {x}");
            assert!((395..=403).contains(&y), "y 超出范围: {y}");
        }
    }

    #[test]
    fn random_offset_actually_varies() {
        // 防止 RtlGenRandom 失败后悄悄退化成"永远不偏移"
        let mut seen = std::collections::HashSet::new();
        for _ in 0..50 {
            seen.insert(random_offset(1000, 1000, (100, 100, 100, 100)));
        }
        assert!(seen.len() > 10, "随机数没有变化: {seen:?}");
    }

    #[test]
    fn red_dot_offset_only_goes_up_left() {
        for _ in 0..100 {
            let (x, y) = red_dot_offset(1000, 900);
            assert!(x <= 1000 && y <= 900, "({x},{y}) 应该往左上偏");
            assert!(x >= 1000 - 255 && y >= 900 - 255, "({x},{y}) 偏太多");
        }
    }

    #[test]
    fn default_offset_is_symmetric() {
        for _ in 0..100 {
            let (x, y) = default_random_offset(1000, 900);
            assert!(x.abs_diff(1000) <= 255, "x 偏太多: {x}");
            assert!(y.abs_diff(900) <= 255, "y 偏太多: {y}");
        }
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

    #[test]
    fn simulated_inputs_preserve_every_space() {
        use SimulatedInput::{Paste, Space};

        assert_eq!(simulated_inputs("a b"), [Paste('a'), Space, Paste('b')]);
        // 开头、结尾和连续的多个空格都不能丢，也不能合并
        assert_eq!(
            simulated_inputs("  a  b "),
            [Space, Space, Paste('a'), Space, Space, Paste('b'), Space,]
        );
        assert_eq!(simulated_inputs(""), []);
        assert_eq!(simulated_inputs(" "), [Space]);
        // 中文、标点、制表符等非空格字符保持原来的粘贴方式
        assert_eq!(
            simulated_inputs("你好\t！"),
            [Paste('你'), Paste('好'), Paste('\t'), Paste('！')]
        );
    }

    #[test]
    fn random_move() {
        for _ in 0..10 {
            let (x, y) = if config::get().random_offset {
                default_random_offset(500 as u32, 500 as u32)
            } else {
                (500 as u32, 500 as u32)
            };
            println!("{x},{y}")
        }
    }
}
