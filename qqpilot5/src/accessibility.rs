//! 无障碍树模式（UI Automation）。
//!
//! 功能移植自 `VisionQQ_C/xAccessable`（C++，直接调用 Windows UI Automation COM），
//! 并针对 QQPilot 的需要补充了当前聊天、群成员与复制按钮的读取。
//!
//! 所有函数都必须在同一个线程内调用：`UIAutomation::new()` 会为该线程初始化 COM，
//! `UIElement` 里的 COM 指针不能跨线程传递。主流程在 `main` 线程里逐次调用即可。
//!
//! QQ 是 Chromium 窗口（`Chrome_WidgetWin_1`），只有在进程完整性级别不低于 Medium
//! 时才能看到网页内部的 Raw View 节点；低完整性进程（例如在沙箱里）只能看到
//! 最外层的空壳窗口。

// `current_chat` / `group_members` 等读取接口先提供给后续的 websocket 模式使用，
// 当前主流程只用到未读与复制按钮，先不让编译器报未使用。
#![allow(dead_code)]

use uiautomation::types::{ControlType, Handle, Rect, ScrollAmount};
use uiautomation::{UIAutomation, UIElement, UITreeWalker};
use windows::Win32::Foundation::HWND as WindowsHwnd;
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowRect, GetWindowTextW, IsIconic, IsWindow, IsWindowVisible,
};

use crate::localization;
use crate::positions::{PointI, RectI};

use std::borrow::Borrow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, OnceLock};

/// 有容量上限的简单 FIFO 映射，用来缓存长期运行期间积累的数据。
///
/// 插入新键时按先进先出淘汰；更新已有键只改值，不改变它的队列位置。
pub struct FIFOMap<K, V> {
    map: HashMap<K, V>,
    order: VecDeque<K>,
    capacity: usize,
}

impl<K: Eq + std::hash::Hash + Clone, V> FIFOMap<K, V> {
    pub fn new(capacity: usize) -> Self {
        Self {
            map: HashMap::with_capacity(capacity),
            order: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    pub fn insert(&mut self, key: K, value: V) -> Option<(K, V)> {
        if self.capacity == 0 {
            return Some((key, value));
        }
        // 如果键已存在，只更新值，不改变插入顺序（FIFO语义）
        if let Some(old_val) = self.map.get_mut(&key) {
            *old_val = value;
            return None;
        }

        // 达到容量上限时，淘汰最早插入的键
        let evicted = if self.map.len() >= self.capacity {
            self.order
                .pop_front()
                .and_then(|old_key| self.map.remove(&old_key).map(|old_val| (old_key, old_val)))
        } else {
            None
        };

        self.order.push_back(key.clone());
        self.map.insert(key, value);
        evicted
    }

    pub fn get<Q: ?Sized + std::hash::Hash + Eq>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.map.get(key)
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }
}

/// QQ 会话列表中的一条会话。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Chat {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// 是否在滚动区域的可见范围之外（`CurrentIsOffscreen`）。
    pub offscreen: bool,
    /// 未读数：`0` 无未读；`-1` 有未读圆点（非数字角标）；正数为数字角标。
    /// 对应 C++ 版的 `unread_count`。
    pub unread_count: i32,
}

/// 当前打开的聊天。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CurrentChat {
    pub name: String,
    /// 群聊人数（标题旁的 `(N)`）；私聊等没有人数时为 `None`。
    pub member_count: Option<usize>,
}

/// 群成员列表里的一项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GroupMember {
    pub name: String,
    /// 群成员标签，例如 `群主`、`管理员`；没有标签时为 `None`。
    pub role: Option<String>,
}

/// 当前群聊的成员列表。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GroupMemberList {
    pub members: Vec<GroupMember>,
    /// 从“群聊成员 N”解析出的总人数；读不到时为 `None`。
    pub total: Option<usize>,
}

/// 从聊天消息区（`ml-list` 的 `ml-item`）里读出的一条消息。
///
/// 无障碍树里只有文本消息的内容真正可用；图片、语音等非文本消息这里不提取。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TreeMessage {
    /// `ml-item` 的 automationId（QQ 给每条消息的唯一数字 id）。
    pub id: String,
    /// `avatar-span` / `user-name` 里的发送者昵称（树里读不到时为空）。
    pub sender: String,
    /// 文本消息的正文（只拼接 `message-content` 里的 Text；没有文本时为空）。
    pub text: String,
    /// `message__timestamp` 里的时间文本。
    pub time: String,
    pub own_by_myself: bool,
    pub offscreen: bool,
}

// 遍历保护上限：与 C++ 版一致，防止异常 Provider 让我们无限遍历。
const MAX_NODES: usize = 200_000;
const MAX_DEPTH: usize = 4096;

// ---------------------------------------------------------------------------
// QQ 窗口查找（移植自 xAccessable.cpp 的 FindQQWindow / IsWindowReady）
// ---------------------------------------------------------------------------

struct WindowSearch {
    first_qq: HWND,
    first_ready: HWND,
}

fn window_text(hwnd: HWND) -> String {
    let mut buffer = [0u16; 512];
    // SAFETY: hwnd 来自 EnumWindows；buffer 是本函数栈上长度为 512 的数组。
    let len = unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
    let len = len.max(0) as usize;
    String::from_utf16_lossy(&buffer[..len.min(buffer.len())])
}

fn window_class(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: 同上。
    let len = unsafe { GetClassNameW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
    let len = len.max(0) as usize;
    String::from_utf16_lossy(&buffer[..len.min(buffer.len())])
}

fn window_ready(hwnd: HWND) -> bool {
    // SAFETY: hwnd 来自 EnumWindows。
    let (is_window, visible, iconic) = unsafe {
        (
            IsWindow(hwnd) != 0,
            IsWindowVisible(hwnd) != 0,
            IsIconic(hwnd) != 0,
        )
    };
    if !is_window || !visible || iconic {
        return false;
    }
    let mut rect = RECT::default();
    // SAFETY: rect 是本函数栈上的有效内存。
    if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
        return false;
    }
    rect.right - rect.left >= 300
        && rect.bottom - rect.top >= 300
        && rect.top > -30000
        && rect.left > -30000
}

/// 当前进程的完整性级别 RID：0x0000 Untrusted、0x1000 Low、0x2000 Medium……。
///
/// QQ 的 Chromium 无障碍树不会暴露给 Low/Untrusted 客户端，这时只能看到空的窗口壳，
/// 提前判断可以给出比“找不到会话列表”更明确的提示。
fn process_integrity_rid() -> Option<u32> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
        TOKEN_QUERY, TokenIntegrityLevel,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token = std::ptr::null_mut();
    // SAFETY: 所有输出指针都指向本函数栈上的有效变量；缓冲区按 8 字节对齐。
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut needed: u32 = 0;
        let _ = GetTokenInformation(
            token,
            TokenIntegrityLevel,
            std::ptr::null_mut(),
            0,
            &mut needed,
        );
        if needed == 0 {
            CloseHandle(token);
            return None;
        }
        let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
        let ok = GetTokenInformation(
            token,
            TokenIntegrityLevel,
            buffer.as_mut_ptr().cast(),
            needed,
            &mut needed,
        );
        CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let label = &*(buffer.as_ptr() as *const TOKEN_MANDATORY_LABEL);
        let count = GetSidSubAuthorityCount(label.Label.Sid);
        if count.is_null() || *count == 0 {
            return None;
        }
        Some(*GetSidSubAuthority(label.Label.Sid, (*count - 1) as u32))
    }
}

unsafe extern "system" fn enum_qq_windows(hwnd: HWND, lparam: LPARAM) -> i32 {
    // SAFETY: lparam 是 find_qq_window 传入的 &mut WindowSearch。
    let search = unsafe { &mut *(lparam as *mut WindowSearch) };
    if window_text(hwnd) != "QQ" {
        return 1;
    }
    let class = window_class(hwnd);
    if class != "Chrome_WidgetWin_1" && class != "TXGuiFoundation" {
        return 1;
    }
    if search.first_qq.is_null() {
        search.first_qq = hwnd;
    }
    if search.first_ready.is_null() && window_ready(hwnd) {
        search.first_ready = hwnd;
        return 0;
    }
    1
}

/// 返回 `(hwnd, ready)`；优先取已就绪的 QQ 窗口，否则取第一个 QQ 窗口。
fn find_qq_window() -> Option<(HWND, bool)> {
    let mut search = WindowSearch {
        first_qq: std::ptr::null_mut(),
        first_ready: std::ptr::null_mut(),
    };
    // SAFETY: 回调只在本函数返回前被调用，search 在整个 EnumWindows 期间存活。
    unsafe {
        EnumWindows(
            Some(enum_qq_windows),
            (&mut search as *mut WindowSearch) as LPARAM,
        );
    }
    if !search.first_ready.is_null() {
        Some((search.first_ready, true))
    } else if !search.first_qq.is_null() {
        Some((search.first_qq, false))
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// UI Automation 上下文与遍历辅助
// ---------------------------------------------------------------------------

struct QqTree {
    _automation: UIAutomation,
    walker: UITreeWalker,
    root: UIElement,
}

fn open(require_ready: bool) -> Result<QqTree, String> {
    if matches!(process_integrity_rid(), Some(0 | 0x1000)) {
        return Err(
            "当前进程是 Low/Untrusted 完整性级别，QQ 的 Chromium 无障碍树对它不可见；\
             请把程序放到普通目录下运行（或把目录/程序文件的完整性级别设为 Medium）"
                .to_string(),
        );
    }
    // 测试二进制 / 其它调用方可能还没设置过进程 DPI 感知（正式程序启动时由
    // InputEvent.dll 的 DPIAwarenessPrologue 设置过）。DPI unaware 的进程拿不到
    // Chromium 的完整无障碍树，所以这里兜底设置一次。
    static PROCESS_DPI: std::sync::Once = std::sync::Once::new();
    PROCESS_DPI.call_once(|| {
        // SAFETY: 纯设置本进程的 DPI 感知；若已设置过会返回失败，忽略即可。
        unsafe {
            let _ = windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
                windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            );
        }
    });
    let translate = localization::load();

    // Chromium 的 UIA Provider 只对 DPI 感知的客户端返回完整树；与 C++ 版
    // ThreadDpiAwarenessGuard 一样，在调用线程上临时切到 PerMonitorV2。
    // SAFETY: 只是设置当前线程的 DPI 感知上下文。
    unsafe {
        windows_sys::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let (hwnd, ready) = find_qq_window()
        .ok_or_else(|| "未找到 QQ 窗口（需要标题为 QQ 的 Chrome_WidgetWin_1 窗口）".to_string())?;
    if require_ready && !ready {
        return Err(localization::get(&translate, "error.qq.window.notready"));
    }

    // 与 C++ 版 ComInitGuard 一致，用 STA 初始化当前线程。本进程通常在主线程先
    // 走到这里；重复初始化会返回 S_FALSE（仍是 STA），已经以别的套间模型初始化
    // 时返回 RPC_E_CHANGED_MODE，但 COM 本身可用，new_direct 照样能用。
    // SAFETY: 参数为空表示使用默认的 COM 初始化选项。
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }
    let automation =
        UIAutomation::new_direct().map_err(|e| format!("创建 UI Automation 失败: {e}"))?;
    let walker = automation
        .get_raw_view_walker()
        .map_err(|e| format!("创建 RawViewWalker 失败: {e}"))?;

    let handle: Handle = WindowsHwnd(hwnd).into();
    let root = automation
        .element_from_handle(handle)
        .map_err(|e| format!("获取 QQ 窗口的 UI Automation 元素失败: {e}"))?;

    Ok(QqTree {
        _automation: automation,
        walker,
        root,
    })
}

/// 与 C++ 版 `HasClassToken` 一致：class 名按空白拆分后有一个 token 完全相等。
fn has_class_token(class_name: &str, token: &str) -> bool {
    class_name.split_whitespace().any(|part| part == token)
}

fn children_of(walker: &UITreeWalker, element: &UIElement) -> Vec<UIElement> {
    let mut children = Vec::new();
    let mut current = match walker.get_first_child(element) {
        Ok(child) => child,
        Err(_) => return children,
    };
    loop {
        let next = walker.get_next_sibling(&current).ok();
        children.push(current);
        match next {
            Some(sibling) => current = sibling,
            None => break,
        }
    }
    children
}

/// 深度优先查找第一个 class 含 `token` 的后代（含 `root` 自己）。
fn find_first_by_class_token(
    walker: &UITreeWalker,
    root: &UIElement,
    token: &str,
) -> Option<UIElement> {
    let mut stack = vec![(root.clone(), 0usize)];
    let mut visited = 0usize;
    while let Some((element, depth)) = stack.pop() {
        if visited >= MAX_NODES || depth > MAX_DEPTH {
            break;
        }
        visited += 1;
        if has_class_token(&element.get_classname().unwrap_or_default(), token) {
            return Some(element);
        }
        if depth < MAX_DEPTH {
            for child in children_of(walker, &element).into_iter().rev() {
                stack.push((child, depth + 1));
            }
        }
    }
    None
}

/// 收集所有 class 含 `token` 的后代（含 `root` 自己），按文档顺序。
fn collect_by_class_token(walker: &UITreeWalker, root: &UIElement, token: &str) -> Vec<UIElement> {
    let mut found = Vec::new();
    let mut stack = vec![(root.clone(), 0usize)];
    let mut visited = 0usize;
    while let Some((element, depth)) = stack.pop() {
        if visited >= MAX_NODES || depth > MAX_DEPTH {
            break;
        }
        visited += 1;
        if has_class_token(&element.get_classname().unwrap_or_default(), token) {
            found.push(element.clone());
        }
        if depth < MAX_DEPTH {
            for child in children_of(walker, &element).into_iter().rev() {
                stack.push((child, depth + 1));
            }
        }
    }
    found
}

/// 深度优先找第一个非空的 Text 节点的名字。
fn first_non_empty_text(walker: &UITreeWalker, root: &UIElement) -> Option<String> {
    let mut stack = vec![(root.clone(), 0usize)];
    let mut visited = 0usize;
    while let Some((element, depth)) = stack.pop() {
        if visited >= MAX_NODES || depth > MAX_DEPTH {
            break;
        }
        visited += 1;
        if element.get_control_type().ok() == Some(ControlType::Text) {
            let name = element.get_name().unwrap_or_default();
            if !name.is_empty() {
                return Some(name);
            }
        }
        if depth < MAX_DEPTH {
            for child in children_of(walker, &element).into_iter().rev() {
                stack.push((child, depth + 1));
            }
        }
    }
    None
}

/// 取某个元素的所有直接子元素里，按文档顺序满足条件的元素。
fn direct_children_matching(
    walker: &UITreeWalker,
    element: &UIElement,
    predicate: impl Fn(&UIElement) -> bool,
) -> Vec<UIElement> {
    children_of(walker, element)
        .into_iter()
        .filter(|child| predicate(child))
        .collect()
}

// ---------------------------------------------------------------------------
// 会话列表 / 未读数（移植自 xAccessable.cpp 的 CollectQQChats）
// ---------------------------------------------------------------------------

/// 对应 C++ 的 `ParseUnreadDisplayValue`：取开头的十进制数字（"99+" -> 99）。
fn parse_unread_display_value(text: &str) -> Option<i32> {
    let digits: String = text
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        return None;
    }
    Some(
        digits
            .parse::<i64>()
            .map(|value| value.min(i32::MAX as i64) as i32)
            .unwrap_or(i32::MAX),
    )
}

fn chat_title(walker: &UITreeWalker, item: &UIElement) -> Option<String> {
    let info = find_first_by_class_token(walker, item, "item__info")?;
    // item__info 的第一个子元素通常是标题 Text；后面还有时间、预览、角标等。
    for child in children_of(walker, &info) {
        if child.get_control_type().ok() == Some(ControlType::Text) {
            let name = child.get_name().unwrap_or_default();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

fn unread_count(walker: &UITreeWalker, item: &UIElement) -> i32 {
    // 真正的未读数在 q-badge-num 里的 Text（例如外层 "7条未读" -> Text "7"）。
    if let Some(badge) = find_first_by_class_token(walker, item, "q-badge-num") {
        return match first_non_empty_text(walker, &badge) {
            Some(text) => parse_unread_display_value(&text).unwrap_or(-1),
            None => -1,
        };
    }
    // 免打扰会话只有一个小圆点，用 -1 表示“有未读、但不知道数量”。
    if find_first_by_class_token(walker, item, "q-badge-dot").is_some() {
        return -1;
    }
    0
}

/// 会话项里是否有“有人@我”的提示（QQ 的摘要里是一个独立的 Text 节点）。
fn has_at_me(walker: &UITreeWalker, item: &UIElement) -> bool {
    let mut stack = vec![(item.clone(), 0usize)];
    let mut visited = 0usize;
    while let Some((element, depth)) = stack.pop() {
        if visited >= MAX_NODES || depth > MAX_DEPTH {
            break;
        }
        visited += 1;
        if element.get_control_type().ok() == Some(ControlType::Text) {
            let name = element.get_name().unwrap_or_default();
            if name.contains("有人@我") || name.contains("@我") {
                return true;
            }
        }
        if depth < MAX_DEPTH {
            for child in children_of(walker, &element).into_iter().rev() {
                stack.push((child, depth + 1));
            }
        }
    }
    false
}

fn rect_parts(rect: &Rect) -> (i32, i32, i32, i32) {
    (
        rect.get_left(),
        rect.get_top(),
        rect.get_right() - rect.get_left(),
        rect.get_bottom() - rect.get_top(),
    )
}

/// 读取会话列表（含滚动区域外、已在树里实例化的会话）。
pub(crate) fn chats() -> Result<Vec<Chat>, String> {
    let tree = open(true)?;
    let list = find_first_by_class_token(&tree.walker, &tree.root, "recent-contact-list")
        .ok_or_else(|| "无障碍树里没有找到会话列表（recent-contact-list）".to_string())?;

    let items = collect_by_class_token(&tree.walker, &list, "recent-contact-item");
    let mut chats = Vec::with_capacity(items.len());
    for item in &items {
        let name = chat_title(&tree.walker, item)
            .ok_or_else(|| "会话项里没有找到标题 Text".to_string())?;
        let unread_count = unread_count(&tree.walker, item);
        let rect = item
            .get_bounding_rectangle()
            .map_err(|e| format!("读取会话项坐标失败: {e}"))?;
        let (x, y, width, height) = rect_parts(&rect);
        let offscreen = item.is_offscreen().unwrap_or(false);
        chats.push(Chat {
            name,
            x,
            y,
            width,
            height,
            offscreen,
            unread_count,
        });
    }
    Ok(chats)
}

/// 找第一条需要处理的未读会话。
///
/// `at_detect` 为真时只考虑摘要里带“有人@我”的会话；否则任意未读（数字角标或圆点）都算。
fn find_unread_item(tree: &QqTree, at_detect: bool) -> Result<Option<UIElement>, String> {
    let list = find_first_by_class_token(&tree.walker, &tree.root, "recent-contact-list")
        .ok_or_else(|| "无障碍树里没有找到会话列表（recent-contact-list）".to_string())?;
    for item in collect_by_class_token(&tree.walker, &list, "recent-contact-item") {
        if unread_count(&tree.walker, &item) == 0 {
            continue;
        }
        if at_detect && !has_at_me(&tree.walker, &item) {
            continue;
        }
        return Ok(Some(item));
    }
    Ok(None)
}

/// 找第一条有未读的会话，返回它在屏幕上的点击点（与列表可见区域相交后的中心）。
///
/// 对应无障碍模式下的“红点检测”：原实现用 `Vision.containsRedDot` 扫聊天列表的
/// 红色像素；这里直接读树上的 `q-badge-num` / `q-badge-dot`。
/// 开启 `at_detect` 时只挑摘要里带“有人@我”文本的会话。
pub(crate) fn unread_chat_point(at_detect: bool) -> Result<Option<PointI>, String> {
    let tree = open(true)?;
    let list = find_first_by_class_token(&tree.walker, &tree.root, "recent-contact-list")
        .ok_or_else(|| "无障碍树里没有找到会话列表（recent-contact-list）".to_string())?;
    let list_rect = list
        .get_bounding_rectangle()
        .map_err(|e| format!("读取会话列表坐标失败: {e}"))?;

    let Some(item) = find_unread_item(&tree, at_detect)? else {
        return Ok(None);
    };
    {
        let Ok(rect) = item.get_bounding_rectangle() else {
            return Ok(None);
        };
        // 只点击列表可见区域内的部分：部分露出的会话项也有未读时，
        // 取交集中心，避免点到窗口外面。
        let left = rect.get_left().max(list_rect.get_left());
        let top = rect.get_top().max(list_rect.get_top());
        let right = rect.get_right().min(list_rect.get_right());
        let bottom = rect.get_bottom().min(list_rect.get_bottom());
        if right <= left || bottom <= top {
            return Ok(None);
        }
        return Ok(Some(((left + right) / 2, (top + bottom) / 2)));
    }
}

fn chat_item_point(walker: &UITreeWalker, item: &UIElement) -> Option<PointI> {
    // 首选会话名称 Text 的中心。
    if let Some(info) = find_first_by_class_token(walker, item, "item__info") {
        for child in children_of(walker, &info) {
            if child.get_control_type().ok() == Some(ControlType::Text) {
                let name = child.get_name().unwrap_or_default();
                if !name.trim().is_empty()
                    && let Ok(rect) = child.get_bounding_rectangle()
                    && rect.get_right() > rect.get_left()
                    && rect.get_bottom() > rect.get_top()
                {
                    return Some((
                        (rect.get_left() + rect.get_right()) / 2,
                        (rect.get_top() + rect.get_bottom()) / 2,
                    ));
                }
            }
        }
    }
    // 没有名称 Text 时退回会话项中心。
    let rect = item.get_bounding_rectangle().ok()?;
    if rect.get_right() <= rect.get_left() || rect.get_bottom() <= rect.get_top() {
        return None;
    }
    Some((
        (rect.get_left() + rect.get_right()) / 2,
        (rect.get_top() + rect.get_bottom()) / 2,
    ))
}

fn first_chat_name_point_in(tree: &QqTree) -> Result<Option<PointI>, String> {
    let list = find_first_by_class_token(&tree.walker, &tree.root, "recent-contact-list")
        .ok_or_else(|| "无障碍树里没有找到会话列表（recent-contact-list）".to_string())?;
    let Some(item) = collect_by_class_token(&tree.walker, &list, "recent-contact-item")
        .into_iter()
        .next()
    else {
        return Ok(None);
    };
    Ok(chat_item_point(&tree.walker, &item))
}

fn find_chat_item_by_title(tree: &QqTree, list: &UIElement, title: &str) -> Option<UIElement> {
    collect_by_class_token(&tree.walker, list, "recent-contact-item")
        .into_iter()
        .find(|item| {
            chat_title(&tree.walker, item)
                .map(|name| name.trim() == title.trim())
                .unwrap_or(false)
        })
}

/// 按聊天名称在会话列表里找会话：只查找当前无障碍树里已有的会话项，
/// 找不到时返回 `Ok(false)`，不会为了查找而滚动会话列表。
pub(crate) fn open_chat_by_title(title: &str, direct_action: bool) -> Result<bool, String> {
    use uiautomation::patterns::{UIInvokePattern, UIScrollItemPattern};

    let tree = open(true)?;
    let list = find_first_by_class_token(&tree.walker, &tree.root, "recent-contact-list")
        .ok_or_else(|| "无障碍树里没有找到会话列表（recent-contact-list）".to_string())?;
    let Some(item) = find_chat_item_by_title(&tree, &list, title) else {
        return Ok(false);
    };

    if let Ok(scroll_item) = item.get_pattern::<UIScrollItemPattern>() {
        let _ = scroll_item.scroll_into_view();
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    let mut clicked = false;
    if direct_action
        && let Ok(invoke) = item.get_pattern::<UIInvokePattern>()
        && invoke.invoke().is_ok()
    {
        clicked = true;
    }
    if !clicked && let Some((x, y)) = chat_item_point(&tree.walker, &item) {
        crate::gui_operation::click_precise(x, y);
        clicked = true;
    }
    if !clicked {
        return Ok(false);
    }
    // 等会话真正切过来。
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if let Ok(Some(chat)) = current_chat()
            && chat.name.trim() == title.trim()
        {
            break;
        }
    }
    Ok(true)
}

/// 发送当前已打开聊天的输入框内容：优先点击/Invoke `.send-msg` 发送按钮，
/// 按钮不可用或不存在时返回 `Ok(false)`，由调用方退回 Ctrl+Enter。
pub(crate) fn trigger_send_button(direct_action: bool) -> Result<bool, String> {
    use uiautomation::patterns::UIInvokePattern;

    let tree = open(true)?;
    let Some(button) = find_first_by_class_token(&tree.walker, &tree.root, "send-msg") else {
        return Ok(false);
    };
    if !button.is_enabled().unwrap_or(false) {
        return Ok(false);
    }
    if direct_action && let Ok(invoke) = button.get_pattern::<UIInvokePattern>() {
        invoke
            .invoke()
            .map_err(|e| format!("Invoke 发送按钮失败: {e}"))?;
        return Ok(true);
    }
    let rect = button
        .get_bounding_rectangle()
        .map_err(|e| format!("读取发送按钮坐标失败: {e}"))?;
    if rect.get_right() <= rect.get_left() || rect.get_bottom() <= rect.get_top() {
        return Ok(false);
    }
    crate::gui_operation::click_precise(
        (rect.get_left() + rect.get_right()) / 2,
        (rect.get_top() + rect.get_bottom()) / 2,
    );
    Ok(true)
}

/// 在聊天输入区附近查找 class 含 `icon-item` 的同名按钮（图片 / 文件 / 语音消息等）。
fn find_icon_button_in(tree: &QqTree, name: &str) -> Option<UIElement> {
    collect_by_class_token(&tree.walker, &tree.root, "icon-item")
        .into_iter()
        .find(|button| {
            button.get_control_type().ok() == Some(ControlType::Button)
                && button.is_enabled().unwrap_or(false)
                && !button.is_offscreen().unwrap_or(false)
                && button
                    .get_name()
                    .map(|button_name| button_name.trim() == name)
                    .unwrap_or(false)
        })
}

/// 触发输入区工具栏的图标按钮（如 `图片`、`文件`、`语音消息`）。
///
/// 开启“直接触发元素”且按钮支持 `InvokePattern` 时直接 invoke；否则点击按钮中心。
/// 返回 `Ok(false)` 表示当前树里没有找到可用的同名按钮，调用方可以回退到视觉点击。
pub(crate) fn trigger_icon_button(name: &str, direct_action: bool) -> Result<bool, String> {
    use uiautomation::patterns::UIInvokePattern;

    let tree = open(true)?;
    let Some(button) = find_icon_button_in(&tree, name) else {
        return Ok(false);
    };
    if direct_action && let Ok(invoke) = button.get_pattern::<UIInvokePattern>() {
        invoke
            .invoke()
            .map_err(|e| format!("Invoke {name} 按钮失败: {e}"))?;
        return Ok(true);
    }
    let rect = button
        .get_bounding_rectangle()
        .map_err(|e| format!("读取 {name} 按钮坐标失败: {e}"))?;
    if rect.get_right() <= rect.get_left() || rect.get_bottom() <= rect.get_top() {
        return Ok(false);
    }
    crate::gui_operation::click_precise(
        (rect.get_left() + rect.get_right()) / 2,
        (rect.get_top() + rect.get_bottom()) / 2,
    );
    Ok(true)
}

/// 退出会话时要点击的位置：会话列表里第一个会话的聊天名称中心。
pub(crate) fn first_chat_name_point() -> Result<Option<PointI>, String> {
    let tree = open(true)?;
    first_chat_name_point_in(&tree)
}

fn in_conversation_in(tree: &QqTree) -> bool {
    find_first_by_class_token(&tree.walker, &tree.root, "chat-input-area").is_some()
}

/// 当前是否仍有会话打开（无障碍树里存在聊天输入区）。
pub(crate) fn in_conversation() -> Result<bool, String> {
    let tree = open(true)?;
    Ok(in_conversation_in(&tree))
}

/// 纯 UIA 触发：找到第一条需要处理的未读会话，用 `ScrollItemPattern` 滚入视野，
/// 再用 `InvokePattern` 直接打开（不移动鼠标）。
///
/// 返回 `Ok(false)` 表示当前没有符合条件的未读会话；调用方可在 `Err` 或平台不支持时
/// 回退到鼠标点击。
pub(crate) fn invoke_unread_chat(at_detect: bool) -> Result<bool, String> {
    use uiautomation::patterns::{UIInvokePattern, UIScrollItemPattern};

    let tree = open(true)?;
    let Some(item) = find_unread_item(&tree, at_detect)? else {
        return Ok(false);
    };

    // 虚拟化列表里的会话可能还没滚到可见位置：先 ScrollIntoView。
    if let Ok(scroll_item) = item.get_pattern::<UIScrollItemPattern>() {
        let _ = scroll_item.scroll_into_view();
        std::thread::sleep(std::time::Duration::from_millis(150));
    }

    let invoke = item
        .get_pattern::<UIInvokePattern>()
        .map_err(|e| format!("会话项不支持 InvokePattern: {e}"))?;
    invoke
        .invoke()
        .map_err(|e| format!("Invoke 会话项失败: {e}"))?;
    Ok(true)
}

// ---------------------------------------------------------------------------
// 当前登录用户 / 当前聊天 / 群成员 / 复制按钮
// ---------------------------------------------------------------------------

/// 读取顶部资料卡上的当前登录用户昵称（替代 config.ini 的 name 字段）。
pub(crate) fn self_name() -> Result<String, String> {
    let tree = open(true)?;
    let card = find_first_by_class_token(&tree.walker, &tree.root, "topbar-profile");
    // 找不到 topbar-profile 时退回到整个窗口里找昵称容器（外层卡片改版时的兜底）。
    let container = match card {
        Some(card) => find_first_by_class_token(&tree.walker, &card, "profile-nickname__text")
            .or_else(|| {
                find_first_by_class_token(&tree.walker, &tree.root, "profile-nickname__text")
            }),
        None => find_first_by_class_token(&tree.walker, &tree.root, "profile-nickname__text"),
    }
    .ok_or_else(|| "无障碍树里没有找到昵称节点（profile-nickname__text）".to_string())?;

    first_non_empty_text(&tree.walker, &container)
        .ok_or_else(|| "昵称节点里没有非空文本".to_string())
}

/// 解析标题旁的群人数，例如 `(91)`。
fn parse_member_count(text: &str) -> Option<usize> {
    let inner = text.trim().strip_prefix('(')?.strip_suffix(')')?;
    inner.trim().parse::<usize>().ok()
}

/// 读取当前打开的聊天标题（以及群聊人数）。
///
/// 没有任何会话打开时返回 `Ok(None)`（此时右栏是“empty-panel”，标题节点不存在）。
pub(crate) fn current_chat() -> Result<Option<CurrentChat>, String> {
    let tree = open(true)?;
    let Some(title) = find_first_by_class_token(&tree.walker, &tree.root, "panel-header__title")
    else {
        return Ok(None);
    };
    let Some(name_element) =
        find_first_by_class_token(&tree.walker, &title, "chat-header__contact-name")
    else {
        return Ok(None);
    };

    let name = {
        let value = name_element.get_name().unwrap_or_default();
        if value.trim().is_empty() {
            first_non_empty_text(&tree.walker, &name_element).unwrap_or_default()
        } else {
            value
        }
    };
    if name.trim().is_empty() {
        return Ok(None);
    }

    // 群聊标题旁的人数在同一个按钮里是一个独立的 Text，例如 "(91)"。
    let member_count = direct_children_matching(&tree.walker, &name_element, |child| {
        child.get_control_type().ok() == Some(ControlType::Text)
    })
    .iter()
    .filter_map(|child| {
        child
            .get_name()
            .ok()
            .and_then(|text| parse_member_count(&text))
    })
    .next();

    Ok(Some(CurrentChat { name, member_count }))
}

/// 从“群聊成员 N”这类标签里取人数。
fn parse_group_member_total(text: &str) -> Option<usize> {
    let rest = text.split("成员").nth(1)?;
    rest.trim().parse::<usize>().ok()
}

/// 在 group-box 子树里找“群聊成员 N”那个 Text，解析总人数。
fn group_member_total(walker: &UITreeWalker, root: &UIElement) -> Option<usize> {
    let mut stack = vec![(root.clone(), 0usize)];
    let mut visited = 0usize;
    while let Some((element, depth)) = stack.pop() {
        if visited >= MAX_NODES || depth > MAX_DEPTH {
            break;
        }
        visited += 1;
        if let Some(total) = element
            .get_name()
            .ok()
            .and_then(|text| parse_group_member_total(&text))
        {
            return Some(total);
        }
        if depth < MAX_DEPTH {
            for child in children_of(walker, &element).into_iter().rev() {
                stack.push((child, depth + 1));
            }
        }
    }
    None
}

fn member_role(walker: &UITreeWalker, member: &UIElement) -> Option<String> {
    let label = find_first_by_class_token(walker, member, "group-member-label")?;
    first_non_empty_text(walker, &label)
}

fn member_name(walker: &UITreeWalker, member: &UIElement) -> Option<String> {
    // group-user 的第一个 Text 是昵称；后面的 qzone-feed 里还有“更新说说”等文本。
    for child in children_of(walker, member) {
        if child.get_control_type().ok() == Some(ControlType::Text) {
            let name = child.get_name().unwrap_or_default();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    // 个别版本会把昵称包一层，退回到深度优先查找。
    first_non_empty_text(walker, member)
}

fn visible_members(walker: &UITreeWalker, pane: &UIElement) -> Vec<GroupMember> {
    collect_by_class_token(walker, pane, "group-user")
        .iter()
        .filter_map(|member| {
            let name = member_name(walker, member)?;
            Some(GroupMember {
                name,
                role: member_role(walker, member),
            })
        })
        .collect()
}

fn push_unique_members(
    target: &mut Vec<GroupMember>,
    seen: &mut Vec<(String, Option<String>)>,
    batch: Vec<GroupMember>,
) {
    for member in batch {
        let key = (member.name.clone(), member.role.clone());
        if !seen.contains(&key) {
            seen.push(key);
            target.push(member);
        }
    }
}

/// 读取当前群聊的群成员列表。
///
/// 不是群聊、或右侧群成员面板没有打开时返回 `Ok(None)`。
/// 成员列表是虚拟化列表（只实例化可见行），这里用 `UIScrollPattern` 逐页滚动、
/// 累积去重后返回完整列表；若滚动不可用，则只返回当前可见行。
/// 结束时会把列表滚回顶部，避免影响界面状态。
pub(crate) fn group_members() -> Result<Option<GroupMemberList>, String> {
    let tree = open(true)?;
    let Some(pane) = find_first_by_class_token(&tree.walker, &tree.root, "group-member-list")
    else {
        return Ok(None);
    };

    let total = find_first_by_class_token(&tree.walker, &tree.root, "group-box")
        .and_then(|group_box| group_member_total(&tree.walker, &group_box));

    let mut members = Vec::new();
    let mut seen = Vec::new();
    push_unique_members(
        &mut members,
        &mut seen,
        visible_members(&tree.walker, &pane),
    );

    // 成员数超过一屏时，往下的行在虚拟化列表里还没有实例化，需要滚动收集。
    // 注意 uiautomation 0.26 的 is_vertically_scrollable() 会把 S_OK 误当错误，
    // 所以这里不查询该属性，直接尝试滚动；滚不动时下面的稳定计数会结束循环。
    if let Ok(scroll) = pane.get_pattern::<uiautomation::patterns::UIScrollPattern>() {
        // 先回到顶部，保证从头开始收集。
        let _ = scroll.set_scroll_percent(-1.0, 0.0);
        let mut stable_rounds = 0;
        for _ in 0..200 {
            let before = members.len();
            if scroll
                .scroll(ScrollAmount::NoAmount, ScrollAmount::SmallIncrement)
                .is_err()
            {
                break;
            }
            // 让列表的异步渲染/虚拟化更新落稳后再读，避免读到滚动前的旧行。
            std::thread::sleep(std::time::Duration::from_millis(40));
            let batch = visible_members(&tree.walker, &pane);
            push_unique_members(&mut members, &mut seen, batch);
            if let Some(total) = total
                && members.len() >= total
            {
                break;
            }
            if members.len() == before {
                stable_rounds += 1;
                if stable_rounds >= 3 {
                    break;
                }
            } else {
                stable_rounds = 0;
            }
        }
        // 恢复到顶部，调用方看到的是原来的界面。
        let _ = scroll.set_scroll_percent(-1.0, 0.0);
    }

    Ok(Some(GroupMemberList { members, total }))
}

/// 在消息选中操作栏里找“复制”那一项（ListItem，名称为“复制”或“Copy”）。
fn find_copy_item(walker: &UITreeWalker, ops: &UIElement) -> Option<UIElement> {
    let is_copy_item = |element: &UIElement| {
        let name = element.get_name().unwrap_or_default();
        (name == "复制" || name.eq_ignore_ascii_case("Copy"))
            && element.get_control_type().ok() == Some(ControlType::ListItem)
    };
    let mut stack = vec![ops.clone()];
    let mut visited = 0usize;
    while let Some(element) = stack.pop() {
        if visited >= MAX_NODES {
            break;
        }
        visited += 1;
        if is_copy_item(&element) {
            return Some(element);
        }
        let mut children = children_of(walker, &element);
        children.reverse();
        stack.extend(children);
    }
    None
}

/// 找到消息选中后出现的“复制”按钮，返回它的屏幕矩形 `(left, top, right, bottom)`。
///
/// 该按钮是拖拽选中聊天消息后弹出的操作栏（`forward-ops` 列表）里的一项，
/// 列表项名称为“复制”（英文界面为“Copy”）。没有选中消息时返回 `Ok(None)`。
pub(crate) fn copy_button_rect() -> Result<Option<RectI>, String> {
    let tree = open(true)?;
    let Some(ops) = find_first_by_class_token(&tree.walker, &tree.root, "forward-ops") else {
        return Ok(None);
    };
    let Some(item) = find_copy_item(&tree.walker, &ops) else {
        return Ok(None);
    };
    if item.is_offscreen().unwrap_or(false) {
        return Ok(None);
    }
    let rect = item
        .get_bounding_rectangle()
        .map_err(|e| format!("读取复制按钮坐标失败: {e}"))?;
    if rect.get_right() <= rect.get_left() || rect.get_bottom() <= rect.get_top() {
        return Ok(None);
    }
    Ok(Some((
        rect.get_left(),
        rect.get_top(),
        rect.get_right(),
        rect.get_bottom(),
    )))
}

/// 纯 UIA 触发：“复制” ListItem 本身没有 InvokePattern，但它内部的图标
/// 按钮（class 含 `q-button` 的 Button）支持 `InvokePattern`，直接 invoke 即可，
/// 不移动鼠标、也不依赖屏幕坐标。没有操作栏或按钮时返回 `Ok(false)`。
pub(crate) fn invoke_copy_button() -> Result<bool, String> {
    use uiautomation::patterns::UIInvokePattern;

    let tree = open(true)?;
    let Some(ops) = find_first_by_class_token(&tree.walker, &tree.root, "forward-ops") else {
        return Ok(false);
    };
    let Some(item) = find_copy_item(&tree.walker, &ops) else {
        return Ok(false);
    };
    let Some(button) = children_of(&tree.walker, &item)
        .into_iter()
        .find(|child| child.get_control_type().ok() == Some(ControlType::Button))
    else {
        return Ok(false);
    };
    let Ok(invoke) = button.get_pattern::<UIInvokePattern>() else {
        return Ok(false);
    };
    invoke
        .invoke()
        .map_err(|e| format!("Invoke 复制按钮失败: {e}"))?;
    Ok(true)
}

// ---------------------------------------------------------------------------
// 聊天消息（快速模式）与“尽力提供用户名”对应表
// ---------------------------------------------------------------------------

fn message_sender(walker: &UITreeWalker, container: &UIElement) -> String {
    if let Some(avatar) = find_first_by_class_token(walker, container, "avatar-span") {
        let name = avatar.get_name().unwrap_or_default();
        if !name.trim().is_empty() {
            return name;
        }
    }
    // 备用：user-name 的直接 Text 子节点是昵称；group-member-label 里的
    // “LV”“群主”等是标签，不能当昵称。
    if let Some(name_box) = find_first_by_class_token(walker, container, "user-name") {
        for child in children_of(walker, &name_box) {
            if child.get_control_type().ok() == Some(ControlType::Text) {
                let name = child.get_name().unwrap_or_default();
                if !name.trim().is_empty() {
                    return name;
                }
            }
        }
    }
    String::new()
}

/// 取 `message-content` 子树里所有 Text 的文本（按文档顺序拼起来）。
/// 图片、语音等没有文本的消息在这里得到空串，调用方会跳过它们。
fn message_text(walker: &UITreeWalker, container: &UIElement) -> String {
    let Some(content) = find_first_by_class_token(walker, container, "message-content") else {
        return String::new();
    };
    let mut parts = Vec::new();
    let mut stack = vec![(content, 0usize)];
    let mut visited = 0usize;
    while let Some((element, depth)) = stack.pop() {
        if visited >= MAX_NODES || depth > MAX_DEPTH {
            break;
        }
        visited += 1;
        if element.get_control_type().ok() == Some(ControlType::Text) {
            let name = element.get_name().unwrap_or_default();
            if !name.is_empty() {
                parts.push(name);
            }
            continue;
        }
        if depth < MAX_DEPTH {
            for child in children_of(walker, &element).into_iter().rev() {
                stack.push((child, depth + 1));
            }
        }
    }
    parts.join("")
}

/// 读取当前聊天窗口消息列表（`ml-list` 下的 `ml-item`）里已实例化的消息。
///
/// 返回的是视口内外的全部已实例化消息，调用方可用 `offscreen` 过滤；
/// 只包含有文本内容的消息，图片/语音等返回空文本的消息会被跳过。
pub(crate) fn chat_messages() -> Result<Vec<TreeMessage>, String> {
    let tree = open(true)?;
    let Some(list) = find_first_by_class_token(&tree.walker, &tree.root, "ml-list") else {
        return Ok(Vec::new());
    };
    let items = collect_by_class_token(&tree.walker, &list, "ml-item");
    let mut messages = Vec::with_capacity(items.len());
    let mut last_time = String::new();
    for item in &items {
        let mut time = find_first_by_class_token(&tree.walker, item, "message__timestamp")
            .and_then(|timestamp| first_non_empty_text(&tree.walker, &timestamp))
            .unwrap_or_default();
        // QQ 只在部分消息上显示时间：没有时间的消息沿用上一条消息的时间，
        // 比留空后由 ChatContent 填上“当前时间”更接近真实情况。
        if time.is_empty() {
            time = last_time.clone();
        } else {
            last_time = time.clone();
        }
        let Some(container) = find_first_by_class_token(&tree.walker, item, "message-container")
        else {
            continue;
        };
        let class_name = container.get_classname().unwrap_or_default();
        let own_by_myself = has_class_token(&class_name, "message-container--self");
        let text = message_text(&tree.walker, &container);
        if text.is_empty() {
            continue;
        }
        let sender = message_sender(&tree.walker, &container);
        messages.push(TreeMessage {
            id: item.get_automation_id().unwrap_or_default(),
            sender,
            text,
            time,
            own_by_myself,
            offscreen: item.is_offscreen().unwrap_or(false),
        });
    }
    Ok(messages)
}

/// 消息文字 -> 用户名（`None` 表示同名文字出现了不同发送者，不可靠）。
fn username_table() -> &'static Mutex<FIFOMap<String, Option<String>>> {
    static TABLE: OnceLock<Mutex<FIFOMap<String, Option<String>>>> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(FIFOMap::new(3000)))
}

/// 用一次框选复制得到的真实用户名，按“消息文字相等”更新对应表。
///
/// `before` / `after` 分别是框选前、框选后从无障碍树读到的消息列表；只有
/// 文字能在这两次快照里找到、且复制文本里也有的消息才会被记录。
/// 同一段文字出现不同用户名时标记为歧义，之后查表不返回用户名。
/// 返回与无障碍树快照匹配上的复制消息条数（用于日志）。
pub(crate) fn learn_usernames_from_copy(
    parsed: &[crate::chat_content::ChatContent],
    before: &[TreeMessage],
    after: &[TreeMessage],
) -> usize {
    let mut snapshot_texts = HashSet::new();
    for message in before
        .iter()
        .chain(after.iter())
        .filter(|message| !message.offscreen)
    {
        let text = message.text.trim();
        if !text.is_empty() {
            snapshot_texts.insert(text.to_string());
        }
    }

    let mut table = username_table()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut matched = 0;
    for message in parsed {
        let text = message.text.trim();
        let username = message.username.trim();
        if text.is_empty() || username.is_empty() || !snapshot_texts.contains(text) {
            continue;
        }
        matched += 1;
        match table.get(text) {
            Some(Some(existing)) if existing == username => {}
            Some(None) => {}
            Some(Some(_)) => {
                // 两个成员发过同一段文字：不确定，删掉对应关系。
                table.insert(text.to_string(), None);
            }
            None => {
                table.insert(text.to_string(), Some(username.to_string()));
            }
        }
    }
    matched
}

/// 查“文字 -> 用户名”对应表；只有唯一确定的用户名才会返回。
pub(crate) fn lookup_username(text: &str) -> Option<String> {
    username_table()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(text.trim())
        .and_then(|name| name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_token_matches_whole_tokens_only() {
        assert!(has_class_token("group-user", "group-user"));
        assert!(has_class_token(
            "recent-contact-item recent-contact-item--top",
            "recent-contact-item"
        ));
        assert!(!has_class_token("group-user-list", "group-user"));
        assert!(!has_class_token("not-group-user", "group-user"));
        assert!(!has_class_token("", "group-user"));
    }

    #[test]
    fn fifo_map_evicts_oldest_and_keeps_order_on_update() {
        let mut map = FIFOMap::new(2);
        assert_eq!(map.insert("a".to_string(), 1), None);
        assert_eq!(map.insert("b".to_string(), 2), None);
        // 更新已有的键不应把它移到队尾。
        assert_eq!(map.insert("a".to_string(), 10), None);
        assert_eq!(map.insert("c".to_string(), 3), Some(("a".to_string(), 10)));
        assert_eq!(map.get("a"), None);
        assert_eq!(map.get("b"), Some(&2));
        assert_eq!(map.get("c"), Some(&3));
        assert_eq!(map.len(), 2);

        map.clear();
        assert_eq!(map.len(), 0);
        assert_eq!(map.get("b"), None);
    }

    #[test]
    fn fifo_map_with_zero_capacity_stores_nothing() {
        let mut map: FIFOMap<String, i32> = FIFOMap::new(0);
        assert_eq!(map.insert("a".to_string(), 1), Some(("a".to_string(), 1)));
        assert_eq!(map.len(), 0);
        assert_eq!(map.get("a"), None);
    }

    #[test]
    fn unread_text_parses_leading_digits() {
        assert_eq!(parse_unread_display_value("7"), Some(7));
        assert_eq!(parse_unread_display_value("99+"), Some(99));
        assert_eq!(parse_unread_display_value(" 12条未读"), Some(12));
        assert_eq!(parse_unread_display_value("有人@我"), None);
        assert_eq!(parse_unread_display_value(""), None);
    }

    #[test]
    fn member_count_parses_parentheses() {
        assert_eq!(parse_member_count("(91)"), Some(91));
        assert_eq!(parse_member_count("（3）"), None);
        assert_eq!(parse_member_count("91"), None);
        assert_eq!(parse_group_member_total("群聊成员 91"), Some(91));
        assert_eq!(parse_group_member_total("群公告"), None);
    }

    fn tree_message(text: &str) -> TreeMessage {
        TreeMessage {
            id: String::new(),
            sender: String::new(),
            text: text.to_string(),
            time: String::new(),
            own_by_myself: false,
            offscreen: false,
        }
    }

    #[test]
    fn username_table_learns_from_copy_and_marks_ambiguity() {
        use crate::chat_content::ChatContent;

        username_table()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        let before = vec![tree_message("hello"), tree_message("same")];
        let after: Vec<TreeMessage> = Vec::new();
        let parsed = vec![
            ChatContent::new("Alice", Vec::new(), "hello", "", false),
            ChatContent::new("Bob", Vec::new(), "same", "", false),
            ChatContent::new("Eve", Vec::new(), "not in tree", "", false),
        ];

        assert_eq!(learn_usernames_from_copy(&parsed, &before, &after), 2);
        assert_eq!(lookup_username("hello"), Some("Alice".to_string()));
        assert_eq!(lookup_username("same"), Some("Bob".to_string()));

        // 同样一段文字又由另一个人发出：标记为歧义，查表不再返回用户名。
        let parsed = vec![ChatContent::new("Carol", Vec::new(), "same", "", false)];
        assert_eq!(learn_usernames_from_copy(&parsed, &before, &after), 1);
        assert_eq!(lookup_username("same"), None);
        assert_eq!(lookup_username("hello"), Some("Alice".to_string()));
        assert_eq!(lookup_username("not in tree"), None);

        username_table()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }

    /// 实时探测：需要 QQ 已打开并处于可读状态。
    /// 运行：cargo test accessibility::tests::live_dump -- --ignored --nocapture
    #[test]
    #[ignore = "需要真实运行的 QQ"]
    fn live_dump() {
        println!("chats: {:#?}", chats());
        println!("self_name: {:?}", self_name());
        println!("unread_chat_point: {:?}", unread_chat_point(false));
        println!("current_chat: {:#?}", current_chat());
        println!("copy_button: {:#?}", copy_button_rect());
        println!(
            "group_members: {:#?}",
            group_members().map(|list| list.map(|l| (
                l.total,
                l.members.len(),
                l.members.into_iter().take(5).collect::<Vec<_>>()
            )))
        );
    }

    #[test]
    #[ignore = "需要真实运行的 QQ"]
    fn live_group_members() {
        match group_members() {
            Ok(Some(list)) => {
                println!("total={:?} collected={}", list.total, list.members.len());
                for member in &list.members {
                    println!("member {:?} role={:?}", member.name, member.role);
                }
            }
            other => println!("group_members: {other:?}"),
        }
    }

    #[test]
    #[ignore = "需要真实运行的 QQ"]
    fn live_click_targets() {
        println!("unread_chat_point(false): {:?}", unread_chat_point(false));
        println!("unread_chat_point(true): {:?}", unread_chat_point(true));
        println!("copy_button_rect: {:?}", copy_button_rect());
    }

    #[test]
    #[ignore = "需要真实运行的 QQ"]
    fn live_invoke_copy() {
        println!("invoke_copy_button: {:?}", invoke_copy_button());
    }

    #[test]
    #[ignore = "需要真实运行的 QQ"]
    fn live_chat_messages() {
        match chat_messages() {
            Ok(messages) => {
                println!("total text messages: {}", messages.len());
                for message in &messages {
                    println!(
                        "offscreen={} own={} id={} time={:?} sender={:?} text={:?}",
                        message.offscreen,
                        message.own_by_myself,
                        message.id,
                        message.time,
                        message.sender,
                        message.text
                    );
                }
            }
            Err(error) => println!("chat_messages error: {error}"),
        }
    }

    #[test]
    #[ignore = "需要真实运行的 QQ"]
    fn live_probe_input_editor() {
        use uiautomation::patterns::*;

        let tree = open(false).expect("open QQ tree");
        let editor = find_first_by_class_token(&tree.walker, &tree.root, "ExEditor-qq-msg-editor")
            .expect("input editor");
        println!(
            "editor: type={:?} name={:?} class={:?} focus={:?}",
            editor.get_control_type(),
            editor.get_name(),
            editor.get_classname(),
            editor.has_keyboard_focus()
        );
        match editor.get_pattern::<UIValuePattern>() {
            Ok(pattern) => println!(
                "ValuePattern: ok, readonly={:?}, value={:?}",
                pattern.is_readonly(),
                pattern.get_value()
            ),
            Err(error) => println!("ValuePattern: err {error:?}"),
        }
        match editor.get_pattern::<UILegacyIAccessiblePattern>() {
            Ok(pattern) => println!(
                "LegacyIAccessible: ok, value={:?}, default_action={:?}",
                pattern.get_value(),
                pattern.get_default_action()
            ),
            Err(error) => println!("LegacyIAccessible: err {error:?}"),
        }
        println!(
            "TextPattern: {}",
            editor.get_pattern::<UITextPattern>().is_ok()
        );
        println!(
            "InvokePattern: {}",
            editor.get_pattern::<UIInvokePattern>().is_ok()
        );
        println!(
            "ScrollItemPattern: {}",
            editor.get_pattern::<UIScrollItemPattern>().is_ok()
        );
    }

    #[test]
    #[ignore = "需要真实运行的 QQ"]
    fn live_set_input_editor_text() {
        use uiautomation::patterns::UILegacyIAccessiblePattern;

        fn dump_editor(walker: &UITreeWalker, root: &UIElement) {
            let Some(editor) = find_first_by_class_token(walker, root, "ExEditor-qq-msg-editor")
            else {
                println!("  editor not found");
                return;
            };
            println!(
                "  class={:?} name={:?}",
                editor.get_classname(),
                editor.get_name()
            );
            let mut parts = Vec::new();
            let mut stack = vec![editor];
            while let Some(element) = stack.pop() {
                if element.get_control_type().ok() == Some(ControlType::Text) {
                    let name = element.get_name().unwrap_or_default();
                    if !name.is_empty() {
                        parts.push(name);
                    }
                    continue;
                }
                let mut children = children_of(walker, &element);
                children.reverse();
                stack.extend(children);
            }
            println!("  text={:?}", parts.join("|"));
        }

        let tree = open(false).expect("open QQ tree");
        let editor = find_first_by_class_token(&tree.walker, &tree.root, "ExEditor-qq-msg-editor")
            .expect("input editor");
        let legacy = editor
            .get_pattern::<UILegacyIAccessiblePattern>()
            .expect("legacy pattern");
        println!("before: value={:?}", legacy.get_value());
        dump_editor(&tree.walker, &tree.root);

        let test_text = "qqpilot-uia-input-test";
        println!("set_value(test): {:?}", legacy.set_value(test_text));
        std::thread::sleep(std::time::Duration::from_millis(400));
        println!("after set: value={:?}", legacy.get_value());
        if let Ok(tree) = open(false) {
            dump_editor(&tree.walker, &tree.root);
        }

        println!("clear via set_value(\"\"): {:?}", legacy.set_value(""));
        std::thread::sleep(std::time::Duration::from_millis(400));
        println!("after clear: value={:?}", legacy.get_value());
        if let Ok(tree) = open(false) {
            dump_editor(&tree.walker, &tree.root);
        }
    }

    #[test]
    #[ignore = "需要真实运行的 QQ"]
    fn live_first_chat_and_conversation_state() {
        let tree = open(false).expect("open QQ tree");
        println!(
            "first_chat_name_point: {:?}",
            first_chat_name_point_in(&tree)
        );
        println!("in_conversation: {}", in_conversation_in(&tree));
    }

    #[test]
    #[ignore = "需要真实运行的 QQ"]
    fn live_icon_buttons() {
        use uiautomation::patterns::UIInvokePattern;

        let tree = open(false).expect("open QQ tree");
        for name in ["图片", "文件", "语音消息"] {
            match find_icon_button_in(&tree, name) {
                Some(button) => println!(
                    "{name}: type={:?} class={:?} rect={:?} enabled={:?} offscreen={:?} invoke={}",
                    button.get_control_type(),
                    button.get_classname(),
                    button.get_bounding_rectangle(),
                    button.is_enabled(),
                    button.is_offscreen(),
                    button.get_pattern::<UIInvokePattern>().is_ok()
                ),
                None => println!("{name}: not found"),
            }
        }
        for button in collect_by_class_token(&tree.walker, &tree.root, "icon-item") {
            println!(
                "icon-item: type={:?} name={:?} class={:?}",
                button.get_control_type(),
                button.get_name(),
                button.get_classname()
            );
        }
    }
}
