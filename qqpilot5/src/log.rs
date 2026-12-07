//! 控制台日志与颜色（对应 C# 的 `Log.cs`）。
//!
//! C# 用 `Console.ForegroundColor` / `Console.ResetColor()`；这里直接调
//! Win32 `SetConsoleTextAttribute`，保持同样的语义（含"每次输出后自动恢复默认色"）。

use std::io::Write;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Console::{
    CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo, GetStdHandle, STD_OUTPUT_HANDLE,
    SetConsoleOutputCP, SetConsoleTextAttribute,
};

use file_rotate::{ContentLimit, FileRotate, compression::Compression, suffix::AppendCount};
use std::sync::{LazyLock, Mutex};

static LOG: LazyLock<Mutex<FileRotate<AppendCount>>> = LazyLock::new(|| {
    Mutex::new(FileRotate::new(
        "log.txt",
        AppendCount::new(1),
        ContentLimit::Bytes(512 * 1024),
        Compression::None,
        None,
    ))
});
static LOG_IN_MEM: LazyLock<Mutex<Vec<String>>> = LazyLock::new(|| Mutex::new(Vec::new()));
/// 内存里最多留多少行日志（`send_log` 打开、但一直没 `pop()` 时的兜底）。
const MAX_MEM_LOG: usize = 2000;
use chrono::Local;

use crate::config;
/// 对应 `System.ConsoleColor`。取值即 Win32 高 4 位/低 4 位的颜色索引。
/// 完整保留调色板（虽然当前只用到其中几种），便于按 C# 版继续调色。
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Color {
    Black = 0,
    DarkBlue = 1,
    DarkGreen = 2,
    DarkCyan = 3,
    DarkRed = 4,
    DarkMagenta = 5,
    DarkYellow = 6,
    Gray = 7,
    DarkGray = 8,
    Blue = 9,
    Green = 10,
    Cyan = 11,
    Red = 12,
    Magenta = 13,
    Yellow = 14,
    White = 15,
}

/// 对应 C# 的 `Log.Stat`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Debug,
    Normal,
    Warn,
    Error,
}

fn stdout_handle() -> HANDLE {
    // SAFETY: 只是取当前进程的标准输出句柄，不会失败到未定义行为。
    unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }
}

/// 进程启动时的原始控制台属性，用于 `reset()`。
fn original_attributes() -> u16 {
    static ORIGINAL: OnceLock<u16> = OnceLock::new();
    *ORIGINAL.get_or_init(|| {
        let handle = stdout_handle();
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Color::Gray as u16;
        }
        let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
        // SAFETY: info 是栈上已初始化、生命周期覆盖本次调用的结构体。
        if unsafe { GetConsoleScreenBufferInfo(handle, &mut info) } != 0 {
            info.wAttributes
        } else {
            Color::Gray as u16
        }
    })
}

fn apply(attributes: u16) {
    let handle = stdout_handle();
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return;
    }
    // SAFETY: 句柄来自 GetStdHandle，attributes 是合法的颜色位组合。
    unsafe { SetConsoleTextAttribute(handle, attributes) };
}

/// 对应 `Console.OutputEncoding = Encoding.UTF8`。
pub fn enable_utf8_output() {
    // SAFETY: 参数是合法的代码页编号。
    unsafe { SetConsoleOutputCP(65001) };
}

/// 对应 `Log.SetColor` / `Console.ForegroundColor = color`。
pub fn set_color(color: Color) {
    let attributes = original_attributes() & 0xFFF0 | (color as u16);
    apply(attributes);
}
// /// 对应 `Console.BackgroundColor = color`。
// pub fn set_background_color(color: Color) {
//     let attributes = original_attributes() & 0xFF0F | ((color as u16) << 4);
//     apply(attributes);
// }

/// 对应 `Console.ResetColor()`。
pub fn reset() {
    apply(original_attributes());
}

/// 当前控制台缓冲区宽度，对应 `Console.BufferWidth`；取不到时返回 80。
pub fn buffer_width() -> i32 {
    let handle = stdout_handle();
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return 80;
    }
    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    // SAFETY: 同 original_attributes。
    if unsafe { GetConsoleScreenBufferInfo(handle, &mut info) } != 0 {
        i32::from(info.dwSize.X)
    } else {
        80
    }
}

/// 对应 `Log.Print(target)`（默认 `Stat.NORMAL`）。
pub fn print(message: impl AsRef<str>) {
    print_with(message, Level::Normal);
}

/// 对应 `Log.Print(target, Log.Stat.WARN)`。
pub fn info(message: impl AsRef<str>) {
    print_with(message, Level::Normal);
}
/// 对应 `Log.Print(target, Log.Stat.WARN)`。
pub fn warn(message: impl AsRef<str>) {
    print_with(message, Level::Warn);
}

/// 对应 `Log.Print(target, Log.Stat.ERROR)`。
pub fn error(message: impl AsRef<str>) {
    print_with(message, Level::Error);
}

pub fn debug(message: impl AsRef<str>) {
    print_with(message, Level::Debug);
}
pub fn print_with(message: impl AsRef<str>, level: Level) {
    // 这里不能用 config::get()：配置加载过程中（warn_missing）也会走到日志，
    // 而 get() 会重入 OnceLock 的初始化闭包，直接死锁。try_get() 在加载期间返回 None，
    // 于是"加载阶段的日志不进内存缓冲"——本来也不需要。
    let collect_for_chat = config::try_get().is_some_and(|c| c.send_log);
    let timestamp = Local::now().format("%H:%M:%S");
    let mut output = format!("[{timestamp}]{}", message.as_ref());

    match level {
        Level::Debug => {
            output = format!("[DEBUG]{output}");
        }
        Level::Normal => {}
        Level::Warn => {
            output = format!("[WARN]{output}");
            set_color(Color::Yellow);
        }
        Level::Error => {
            output = format!("[ERR]{output}");
            set_color(Color::Red);
        }
    }
    // if let Ok(mut file) = OpenOptions::new().create(true).append(true).open("log.txt") {
    //     let _ = writeln!(file, "{output}");
    // }
    let mut f = LOG.lock().unwrap();
    if collect_for_chat {
        let mut m = LOG_IN_MEM.lock().unwrap();
        // 只留最近 MAX_MEM_LOG 行：没调用 pop() 的长时间运行也不至于把内存吃光。
        if m.len() >= MAX_MEM_LOG {
            let drop_count = m.len() - MAX_MEM_LOG + 1;
            m.drain(..drop_count);
        }
        m.push(output.clone());
    }

    if let Err(e) = writeln!(f, "{output}") {
        eprintln!("Log:{e}");
    }
    if level == Level::Debug && !cfg!(debug_assertions) {
        return;
    }
    println!("{output}");

    reset();
}
/// 取出（并清空）`send_log` 打开后缓存的日志行，供随消息一起发出。
pub fn pop() -> Vec<String> {
    let mut m = LOG_IN_MEM.lock().unwrap();
    std::mem::take(&mut *m)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_and_remove_old_file() {
        let mut f = LOG.lock().unwrap();
        std::fs::remove_file("log.txt").unwrap_or(());
        // 每行 ~8KB，写 100 行就是 800KB，足够越过 512KB 的轮转阈值。
        // （原来是一行一行挤 170 字节写一万次：百万级的小写调用在这台机器上要跑 40 多秒，
        //   换成少数几次大写入，轮转逻辑照样被测到，时间降到毫秒级。）
        let line = "0123456789abcdef".repeat(512);
        for o in 0..100 {
            if let Err(e) = writeln!(f, "{o}{line}") {
                eprintln!("Log:{e}");
            }
        }
        //理所应当地存在两个文件
        std::fs::remove_file("log.txt").unwrap();
        std::fs::remove_file("log.txt.1").unwrap();
    }
}
