mod config;
mod connect_test;
mod localization;

use std::process::Command;

use native_windows_derive::NwgUi;
use native_windows_gui as nwg;
use nwg::NativeUi;
use winapi::shared::windef::{HWND, RECT};
use winapi::um::winuser::{
    CB_GETITEMHEIGHT, CB_SETITEMHEIGHT, EnableWindow, GetClientRect, GetWindowRect, IDOK,
    MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_OKCANCEL, MessageBoxW, SendMessageW,
    SetWindowTextW,
};

use config::{NULLSTR, Settings};
use connect_test::{Failure, Outcome, Probe};

const CLIENT_WIDTH: u32 = 1080;
const CLIENT_HEIGHT: u32 = 850;

const MARGIN_RIGHT: i32 = 20;
const MARGIN_BOTTOM: i32 = 50;

/// 两列的左边界与宽度（逻辑像素）。
/// 左列放"基本 / 模型与接口 / 图片与消息 / 节奏与输出"，右列放"提示文本 / 运行计划 / 自动化 / 状态"。
const COL1_X: i32 = 14;
const COL1_W: i32 = 500;
const COL2_X: i32 = 534;
const COL2_W: i32 = 532;

/// 「框选消息时长」的上下限，对应 `Scroll_ValueChanged`。
const SCROLL_MIN: i32 = 1;
const SCROLL_MAX: i32 = 200;
/// 「解析图片数」的上下限，对应 `MaxImageCount_ValueChanged`。
const MAX_IMAGE_MIN: i32 = 0;
const MAX_IMAGE_MAX: i32 = 4;
/// 对应 Designer 里 `winWidth.Minimum` / `winHeight.Maximum` / `RemoteServerTimeout.Minimum`。
const WINDOW_WIDTH_MIN: i32 = 1280;
const WINDOW_HEIGHT_MAX: i32 = 720;
const TIMEOUT_MIN: i32 = 60;

const MAX_OUTPUT_MAX: u16 = 500;

/// 随机偏移幅度（像素）的上下限：0 表示不偏移，255 是 qqpilot5 那边按 u8 处理的上限。
const OFFSET_MIN: i32 = 0;
const OFFSET_MAX: i32 = 255;

/// 弹一个消息框；返回值与 Win32 一致（`IDOK` / `IDCANCEL` / …）。
///
/// `owner` 是属主窗口的句柄数值，`0` 表示没有属主。用 `isize` 而不是 `HWND`，
/// 是因为连通性测试要把它丢给后台线程：裸指针不是 `Send`，句柄数值是。
///
/// 文本必须自己补 `\0`
fn message_box(owner: isize, content: &str, title: &str, u_type: u32) -> i32 {
    let content = wide(content);
    let title = wide(title);
    // SAFETY: 两个缓冲区都以 0 结尾；owner 是本进程窗口的句柄数值或空。
    unsafe { MessageBoxW(owner as HWND, content.as_ptr(), title.as_ptr(), u_type) }
}

/// 转成 Win32 要的以 0 结尾的 UTF-16。
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 取控件的裸句柄数值，拿不到就是 0（消息框会退化成没有属主）。
fn handle_of(handle: &nwg::ControlHandle) -> isize {
    handle.hwnd().map(|hwnd| hwnd as isize).unwrap_or(0)
}

#[derive(Default, NwgUi)]
pub struct SettingsApp {
    #[nwg_control(size: (CLIENT_WIDTH as i32, CLIENT_HEIGHT as i32), position: (0, 0),
                  title: localization::text("option.title"), flags: "WINDOW|VISIBLE", icon: Some(&data.icon))]
    #[nwg_events(OnInit: [SettingsApp::on_init], OnWindowClose: [SettingsApp::on_close])]
    window: nwg::Window,

    #[nwg_resource(source_bin: Some(include_bytes!("../option.ico")))]
    icon: nwg::Icon,

    #[nwg_resource(family: "Microsoft YaHei UI", size: 18, weight: 700)]
    font_heading: nwg::Font,

    #[nwg_resource(family: "Microsoft YaHei UI", size: 12)]
    font_hint: nwg::Font,

    // ================= 顶栏：版本 + 保存 =================
    #[nwg_control(text: localization::text("option.version"), size: (44, 22), position: (14, 10))]
    label_version: nwg::Label,

    #[nwg_control(text: "", size: (220, 22), position: (60, 10))]
    vname: nwg::Label,

    #[nwg_control(text: localization::text("option.save"), size: (145, 30), position: (921, 8))]
    #[nwg_events(OnButtonClick: [SettingsApp::save_config])]
    button_save: nwg::Button,

    #[nwg_control(text: "", size: (1052, 1), position: (14, 42), background_color: Some([214, 219, 226]))]
    line_top: nwg::Label,

    // ================= 左列 · 基本 =================
    #[nwg_control(text: localization::text("option.group.basic"), size: (COL1_W, 20), position: (COL1_X, 50), font: Some(&data.font_heading))]
    heading_basic: nwg::Label,

    #[nwg_control(text: "", size: (COL1_W, 1), position: (COL1_X, 72), background_color: Some([214, 219, 226]))]
    line_basic: nwg::Label,

    #[nwg_control(text: localization::text("option.user.name"), size: (90, 22), position: (14, 80))]
    label_user_name: nwg::Label,

    #[nwg_control(size: (240, 26), position: (110, 78))]
    #[nwg_events(OnTextInput: [SettingsApp::guard_empty_text])]
    user_name: nwg::TextInput,

    #[nwg_control(text: localization::text("option.user.name.hint"), size: (390, 16), position: (110, 106), font: Some(&data.font_hint))]
    label_user_name_hint: nwg::Label,

    #[nwg_control(text: localization::text("option.window.width"), size: (80, 22), position: (14, 126))]
    label_window_width: nwg::Label,

    #[nwg_control(size: (80, 26), position: (110, 124), flags: "VISIBLE|TAB_STOP|NUMBER")]
    win_width: nwg::TextInput,

    #[nwg_control(text: localization::text("option.window.height"), size: (80, 22), position: (200, 126))]
    label_window_height: nwg::Label,

    #[nwg_control(size: (90, 26), position: (286, 124), flags: "VISIBLE|TAB_STOP|NUMBER")]
    win_height: nwg::TextInput,

    #[nwg_control(text: localization::text("option.hint.window.size"), size: (COL1_W, 16), position: (14, 152), font: Some(&data.font_hint))]
    hint_window_size: nwg::Label,

    // ================= 左列 · 模型与接口 =================
    #[nwg_control(text: localization::text("option.group.model"), size: (COL1_W, 20), position: (COL1_X, 176), font: Some(&data.font_heading))]
    heading_model: nwg::Label,

    #[nwg_control(text: "", size: (COL1_W, 1), position: (COL1_X, 198), background_color: Some([214, 219, 226]))]
    line_model: nwg::Label,

    #[nwg_control(text: localization::text("option.model.name"), size: (90, 22), position: (14, 206))]
    label_model_name: nwg::Label,

    #[nwg_control(size: (390, 26), position: (110, 204))]
    #[nwg_events(OnTextInput: [SettingsApp::guard_empty_text])]
    model_name: nwg::TextInput,

    #[nwg_control(text: localization::text("option.hint.model"), size: (390, 16), position: (110, 232), font: Some(&data.font_hint))]
    hint_model: nwg::Label,

    #[nwg_control(text: localization::text("option.vision.model"), size: (130, 24), position: (14, 254), flags: "VISIBLE|TAB_STOP")]
    is_vision_model: nwg::CheckBox,

    #[nwg_control(text: localization::text("option.api.key"), size: (90, 22), position: (14, 284))]
    label_api_key: nwg::Label,

    #[nwg_control(size: (240, 26), position: (110, 282), password: Some('·'))]
    #[nwg_events(OnTextInput: [SettingsApp::guard_empty_text])]
    api_key: nwg::TextInput,

    #[nwg_control(text: localization::text("option.run_connect_test"), size: (144, 26), position: (356, 282))]
    #[nwg_events(OnButtonClick: [SettingsApp::connect_test])]
    button_run_test: nwg::Button,

    #[nwg_control(text: localization::text("option.hint.api.key"), size: (90, 16), position: (110, 310), font: Some(&data.font_hint))]
    hint_api_key: nwg::Label,

    #[nwg_control(text: localization::text("option.api.key.in.env"), size: (320, 22), position: (210, 310), flags: "VISIBLE|TAB_STOP")]
    #[nwg_events(OnButtonClick: [SettingsApp::api_key_input_readonly])]
    api_key_in_env: nwg::CheckBox,

    #[nwg_control(text: localization::text("option.extra.json"), size: (160, 26), position: (14, 332))]
    #[nwg_events(OnButtonClick: [SettingsApp::open_extra_json])]
    button_extra_json: nwg::Button,

    #[nwg_control(text: localization::text("option.force.ollama"), size: (220, 24), position: (184, 333), flags: "VISIBLE|TAB_STOP")]
    force_ollama_api: nwg::CheckBox,

    #[nwg_control(text: localization::text("option.server"), size: (90, 22), position: (14, 370))]
    label_server: nwg::Label,

    #[nwg_control(size: (120, 90), position: (110, 364), flags: "VISIBLE|TAB_STOP",
                  collection: vec!["ollama".to_string(), localization::text("option.server.builtin").to_string(), localization::text("option.server.custom").to_string()])]
    #[nwg_events(OnComboxBoxSelection: [SettingsApp::on_server_changed])]
    server_name: nwg::ComboBox<String>,

    #[nwg_control(size: (262, 26), position: (238, 368))]
    #[nwg_events(OnTextInput: [SettingsApp::guard_empty_text])]
    server_url: nwg::TextInput,

    #[nwg_control(text: localization::text("option.hint.server"), size: (262, 16), position: (238, 396), font: Some(&data.font_hint))]
    hint_server: nwg::Label,

    // ================= 左列 · 图片与消息 =================
    #[nwg_control(text: localization::text("option.group.media"), size: (COL1_W, 20), position: (COL1_X, 466), font: Some(&data.font_heading))]
    heading_media: nwg::Label,

    #[nwg_control(text: "", size: (COL1_W, 1), position: (COL1_X, 488), background_color: Some([214, 219, 226]))]
    line_media: nwg::Label,

    #[nwg_control(text: localization::text("option.max.image.count"), size: (100, 22), position: (14, 494))]
    label_max_image_count: nwg::Label,

    #[nwg_control(size: (80, 26), position: (120, 492), flags: "VISIBLE|TAB_STOP|NUMBER")]
    #[nwg_events(OnTextInput: [SettingsApp::max_image_count_changed])]
    max_image_count: nwg::TextInput,

    #[nwg_control(text: localization::text("option.max.image.hint"), size: (300, 16), position: (208, 496), font: Some(&data.font_hint))]
    label_max_image_hint: nwg::Label,

    #[nwg_control(text: localization::text("option.send.image.possibility"), size: (200, 22), position: (14, 524))]
    label_possibility: nwg::Label,

    #[nwg_control(size: (282, 28), position: (218, 522), range: Some(0..100), pos: Some(0),
                  flags: "VISIBLE|TAB_STOP|HORIZONTAL")]
    #[nwg_events(OnHorizontalScroll: [SettingsApp::possibility_changed])]
    send_image_possibility: nwg::TrackBar,

    #[nwg_control(text: localization::text("option.with.image"), size: (110, 24), position: (14, 556), flags: "VISIBLE|TAB_STOP")]
    with_image: nwg::CheckBox,

    #[nwg_control(text: localization::text("option.at.detect"), size: (120, 24), position: (140, 556), flags: "VISIBLE|TAB_STOP")]
    at_detect: nwg::CheckBox,

    // ================= 左列 · 节奏与输出 =================
    #[nwg_control(text: localization::text("option.group.rhythm"), size: (COL1_W, 20), position: (COL1_X, 612), font: Some(&data.font_heading))]
    heading_rhythm: nwg::Label,

    #[nwg_control(text: "", size: (COL1_W, 1), position: (COL1_X, 634), background_color: Some([214, 219, 226]))]
    line_rhythm: nwg::Label,

    #[nwg_control(text: localization::text("option.scroll"), size: (110, 22), position: (14, 640))]
    label_scroll: nwg::Label,

    #[nwg_control(size: (70, 26), position: (128, 638), flags: "VISIBLE|TAB_STOP|NUMBER")]
    #[nwg_events(OnTextInput: [SettingsApp::scroll_changed])]
    scroll: nwg::TextInput,

    #[nwg_control(text: localization::text("option.sleep"), size: (180, 22), position: (210, 640))]
    label_sleep: nwg::Label,

    #[nwg_control(text: "", size: (64, 26), position: (384, 638), flags: "VISIBLE|TAB_STOP|NUMBER")]
    sleep: nwg::TextInput,

    #[nwg_control(text: localization::text("option.max_output"), size: (110, 22), position: (14, 670))]
    label_max_output: nwg::Label,

    #[nwg_control(text: "", size: (70, 26), position: (128, 668), flags: "VISIBLE|TAB_STOP|NUMBER")]
    #[nwg_events(OnTextInput: [SettingsApp::max_output_changed])]
    max_output: nwg::TextInput,

    #[nwg_control(text: localization::text("option.simulate.output.speed"), size: (190, 24), position: (210, 669), flags: "VISIBLE|TAB_STOP")]
    simulate_output_speed: nwg::CheckBox,

    #[nwg_control(text: localization::text("option.tab.times"), size: (100, 22), position: (14, 700))]
    label_tab_times: nwg::Label,

    #[nwg_control(size: (111, 72), position: (128, 694), flags: "VISIBLE|TAB_STOP",
                  collection: vec!["7".to_string(), "8".to_string()])]
    tab_times: nwg::ComboBox<String>,

    // ================= 右列 · 提示文本 =================
    #[nwg_control(text: localization::text("option.group.system"), size: (COL2_W, 20), position: (COL2_X, 50), font: Some(&data.font_heading))]
    heading_system: nwg::Label,

    #[nwg_control(text: "", size: (COL2_W, 1), position: (COL2_X, 72), background_color: Some([214, 219, 226]))]
    line_system: nwg::Label,

    #[nwg_control(text: localization::text("option.hint.system.text"), size: (COL2_W, 16), position: (COL2_X, 78), font: Some(&data.font_hint))]
    hint_system_text: nwg::Label,

    #[nwg_control(size: (532, 360), position: (COL2_X, 98), flags: "VISIBLE|TAB_STOP|VSCROLL")]
    system_text: nwg::TextBox,

    // ================= 右列 · 运行计划 =================
    #[nwg_control(text: localization::text("option.group.plan"), size: (COL2_W, 20), position: (COL2_X, 468), font: Some(&data.font_heading))]
    heading_plan: nwg::Label,

    #[nwg_control(text: "", size: (COL2_W, 1), position: (COL2_X, 490), background_color: Some([214, 219, 226]))]
    line_plan: nwg::Label,

    #[nwg_control(text: localization::text("option.timeout"), size: (150, 22), position: (534, 496))]
    label_timeout: nwg::Label,

    #[nwg_control(size: (80, 26), position: (690, 494), flags: "VISIBLE|TAB_STOP|NUMBER")]
    remote_server_timeout: nwg::TextInput,

    #[nwg_control(text: localization::text("option.hint.timeout"), size: (286, 16), position: (780, 499), font: Some(&data.font_hint))]
    hint_timeout: nwg::Label,

    #[nwg_control(text: localization::text("option.rest.schedule"), size: (110, 22), position: (534, 526))]
    label_rest_schedule: nwg::Label,

    #[nwg_control(size: (200, 26), position: (652, 524), flags: "VISIBLE|TAB_STOP")]
    #[nwg_events(OnTextInput: [SettingsApp::guard_empty_text])]
    rest_schedule: nwg::TextInput,

    #[nwg_control(text: localization::text("option.rest.schedule.hint"), size: (COL2_W, 16), position: (534, 552), font: Some(&data.font_hint))]
    label_rest_schedule2: nwg::Label,

    // ================= 右列 · 自动化 =================
    #[nwg_control(text: localization::text("option.group.auto"), size: (COL2_W, 20), position: (COL2_X, 576), font: Some(&data.font_heading))]
    heading_auto: nwg::Label,

    #[nwg_control(text: "", size: (COL2_W, 1), position: (COL2_X, 598), background_color: Some([214, 219, 226]))]
    line_auto: nwg::Label,

    #[nwg_control(text: localization::text("option.auto.focusing"), size: (180, 24), position: (534, 604), flags: "VISIBLE|TAB_STOP")]
    auto_focusing: nwg::CheckBox,

    #[nwg_control(text: localization::text("option.mouse.smooth"), size: (170, 24), position: (724, 604), flags: "VISIBLE|TAB_STOP")]
    mouse_smooth_move: nwg::CheckBox,

    // 随机点击偏移：普通点击 ±N 像素；红点只往左上偏 N 像素
    #[nwg_control(text: localization::text("option.random.offset"), size: (150, 24), position: (534, 632), flags: "VISIBLE|TAB_STOP")]
    random_offset: nwg::CheckBox,

    #[nwg_control(text: localization::text("option.random.offset.max"), size: (90, 22), position: (690, 634))]
    label_random_offset_max: nwg::Label,

    #[nwg_control(size: (48, 26), position: (782, 630), flags: "VISIBLE|TAB_STOP|NUMBER")]
    #[nwg_events(OnTextInput: [SettingsApp::offset_changed])]
    random_offset_max: nwg::TextInput,

    #[nwg_control(text: localization::text("option.red.dot.offset"), size: (90, 22), position: (838, 634))]
    label_red_dot_offset: nwg::Label,

    #[nwg_control(size: (48, 26), position: (930, 630), flags: "VISIBLE|TAB_STOP|NUMBER")]
    #[nwg_events(OnTextInput: [SettingsApp::offset_changed])]
    red_dot_offset: nwg::TextInput,

    // 远程附件：模型把图片/音频/文件以链接给出时是否下载到本地
    #[nwg_control(text: localization::text("option.remote.images"), size: (170, 24), position: (534, 664), flags: "VISIBLE|TAB_STOP")]
    remote_images: nwg::CheckBox,

    #[nwg_control(text: localization::text("option.remote.audios"), size: (170, 24), position: (712, 664), flags: "VISIBLE|TAB_STOP")]
    remote_audios: nwg::CheckBox,

    #[nwg_control(text: localization::text("option.remote.files"), size: (170, 24), position: (890, 664), flags: "VISIBLE|TAB_STOP")]
    remote_files: nwg::CheckBox,

    #[nwg_control(text: localization::text("option.hint.remote"), size: (COL2_W, 12), position: (COL2_X, 692), font: Some(&data.font_hint))]
    hint_remote: nwg::Label,

    // ================= 右列 · 状态 =================
    #[nwg_control(text: localization::text("option.group.status"), size: (COL2_W, 20), position: (COL2_X, 712), font: Some(&data.font_heading))]
    heading_status: nwg::Label,

    #[nwg_control(text: "", size: (COL2_W, 1), position: (COL2_X, 734), background_color: Some([214, 219, 226]))]
    line_status: nwg::Label,

    #[nwg_control(text: localization::text("option.token.count"), size: (90, 22), position: (534, 740))]
    label_token_count: nwg::Label,

    #[nwg_control(text: "0", size: (120, 22), position: (630, 740))]
    token_count: nwg::Label,

    #[nwg_control(text: localization::text("option.reset.token"), size: (140, 26), position: (760, 738))]
    #[nwg_events(OnButtonClick: [SettingsApp::reset_token_count])]
    button_reset_token: nwg::Button,

    #[nwg_control(text: localization::text("option.tab.after.match.template.failed"), size: (300, 24), position: (250, 750), flags: "VISIBLE|TAB_STOP")]
    tab_after_match_template_failed: nwg::CheckBox,

    // ================= 右列 · 其他 =================
    #[nwg_control(text: localization::text("option.group.other"), size: (COL2_W, 20), position: (COL2_X, 784), font: Some(&data.font_heading))]
    heading_other: nwg::Label,

    #[nwg_control(text: "", size: (COL2_W, 1), position: (COL2_X, 806), background_color: Some([214, 219, 226]))]
    line_other: nwg::Label,

    #[nwg_control(text: localization::text("option.upload.image.when.answer.none"), size: (250, 24), position: (534, 814), flags: "VISIBLE|TAB_STOP")]
    upload_image_when_answer_is_none: nwg::CheckBox,

    #[nwg_control(text: localization::text("option.send.log"), size: (200, 24), position: (790, 814), flags: "VISIBLE|TAB_STOP")]
    send_log: nwg::CheckBox,
}

impl SettingsApp {
    /// 对应 `Form1_Load`：把窗口摆到右下角、客户区定为 1075x489，然后载入配置。
    fn on_init(&self) {
        // nwg 的 set_size 收的是"客户区"尺寸，内部会按 DPI 换算再加上边框，
        // 正好对应 C# 的 ClientSize。
        self.window.set_size(CLIENT_WIDTH, CLIENT_HEIGHT);

        // C# 是 `Left = Screen.Width - Width - 20`（Width 为窗口外框宽），
        // 这里同理：全部按逻辑像素算。
        let (frame_width, frame_height) = self.frame_size();
        let (client_width, client_height) = self.window.size();
        let scale = nwg::scale_factor();
        let screen_width = (nwg::Monitor::width() as f64 / scale) as i32;
        let screen_height = (nwg::Monitor::height() as f64 / scale) as i32;

        let x = screen_width - (client_width as i32 + frame_width) - MARGIN_RIGHT;
        let y = screen_height - (client_height as i32 + frame_height) - MARGIN_BOTTOM;
        self.window.set_position(x.max(0), y.max(0));

        self.load_settings();
    }

    /// 对应 C# 的终结器 `~Form1()`：关闭窗口时保存。
    fn on_close(&self) {
        self.save_config();
        nwg::stop_thread_dispatch();
    }

    /// 窗口外框比客户区大出来的部分（逻辑像素）。
    fn frame_size(&self) -> (i32, i32) {
        let Some(hwnd) = self.window.handle.hwnd() else {
            return (0, 0);
        };
        if hwnd.is_null() {
            return (0, 0);
        }

        let (mut outer, mut client) = (
            RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
        );
        // SAFETY: hwnd 来自已创建的窗口；两个 RECT 都是本函数栈上的有效内存。
        unsafe {
            GetWindowRect(hwnd, &mut outer);
            GetClientRect(hwnd, &mut client);
        }

        let scale = nwg::scale_factor();
        let width = (outer.right - outer.left) - (client.right - client.left);
        let height = (outer.bottom - outer.top) - (client.bottom - client.top);
        (
            ((width as f64 / scale).round() as i32).max(0),
            ((height as f64 / scale).round() as i32).max(0),
        )
    }

    /// 对应 `Form1_Load` 里把 config.ini 读进各个控件的那一段。
    fn load_settings(&self) {
        let settings = Settings::load();

        self.vname.set_text(&settings.version);
        self.user_name.set_text(&settings.name);
        self.win_width.set_text(&settings.width.to_string());
        self.win_height.set_text(&settings.height.to_string());
        self.max_image_count
            .set_text(&settings.max_image_count.to_string());
        self.model_name.set_text(&settings.model_name);
        self.is_vision_model
            .set_check_state(check_state(settings.is_vision_model));
        self.api_key.set_text(&settings.api_key);
        self.scroll.set_text(&settings.scroll.to_string());
        self.with_image
            .set_check_state(check_state(settings.with_image));
        self.remote_images
            .set_check_state(check_state(settings.remote_images));
        self.remote_audios
            .set_check_state(check_state(settings.remote_audios));
        self.remote_files
            .set_check_state(check_state(settings.remote_files));
        self.auto_focusing
            .set_check_state(check_state(settings.auto_focusing));
        self.at_detect
            .set_check_state(check_state(settings.at_detect));
        self.remote_server_timeout
            .set_text(&settings.remote_server_timeout.to_string());
        self.force_ollama_api
            .set_check_state(check_state(settings.force_ollama_api));

        set_trackbar_pos(
            &self.send_image_possibility,
            settings.send_image_possibility.clamp(0, 100),
        );

        self.rest_schedule.set_text(&settings.rest_schedule);
        self.simulate_output_speed
            .set_check_state(check_state(settings.simulate_output_speed));
        self.refresh_possibility_label();

        // Win32 下拉框的显示区高度由字体决定，不会理会 builder 里给的高度，
        // 而 C# 那两个 Select 都是 36 高，所以这里手动对齐。
        fit_combo_height(&self.server_name, 36);
        fit_combo_height(&self.tab_times, 36);

        // C# 先设置下拉的 SelectedIndex（会触发一次联动），随后又用配置里的原文覆盖输入框，
        // 所以最终一定是"输入框显示配置原文、可用性按下拉选择"。
        let server_index = server_index(&settings.server_url);
        self.server_name.set_selection(Some(server_index));
        self.server_url.set_text(&settings.server_url);
        self.set_server_url_enabled(server_index == CUSTOM_SERVER_INDEX);

        // tab_times 只允许 7 或 8，其它值按 C# 的处理落到 8。
        self.tab_times
            .set_selection(Some(if settings.tab_times == 7 { 0 } else { 1 }));

        self.system_text.set_text(&config::load_system_text());

        self.token_count
            .set_text(&match config::load_token_count() {
                Some(text) => text,
                None => config::reset_token_count().unwrap_or_else(|_| "0".to_string()),
            });
        self.sleep.set_text(&settings.sleep.to_string());
        self.mouse_smooth_move
            .set_check_state(check_state(settings.mouse_smooth_move));
        self.random_offset
            .set_check_state(check_state(settings.random_offset));
        self.random_offset_max
            .set_text(&settings.random_offset_max.to_string());
        self.red_dot_offset
            .set_text(&settings.red_dot_offset.to_string());
        self.max_output.set_text(&settings.max_output.to_string());
        self.tab_after_match_template_failed
            .set_check_state(check_state(settings.tab_after_match_template_failed));
        self.api_key_in_env
            .set_check_state(check_state(settings.api_key_in_env));
        self.upload_image_when_answer_is_none
            .set_check_state(check_state(settings.upload_image_when_answer_is_none));
        self.send_log
            .set_check_state(check_state(settings.send_log));

        self.api_key.set_readonly(settings.api_key_in_env);
    }

    /// 对应 `Form1.SaveConfig`：把界面上的值攒成 [`Settings`] 并写回文件。
    fn save_config(&self) {
        let settings = Settings {
            version: self.vname.text(),
            name: self.user_name.text(),
            // Designer 里这几个 InputNumber 带上下限，这里在写盘时补上夹紧。
            width: read(&self.win_width, Settings::default().width).max(WINDOW_WIDTH_MIN),
            height: read(&self.win_height, Settings::default().height).min(WINDOW_HEIGHT_MAX),
            max_image_count: read(&self.max_image_count, Settings::default().max_image_count)
                .clamp(MAX_IMAGE_MIN, MAX_IMAGE_MAX),
            model_name: self.model_name.text(),
            is_vision_model: self.is_vision_model.check_state() == nwg::CheckBoxState::Checked,
            api_key: self.api_key.text(),
            server_url: self.server_url.text(),
            scroll: read(&self.scroll, Settings::default().scroll).clamp(SCROLL_MIN, SCROLL_MAX),
            with_image: self.with_image.check_state() == nwg::CheckBoxState::Checked,
            // 自动点击登录没有界面开关，恒为 false
            auto_login: false,
            remote_images: self.remote_images.check_state() == nwg::CheckBoxState::Checked,
            remote_audios: self.remote_audios.check_state() == nwg::CheckBoxState::Checked,
            remote_files: self.remote_files.check_state() == nwg::CheckBoxState::Checked,
            auto_focusing: self.auto_focusing.check_state() == nwg::CheckBoxState::Checked,
            send_image_possibility: self.send_image_possibility.pos() as i32,
            at_detect: self.at_detect.check_state() == nwg::CheckBoxState::Checked,
            remote_server_timeout: read(
                &self.remote_server_timeout,
                Settings::default().remote_server_timeout,
            )
            .max(TIMEOUT_MIN),
            force_ollama_api: self.force_ollama_api.check_state() == nwg::CheckBoxState::Checked,
            // 对应 `TabTimes.SelectedIndex == 0 ? 7 : 8`
            tab_times: if self.tab_times.selection() == Some(0) {
                7
            } else {
                8
            },
            sleep: read(&self.sleep, 0),
            mouse_smooth_move: self.mouse_smooth_move.check_state() == nwg::CheckBoxState::Checked,
            random_offset: self.random_offset.check_state() == nwg::CheckBoxState::Checked,
            random_offset_max: read(
                &self.random_offset_max,
                Settings::default().random_offset_max,
            )
            .min(OFFSET_MAX as u32),
            red_dot_offset: read(&self.red_dot_offset, Settings::default().red_dot_offset)
                .min(OFFSET_MAX as u32),
            max_output: read(&self.max_output, MAX_OUTPUT_MAX),
            rest_schedule: read(&self.rest_schedule, Settings::default().rest_schedule),
            simulate_output_speed: self.simulate_output_speed.check_state()
                == nwg::CheckBoxState::Checked,
            tab_after_match_template_failed: self.tab_after_match_template_failed.check_state()
                == nwg::CheckBoxState::Checked,
            api_key_in_env: self.api_key_in_env.check_state() == nwg::CheckBoxState::Checked,
            upload_image_when_answer_is_none: self.upload_image_when_answer_is_none.check_state()
                == nwg::CheckBoxState::Checked,
            send_log: self.send_log.check_state() == nwg::CheckBoxState::Checked,
        };

        if let Err(e) = settings.save(&self.system_text.text()) {
            nwg::modal_error_message(&self.window, localization::text("option.title"), &e);
        }
    }
    /// 对应 `IsNULL`：这几个输入框不允许为空，空的话填上占位符 `_`。
    ///
    /// C# 是逐次按键触发的，这里保持同样时机。
    fn guard_empty_text(&self) {
        for input in [
            &self.user_name,
            &self.model_name,
            &self.api_key,
            &self.server_url,
            &self.rest_schedule,
        ] {
            if input.text().trim().is_empty() {
                input.set_text(NULLSTR);
            }
        }
    }

    /// 对应 `MaxImageCount_ValueChanged`：把值夹到 0..4。
    fn max_image_count_changed(&self) {
        clamp_input(&self.max_image_count, MAX_IMAGE_MIN, MAX_IMAGE_MAX);
    }

    /// 对应 `Scroll_ValueChanged`：把值夹到 1..200。
    fn scroll_changed(&self) {
        clamp_input(&self.scroll, SCROLL_MIN, SCROLL_MAX);
    }
    fn max_output_changed(&self) {
        clamp_input(&self.max_output, 0, MAX_OUTPUT_MAX.into());
    }

    /// 随机偏移幅度：夹到 0..=255（qqpilot5 里按 u8 处理，超过会截断）。
    fn offset_changed(&self) {
        clamp_input(&self.random_offset_max, OFFSET_MIN, OFFSET_MAX);
        clamp_input(&self.red_dot_offset, OFFSET_MIN, OFFSET_MAX);
    }

    /// 对应 `SendImagePossibility` 的取值变化：把数值回显到左侧标签。
    fn possibility_changed(&self) {
        self.refresh_possibility_label();
    }

    fn refresh_possibility_label(&self) {
        self.label_possibility.set_text(&format!(
            "{}: {}",
            localization::text("option.send.image.possibility"),
            self.send_image_possibility.pos()
        ));
    }

    /// 对应 `ServerName_SelectedIndexChanged`。
    fn on_server_changed(&self) {
        match self.server_name.selection() {
            Some(0) => {
                self.server_url.set_text("ollama");
                self.set_server_url_enabled(false);
            }
            Some(1) => {
                self.server_url.set_text("builtin");
                self.set_server_url_enabled(false);
            }
            _ => self.set_server_url_enabled(true),
        }
    }

    fn set_server_url_enabled(&self, enabled: bool) {
        self.server_url.set_readonly(!enabled);
        self.force_ollama_api.set_enabled(enabled);
    }

    /// 对应 `ResetTokenConuter`。
    fn reset_token_count(&self) {
        match config::reset_token_count() {
            Ok(text) => self.token_count.set_text(&text),
            Err(e) => {
                nwg::modal_error_message(&self.window, localization::text("option.title"), &e);
            }
        }
    }

    /// 对应 `buttonShadow3_Click`：用记事本打开 extra.json。
    ///
    /// C# 版会 `WaitForExit()` 把消息循环一起卡住；这里改成不等待，设置窗口保持可用。
    fn open_extra_json(&self) {
        if let Err(e) = Command::new("notepad").arg("extra.json").spawn() {
            nwg::modal_error_message(
                &self.window,
                localization::text("option.title"),
                &format!("{}: {e}", localization::text("error.extra.json.open")),
            );
        }
    }

    fn api_key_input_readonly(&self) {
        if self.api_key_in_env.check_state() == nwg::CheckBoxState::Checked {
            let translate = localization::load();

            let owner = handle_of(&self.window.handle);

            if message_box(
                owner,
                &localization::get(&translate, "option.reset.key"),
                &localization::get(&translate, "option.title"),
                MB_OKCANCEL | MB_ICONINFORMATION,
            ) != IDOK
            {
                self.api_key_in_env
                    .set_check_state(nwg::CheckBoxState::Unchecked);
                return;
            }
            self.api_key.set_text("ENV");

            self.api_key.set_readonly(true);
        } else {
            self.api_key.set_readonly(false);
        }
    }
    /// 「连通性测试」：确认后按**界面当前**的参数真发一次最小请求。
    ///
    /// 用的是界面上的值而不是 `config.ini` 里的——用户往往是改完地址/模型就想点一下，
    /// 这时候还没点「保存设置」。
    ///
    /// 请求放在后台线程里跑：超时最长可以到 `remote_server_timeout`（最少 60 秒），
    /// 在 UI 线程上同步等会让窗口假死。测试期间按钮被禁用并显示「测试中…」，
    /// 免得连点发出好几次请求。
    fn connect_test(&self) {
        let translate = localization::load();
        let t = |key: &str| localization::get(&translate, key);
        let probe = self.current_probe();
        let owner = handle_of(&self.window.handle);
        if probe.endpoint().is_none() {
            message_box(
                owner,
                &t("option.testconnect.builtin"),
                &t("option.run_connect_test"),
                MB_OK | MB_ICONINFORMATION,
            );
            return;
        }
        if message_box(
            owner,
            &t("option.warning.testconnect.consume"),
            &t("option.run_connect_test"),
            MB_OKCANCEL | MB_ICONINFORMATION,
        ) != IDOK
        {
            return;
        }

        let button = handle_of(&self.button_run_test.handle);
        self.button_run_test
            .set_text(&t("option.testconnect.testing"));
        self.button_run_test.set_enabled(false);

        std::thread::spawn(move || {
            let result = connect_test::run(&probe);

            // 翻译表在后台线程里重新载入一次：`Translation` 不是 `Send`。
            let translate = localization::load();
            let t = |key: &str| localization::get(&translate, key);
            let (title, body, icon) = match &result {
                Ok(outcome) => (
                    t("option.testconnect.success.title"),
                    describe_success(&t, &probe, outcome),
                    MB_ICONINFORMATION,
                ),
                Err(failure) => (
                    t("option.testconnect.failed.title"),
                    describe_failure(&t, &probe, failure),
                    MB_ICONERROR,
                ),
            };
            message_box(owner, &body, &title, MB_OK | icon);

            // 恢复按钮。窗口要是已经被关掉，这两下调用什么也不会发生。
            if button != 0 {
                let hwnd = button as HWND;
                let label = wide(localization::text("option.run_connect_test"));
                // SAFETY: 句柄来自本进程的按钮，label 以 0 结尾。
                unsafe {
                    SetWindowTextW(hwnd, label.as_ptr());
                    EnableWindow(hwnd, 1);
                }
            }
        });
    }

    /// 把界面上的值攒成一次测试请求的参数。
    fn current_probe(&self) -> Probe {
        // 空输入框会被 `guard_empty_text` 填成占位符 `_`，那不是真的 key。
        let api_key = self.api_key.text();
        let api_key = if api_key.trim() == NULLSTR {
            String::new()
        } else {
            api_key
        };

        Probe {
            server_url: self.server_url.text(),
            model: self.model_name.text(),
            api_key,
            force_ollama_api: self.force_ollama_api.check_state() == nwg::CheckBoxState::Checked,
            timeout_secs: read(
                &self.remote_server_timeout,
                Settings::default().remote_server_timeout,
            )
            .max(TIMEOUT_MIN) as u64,
        }
    }
}

/// 成功时给用户看的内容：打到哪儿、用的什么模型、多久、回了什么。
fn describe_success(t: &impl Fn(&str) -> String, probe: &Probe, outcome: &Outcome) -> String {
    let mut lines = vec![
        format!(
            "{}: {}",
            t("option.testconnect.url"),
            probe.endpoint().unwrap_or_default()
        ),
        format!("{}: {}", t("option.model.name"), probe.model),
        format!(
            "HTTP {} · {:.2}s",
            outcome.status,
            outcome.elapsed.as_secs_f64()
        ),
    ];
    if let Some(reply) = &outcome.reply {
        lines.push(format!("{}: {reply}", t("option.testconnect.reply")));
    }
    lines.join("\n")
}

/// 失败时给用户看的内容：打到哪儿 + 失败原因（尽量保留服务器原话）。
fn describe_failure(t: &impl Fn(&str) -> String, probe: &Probe, failure: &Failure) -> String {
    let reason = match failure {
        Failure::NoEndpoint => t("option.testconnect.builtin"),
        Failure::Timeout => format!(
            "{} ({}s)",
            t("option.testconnect.timeout"),
            probe.timeout_secs
        ),
        Failure::Transport(error) => error.clone(),
        Failure::Status { status, body } => format!("HTTP {status}\n{body}"),
        Failure::ApiError(message) => message.clone(),
        Failure::NotJson(body) => format!("{}\n{body}", t("option.testconnect.notjson")),
    };
    format!(
        "{}: {}\n\n{reason}",
        t("option.testconnect.url"),
        probe.endpoint().unwrap_or_default()
    )
}

/// 由下拉框选项推导出来的"自定义服务器"下标，对应 `ServerName.Items` 的第三项。
const CUSTOM_SERVER_INDEX: usize = 2;

/// 对应 `general["server_url"].ToLower() switch { "ollama" => 0, "builtin" => 1, _ => 2 }`。
fn server_index(server_url: &str) -> usize {
    match server_url.to_lowercase().as_str() {
        "ollama" => 0,
        "builtin" => 1,
        _ => CUSTOM_SERVER_INDEX,
    }
}

/// 把下拉框的"显示区"调成指定高度（逻辑像素）。
///
/// Win32 下拉框的显示区高度由字体决定，builder 里给的高度不会生效，而 C# 那两个
/// `Select` 都是 36 高。`CB_SETITEMHEIGHT` 传 `wParam = -1` 只能设置显示区高度，
/// 总高度还要加上上下边框，所以这里先量出边框再补。
///
/// **别把 builder 里的尺寸改回一个显示区的高度**：`CBS_DROPDOWNLIST` 的窗口高度是
/// "显示区 + 下拉列表区"，显示区撑到 36 之后剩下的才是列表区。只给 36 的话列表区
/// 就剩 1 像素，点开只有一条缝（下拉菜单"坏了"就是这个原因）。所以那两个下拉框在
/// builder 里故意写高了：90 = 36 + 3 行，72 = 36 + 2 行。
fn fit_combo_height(combo: &nwg::ComboBox<String>, logical_height: i32) {
    let Some(hwnd) = combo.handle.hwnd() else {
        return;
    };
    if hwnd.is_null() {
        return;
    }
    let target = (logical_height as f64 * nwg::scale_factor()).round() as isize;

    // 全部按物理像素量，别和 nwg 的逻辑像素口径混在一起。
    let mut client = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: hwnd 来自已创建的下拉框，client 是本函数栈上的有效内存。
    unsafe {
        GetClientRect(hwnd, &mut client);
    }
    let total = (client.bottom - client.top) as isize;
    // SAFETY: 同上，CB_GETITEMHEIGHT 只收发整数。
    let item = unsafe { SendMessageW(hwnd, CB_GETITEMHEIGHT, usize::MAX, 0) } as isize;
    let border = (total - item).max(0);

    // SAFETY: 同上。
    unsafe {
        SendMessageW(hwnd, CB_SETITEMHEIGHT, usize::MAX, (target - border).max(0));
    }
}

/// `WM_USER + 5`：设置轨道条位置（wParam = 是否重绘，lParam = 新位置）。
///
/// nwg 的 `TrackBar::set_pos` 发的是 `TBM_SETPOSNOTIFY`，在这个环境里位置根本没变
/// （读回来还是 0，配置里的「发送图片概率」每次保存都变成 0），所以这里直接发 `TBM_SETPOS`。
const TBM_SETPOS: u32 = 0x0405;

fn set_trackbar_pos(bar: &nwg::TrackBar, value: i32) {
    let Some(hwnd) = bar.handle.hwnd() else {
        return;
    };
    if hwnd.is_null() {
        return;
    }
    // SAFETY: hwnd 来自已创建的轨道条；TBM_SETPOS 只收发整数。
    unsafe {
        SendMessageW(hwnd, TBM_SETPOS, 1, value as isize);
    }
}

fn check_state(value: bool) -> nwg::CheckBoxState {
    if value {
        nwg::CheckBoxState::Checked
    } else {
        nwg::CheckBoxState::Unchecked
    }
}

/// 读取数字输入框；内容不是数字时回落到默认值
fn read<T>(input: &nwg::TextInput, fallback: T) -> T
where
    T: std::str::FromStr,
{
    input.text().trim().parse::<T>().unwrap_or(fallback)
}

/// 把输入框里的数字夹进范围；不是数字就原样留着，等用户继续输。
fn clamp_input(input: &nwg::TextInput, min: i32, max: i32) {
    let Ok(value) = input.text().trim().parse::<i32>() else {
        return;
    };
    let clamped = value.clamp(min, max);
    if clamped != value {
        input.set_text(&clamped.to_string());
    }
}

fn main() {
    #[allow(deprecated)]
    unsafe {
        nwg::set_dpi_awareness();
    }

    let ui_init_failed = localization::text("error.ui.init");
    nwg::init().expect(ui_init_failed);

    #[allow(deprecated)]
    unsafe {
        nwg::set_dpi_awareness();
    }

    // 界面文案全是中文，用微软雅黑比系统默认字体好看；设置失败就沿用系统默认。
    let _ = nwg::Font::set_global_family("Microsoft YaHei UI");

    let ui_build_failed = localization::text("error.ui.build");
    let _app = SettingsApp::build_ui(Default::default()).expect(ui_build_failed);
    nwg::dispatch_thread_events();
}

// impl  Drop for  SettingsApp  {
//   fn drop(&mut self) {
//     self.save_config();
//  }
// }

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试用的假翻译：直接回 `t:<key>`，这样断言只关心拼出来的形状。
    fn fake_text(key: &str) -> String {
        format!("t:{key}")
    }

    fn probe(url: &str) -> Probe {
        Probe {
            server_url: url.to_string(),
            model: "qwen-test".to_string(),
            api_key: String::new(),
            force_ollama_api: false,
            timeout_secs: 60,
        }
    }

    #[test]
    fn server_index_matches_csharp_switch() {
        assert_eq!(server_index("ollama"), 0);
        assert_eq!(server_index("OLLAMA"), 0);
        assert_eq!(server_index("builtin"), 1);
        assert_eq!(server_index("BuiltIn"), 1);
        assert_eq!(
            server_index("http://192.168.1.100:8000/v1"),
            CUSTOM_SERVER_INDEX
        );
    }

    /// 消息框的文本必须以 0 结尾，否则 `MessageBoxW` 会一直往后读。
    #[test]
    fn wide_appends_a_terminator() {
        assert_eq!(wide("a"), vec![u16::from(b'a'), 0]);
        assert_eq!(wide(""), vec![0]);
    }

    /// 成功时要把"打到哪儿/用的什么模型/多久/回了什么"都摆出来。
    #[test]
    fn success_message_shows_url_model_elapsed_and_reply() {
        let outcome = Outcome {
            status: 200,
            elapsed: std::time::Duration::from_millis(1234),
            reply: Some("pong".to_string()),
        };
        let text = describe_success(&fake_text, &probe("https://api.example.com/v1/"), &outcome);

        assert!(
            text.contains("https://api.example.com/v1/chat/completions"),
            "{text}"
        );
        assert!(text.contains("qwen-test"), "{text}");
        assert!(text.contains("HTTP 200"), "{text}");
        assert!(text.contains("1.23s"), "{text}");
        assert!(text.ends_with("pong"), "{text}");
    }

    /// 失败时不能只剩一句"失败"：地址和服务器原话都要留着，用户才知道该改哪儿。
    #[test]
    fn failure_message_keeps_the_url_and_the_server_reply() {
        let text = describe_failure(
            &fake_text,
            &probe("https://api.example.com/v1"),
            &Failure::Status {
                status: 401,
                body: "bad api key".to_string(),
            },
        );

        assert!(
            text.contains("https://api.example.com/v1/chat/completions"),
            "{text}"
        );
        assert!(text.contains("HTTP 401"), "{text}");
        assert!(text.contains("bad api key"), "{text}");
    }

    /// 超时要把等待上限说出来，否则用户不知道还要等多久。
    #[test]
    fn timeout_message_mentions_the_limit() {
        let text = describe_failure(&fake_text, &probe("https://x/v1"), &Failure::Timeout);
        assert_eq!(
            text,
            "t:option.testconnect.url: https://x/v1/chat/completions\n\nt:option.testconnect.timeout (60s)"
        );
    }
}
