//! QQPilot5

// localization.rs 的测试用 json! 展开整张翻译表，默认递归上限不够。
#![recursion_limit = "256"]

mod accessibility;
mod answer;
mod audio;
mod chat_actions;
mod chat_content;
mod clipboard;
mod config;
mod conversation;
mod gui_operation;
mod hallucination_guard;
mod log;
mod native;
mod positions;
mod rest_schedule;
mod spinner;
mod tiny_lang_jaccard;
mod update;
mod upload;
mod upload_content;
mod vision;
mod websocket;

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

mod job_guard;

use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

use answer::Answer;
use log::Color;
use positions::RectI;
use upload_content::UploadContent;
// use windows_version::OsVersion;

use crate::gui_operation::press_key;
// use crate::cached_point::CachedPoint;
use crate::windows8::windows8;

/// 自动聚焦线程是否继续运行。
static AUTO_FOCUS_SHOULD_RUN: AtomicBool = AtomicBool::new(true);
/// Ctrl+C 置位，主循环据此收尾退出。
pub(crate) static CANCELLED: AtomicBool = AtomicBool::new(false);

/// Ctrl+C
unsafe extern "system" fn console_ctrl_handler(_ctrl_type: u32) -> i32 {
    CANCELLED.store(true, Ordering::SeqCst);
    1
}

mod localization;
mod sleep;
mod windows8;

use anyhow::Result;
// mod cached_point;
fn main() {
    let translate = localization::load();

    let settings = config::init();
    if settings.is_websocket_mode() && !settings.accessibility_tree {
        log::error(localization::get(
            &translate,
            "error.websocket.requires_accessibility",
        ));
        std::process::exit(1);
    }
    // sleep::ms_output(20000);
    // return;

    // let version_windows = OsVersion::current();
    // println!("{}", version_windows.major);
    // if version_windows.major > 8 {
    //     log::enable_utf8_output();
    // }
    if windows8() {
        log::enable_utf8_output();
    }

    // 先让 ScaleToINI.exe 把当前 DPI 缩放写回 config.ini，再统一读取配置。
    let mut scale_process = match Command::new("ScaleToINI.exe").spawn() {
        Ok(child) => Some(child),
        Err(e) => {
            log::error(e.to_string());
            None
        }
    };
    //ScaleToINI.exe需要时间...
    sleep::s(1);
    log::print(localization::get(&translate, "default.loading"));
    if let Some(child) = scale_process.as_mut() {
        let _ = child.wait();
    }

    gui_operation::init();

    // 右下角的运行状态浮窗。放进 Job 里，QQPilot 退出（包括 Ctrl+C）时一起结束。
    // `--parent` 只是兜底：万一 Job 没生效，浮窗也会盯着本进程自己退出。
    let overlay = job_guard::JobGuard::create_and_assign(
        &job_guard::resolve_program("InfoRunning2.exe"),
        &[], // &["--parent", &std::process::id().to_string()],
    );
    let _overlay_guard = match overlay {
        Ok(guard) => Some(guard),
        Err(error) => {
            log::warn(format!(
                "{}: {error}",
                localization::get(&translate, "error.overlay.launch")
            ));
            None
        }
    };

    // 无障碍树模式下，自身昵称从 QQ 顶栏资料卡读取；读不到时退回配置里的 name。
    let mut character_name = settings.name.clone();
    if settings.accessibility_tree {
        match accessibility::self_name() {
            Ok(name) => character_name = name,
            Err(error) => log::warn(format!(
                "{}: {error}",
                localization::get(&translate, "error.accessibility.tree.get.name")
            )),
        }
    }

    let mut token_count: i64 = match fs::read_to_string("tokencount.txt") {
        Ok(text) => match text.trim().trim_start_matches('\u{feff}').parse() {
            Ok(count) => count,
            Err(_) => {
                if let Err(a) = fs::write("tokencount.txt", "0") {
                    log::error(format!("{a}"));
                }
                0
            }
        },
        Err(_) => {
            let _ = fs::write("tokencount.txt", "0");
            0
        }
    };

    log::set_color(Color::Cyan);
    log::print(format!(
        "{} {}",
        localization::get(&translate, "program.name"),
        settings.version
    ));
    // arrow_load::stop_loading();
    log::reset();

    log::print(localization::get(&translate, "default.loading.success"));

    let os_description = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
    log::set_color(Color::Yellow);
    log::print(os_description);
    log::reset();

    let auto_focus_thread = thread::spawn(|| {
        while AUTO_FOCUS_SHOULD_RUN.load(Ordering::Relaxed) {
            gui_operation::focus();
            sleep::ms(4000);
        }
    });

    log::set_color(Color::Cyan);
    log::print("======================================================");
    log::print("");
    log::set_color(Color::Yellow);
    log::print(format!(
        "\t{}",
        localization::get(&translate, "warning.nevermovemouse")
    ));
    log::print("");
    log::set_color(Color::Cyan);
    log::print("======================================================");

    log::set_color(Color::Magenta);
    log::print(localization::get(&translate, "warning.minimum.bar"));

    log::set_color(Color::Cyan);
    log::print(format!(
        "{} {character_name}。",
        localization::get(&translate, "info.welcome")
    ));
    log::print(localization::get(&translate, "info.autofocus"));

    if settings.auto_login {
        log::print(localization::get(&translate, "info.autologin"));
        log::print(localization::get(&translate, "info.login.try"));

        for _ in 0..4 {
            vision::full_screenshot();
            let (x, y) = vision::contains_blue();
            if x == 0 && y == 0 {
                sleep::ms(1000);
                continue;
            }
            gui_operation::click(x as i32, y as i32);
            sleep::ms(2000);
        }
        sleep::ms(1000);
    }

    let layout = chat_actions::Layout::from_config(settings);
    log::debug(format!(
        "window size : {:?}",
        (
            (settings.width as f32 * settings.scale) as i32,
            (settings.height as f32 * settings.scale) as i32,
        )
    ));
    // 下面这些局部别名保持后续逻辑简洁；坐标统一由 Layout 计算。
    let comment_section = layout.comment_section;
    let upload_image_possible = layout.upload_image_possible;
    let record_audio_possible = layout.record_audio_possible;
    let recording_audio_possible = layout.recording_audio_possible;
    let upload_file_possible = layout.upload_file_possible;

    // SAFETY: 传入的是本文件里 'static 的合法处理函数。
    unsafe { SetConsoleCtrlHandler(Some(console_ctrl_handler), 1) };

    if settings.is_websocket_mode() {
        if let Err(error) = websocket::websocket_mode_main(settings, &layout, &translate) {
            log::error(format!("WebSocket 模式退出: {error}"));
            std::process::exit(1);
        }
        AUTO_FOCUS_SHOULD_RUN.store(false, Ordering::Relaxed);
        let _ = auto_focus_thread.join();
        return;
    }

    let mut answer_model: Option<Answer> = None;
    // 空闲累计秒数 + 下一次检查更新要攒够多少秒（启动后先查一次，之后每两小时一次）。
    let mut idle_seconds: u64 = 0;
    let mut next_update_check: u64 = update::FIRST_CHECK_SECS;
    // let mut copy_points_cache = CachedPoint::new_expired();
    while !CANCELLED.load(Ordering::Relaxed) {
        if rest_schedule::in_schedule(&settings.rest_schedule) {
            print!("{}\r", localization::get(&translate, "info.rest.schedule"));
            let _ = std::io::stdout().flush();
            sleep::s(60);
            continue;
        }
        print!(
            "{}\r",
            localization::get(&translate, "info.searchingnewmessage")
        );
        let _ = std::io::stdout().flush();

        let mut contain = chat_actions::find_unread_point(settings, &layout);

        if contain == (0, 0) {
            sleep::s(2);
            idle_seconds += 2;
            // 只在空闲时偶尔查一次更新；请求在后台线程里跑，提示也由它打印。
            if !update::has_update() && idle_seconds >= next_update_check {
                idle_seconds = 0;
                next_update_check = update::IDLE_CHECK_SECS;
                update::spawn_check();
            }

            continue;
        }

        //防抖
        sleep::ms(500);
        contain = chat_actions::find_unread_point(settings, &layout);
        if contain == (0, 0) {
            continue;
        }

        log::set_color(Color::Green);
        log::print(format!(
            "{}: {contain:?}",
            localization::get(&translate, "info.found.reddot")
        ));
        log::reset();

        chat_actions::open_unread_chat(settings, contain);
        sleep::ms(1000);
        if settings.accessibility_tree {
            match accessibility::self_name() {
                Ok(name) => character_name = name,
                Err(error) => log::debug(format!("无障碍树读取自身昵称失败: {error}")),
            }
        }

        let chat_contents = match chat_actions::collect_open_chat_messages(
            settings,
            &layout,
            &character_name,
            &translate,
        ) {
            Ok(contents) => contents,
            Err(error) => {
                log::warn(error);
                spinner::stop();
                chat_actions::exit_chat(settings, &layout);
                continue;
            }
        };

        spinner::start(
            Color::Green,
            &localization::get(&translate, "info.waitinganswer"),
        );

        gui_operation::click_center(comment_section);
        gui_operation::clear_input_section();

        let prompt_with_chat_name =
            if settings.accessibility_tree && settings.accessibility_add_chat_name {
                match accessibility::current_chat() {
                    Ok(Some(chat)) if !chat.name.trim().is_empty() => Some(
                        format_prompt_with_chat_name(&settings.system_prompt, chat.name.trim()),
                    ),
                    Ok(_) => {
                        log::debug("无障碍树没有读到当前聊天名称，跳过加入提示词".to_string());
                        None
                    }
                    Err(error) => {
                        log::debug(format!("无障碍树读取当前聊天名称失败: {error}"));
                        None
                    }
                }
            } else {
                None
            };

        let model = answer_model.get_or_insert_with(Answer::new);
        let results = match prompt_with_chat_name.as_deref() {
            Some(prompt) => model.get_answer_with(&chat_contents, prompt),
            None => model.get_answer(&chat_contents),
        }
        .unwrap_or_else(|| UploadContent::text_only(""));
        let result = results.text.clone().unwrap_or_default();
        let images_to_upload = results.absolute_images();
        let audios_to_upload = results.absolute_audios();
        let files_to_upload = results.absolute_files();

        if model.total_tokens != 0 {
            token_count += model.total_tokens;
            log::print(format!(
                "{}: {token_count}",
                localization::get(&translate, "info.tokencount")
            ));
            if let Err(e) = fs::write("tokencount.txt", token_count.to_string()) {
                log::error(e.to_string());
            }
        }

        spinner::stop();

        let mut answer_string = result.trim().to_string();
        // 先判断"模型有没有给出文字"，再拼日志：否则 send_log 一开 result 就永远非空，
        // "回答为空时上传图片"（upload_image_when_answer_is_none）再也不会触发。
        let answer_is_empty = answer_string.is_empty();
        if settings.send_log {
            let logs = log::pop();
            if !logs.is_empty() {
                if !answer_string.is_empty() {
                    answer_string.push_str("\n\n");
                }
                answer_string.push_str(&logs.join("\n"));
            }
        }

        if answer_is_empty {
            if results.has_attachments() {
                log::info(format!(
                    "{},{}",
                    localization::get(&translate, "warning.notgenerated"),
                    localization::get(&translate, "info.uploadgotmedia")
                ));
                upload_attachments(
                    settings.scale,
                    &translate,
                    upload_image_possible,
                    record_audio_possible,
                    recording_audio_possible,
                    upload_file_possible,
                    &images_to_upload,
                    &audios_to_upload,
                    &files_to_upload,
                );
            } else if settings.with_image
                && settings.send_image_possibility > 0
                && settings.upload_image_when_answer_is_none
            {
                log::warn(format!(
                    "{},{}",
                    localization::get(&translate, "warning.notgenerated"),
                    localization::get(&translate, "info.uploadimage")
                ));
                upload_image_without_send(upload_image_possible);
                send::send_message();
                sleep::ms(4000);
                upload::escape();
                log::print(localization::get(&translate, "info.quitconversation"));
            } else {
                log::error(format!(
                    "{}，{}",
                    localization::get(&translate, "warning.notgenerated"),
                    localization::get(&translate, "info.quitconversation")
                ));
            }

            chat_actions::exit_chat(settings, &layout);
            continue;
        }

        spinner::stop();
        sleep::ms(100);
        gui_operation::click_center(comment_section);
        gui_operation::send_text(&answer_string, comment_section, settings.max_output);

        upload_attachments(
            settings.scale,
            &translate,
            upload_image_possible,
            record_audio_possible,
            recording_audio_possible,
            upload_file_possible,
            &images_to_upload,
            &audios_to_upload,
            &files_to_upload,
        );
        sleep::ms(1000);
        let possibility = rand::random_range(0..100);
        // log::print(format!("概率:{possibility}"));
        if settings.with_image && possibility < settings.send_image_possibility {
            log::print(localization::get(&translate, "info.uploadimage"));
            upload_image_without_send(upload_image_possible);
            upload::escape();
        }

        sleep::ms(4000);
        log::print(localization::get(&translate, "info.sentmessage"));
        send::send_message();
        sleep::ms(4000);
        log::print(localization::get(&translate, "info.quitconversation"));

        gui_operation::clear_input_section();
        chat_actions::exit_chat(settings, &layout);
    }

    log::set_color(Color::Red);
    log::print("\n");
    log::print(localization::get(&translate, "info.quit"));
    log::reset();

    AUTO_FOCUS_SHOULD_RUN.store(false, Ordering::Relaxed);
    let _ = auto_focus_thread.join();
}

/// 在系统提示词结尾追加当前聊天名称。
fn format_prompt_with_chat_name(system_prompt: &str, chat_name: &str) -> String {
    let trimmed = system_prompt.trim_end();
    if trimmed.is_empty() {
        format!("当前聊天名称：{chat_name}")
    } else {
        format!("{trimmed}\n当前聊天名称：{chat_name}")
    }
}

/// 把模型回复里带的附件逐个上传并发送
/// 依次上传一轮回复带的所有附件：图片 → 文件 → 音频。
#[allow(clippy::too_many_arguments)]
pub(crate) fn upload_attachments(
    scale: f32,
    translate: &serde_json::Value,
    upload_image_possible: RectI,
    record_audio_possible: RectI,
    recording_audio_possible: RectI,
    upload_file_possible: RectI,
    images: &[String],
    audios: &[String],
    files: &[String],
) {
    log::debug(format!("images:{:?}", images));
    log::debug(format!("audios:{:?}", audios));
    log::debug(format!("files:{:?}", files));
    //图片
    for path in images {
        log::print(localization::get(translate, "info.uploadgotmedia"));
        upload::upload_selected_images(upload_image_possible, path);
        upload::escape();
        sleep::ms(500);
        //图片额外需要发送一次消息
        send::send_message();
        sleep::ms(500);
    }

    // 文件（点“文件”按钮后由 uploadFile.dll 的 uploadSelectedFiles 填路径）
    if !files.is_empty() {
        log::print(localization::get(translate, "info.uploadgotfile"));
        if !upload::upload_files(files, upload_file_possible) {
            log::warn(localization::get(translate, "error.uploadfile.failed"));
        }
        sleep::ms(500);
    }
    //音频（需要先打开"立体声混音"，否则 QQ 录不到声音）
    if !audios.is_empty() {
        log::print(localization::get(translate, "info.uploadgotaudio"));
        if let Err(error) = upload_audios(
            scale,
            record_audio_possible,
            recording_audio_possible,
            audios,
        ) {
            log::warn(format!(
                "{}: {error}",
                localization::get(translate, "error.uploadaudio.failed")
            ));
        }
    }
    sleep::ms(500);
}

/// 把音频"录"进 QQ：点开录音界面 → 按住录音键逐个阻塞播放 wav → 退出录音界面。
///
/// 之前这里套了五层 `if let`，失败分支全是同一句"模板匹配失败 + 按 esc"；
/// 现在拆成两个小函数，错误往上抛，收尾只有一个地方做。
pub(crate) fn upload_audios(
    scale: f32,
    record_audio_possible: RectI,
    recording_audio_possible: RectI,
    audios: &[String],
) -> Result<(), String> {
    let settings = config::try_get();
    let use_tree = settings.is_some_and(|settings| settings.accessibility_tree);
    let direct_action = settings.is_some_and(|settings| settings.accessibility_direct_action);

    // 1. 点开“语音消息”界面。无障碍树模式优先找 Button name="语音消息"；
    //    找不到或失败时回退到 record.png 模板。
    let mut record_point = None;
    let mut clicked_via_tree = false;
    if use_tree {
        match accessibility::trigger_icon_button("语音消息", direct_action) {
            Ok(true) => clicked_via_tree = true,
            Ok(false) => log::debug("无障碍树里没有找到“语音消息”按钮，回退到模板匹配".to_string()),
            Err(error) => log::debug(format!(
                "无障碍树触发“语音消息”按钮失败，回退到模板匹配: {error}"
            )),
        }
    }
    if !clicked_via_tree {
        vision::screenshot(record_audio_possible);
        sleep::ms(500);
        let point = vision::find_template_point("./record.png", record_audio_possible, true)?;
        log::print(format!("({},{})", point.0, point.1));
        // record.png 是 14x18 的小图标，点它的左上角，不能加随机偏移。
        gui_operation::click_precise(point.0, point.1);
        record_point = Some(point);
    }
    sleep::ms(200);

    // 2. 界面里的“按住说话”按钮仍用 recording.png 模板定位。
    // 无障碍树里面找不到~
    let result = record_all_audios(scale, recording_audio_possible, audios);
    if result.is_ok() {
        // 正常路径：再点一次“语音消息”按钮退出，然后补一个 esc。
        if clicked_via_tree {
            match accessibility::trigger_icon_button("语音消息", direct_action) {
                Ok(true) => {}
                Ok(false) => {
                    log::debug("关闭语音界面时无障碍树里没有找到“语音消息”按钮".to_string())
                }
                Err(error) => log::debug(format!("再次触发“语音消息”按钮失败: {error}")),
            }
        } else if let Some((x, y)) = record_point {
            gui_operation::click_precise(x, y);
        }
        sleep::ms(200);
    }
    // 失败时界面可能停在半路，按 esc 兜底（正常路径也保留这个习惯）
    press_key("esc");
    result
}

/// [`upload_audios`] 里"已经在录音界面中"的那一步：找按住说话的按钮，逐个播完。
fn record_all_audios(
    scale: f32,
    recording_audio_possible: RectI,
    audios: &[String],
) -> Result<(), String> {
    vision::screenshot(recording_audio_possible);
    sleep::ms(500);

    // 这个模板不要求坐标非零：录音界面铺满整块区域，(0,0) 也可能真的是它
    let (press_x, press_y) =
        vision::find_template_point("./recording.png", recording_audio_possible, false)?;

    // 模板左上角点下去会偏，往右下挪 30 个逻辑像素才落在"按住说话"中间
    let press_x = (press_x as f32 + 30.0 * scale) as i32;
    let press_y = (press_y as f32 + 30.0 * scale) as i32;
    log::print(format!("({press_x},{press_y})"));

    for path in audios {
        // 按住录音键 -> 阻塞播放（播完才松手）-> 松手
        gui_operation::mouse_down(press_x, press_y);
        sleep::ms(1000);
        let played = audio::play_blocking(path);
        gui_operation::mouse_up(press_x, press_y);
        sleep::ms(200);

        if !played {
            return Err(format!("播放失败: {path}"));
        }
    }
    Ok(())
}
mod send;

/// 从 exe 目录下的 `Images` 里挑一张图上传。
fn upload_image_without_send(upload_image_possible: RectI) {
    let translate = localization::load();
    let image_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|dir| dir.join("Images")))
        .unwrap_or_else(|| PathBuf::from("Images"));
    // log::debug(format!("image dir:{}",image_dir.));
    let files: Vec<PathBuf> = if image_dir.exists() {
        fs::read_dir(&image_dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .collect()
            })
            .unwrap_or_default()
    } else {
        log::error(localization::get(&translate, "error.imagefoldernotfound"));
        Vec::new()
    };

    let mut contains_image = false;
    for file in &files {
        log::print(file.display().to_string());
        let extension = file
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        if ["jpg", "jpeg", "png", "gif"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
        {
            contains_image = true;
            log::print(format!("Image:{}", file.display()));
            break;
        }
    }

    if contains_image {
        upload::upload_random_image(upload_image_possible);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_appends_chat_name_at_end() {
        assert_eq!(
            format_prompt_with_chat_name("你是一个助手", "测试群"),
            "你是一个助手\n当前聊天名称：测试群"
        );
        // 原提示词末尾的空行先去掉，再接“当前聊天名称”。
        assert_eq!(
            format_prompt_with_chat_name("你是一个助手\n\n", "测试群"),
            "你是一个助手\n当前聊天名称：测试群"
        );
        assert_eq!(
            format_prompt_with_chat_name("", "测试群"),
            "当前聊天名称：测试群"
        );
    }

    #[test]
    fn fast_contents_keep_only_visible_text_messages() {
        let message =
            |sender: &str, text: &str, own: bool, offscreen: bool| accessibility::TreeMessage {
                id: String::new(),
                sender: sender.to_string(),
                text: text.to_string(),
                time: "12:00".to_string(),
                own_by_myself: own,
                offscreen,
            };
        let contents = chat_actions::build_fast_chat_contents(
            vec![
                message("Alice", "快速模式可见消息XYZ", false, false),
                message("Bob", "旧消息", false, true),
                message("", "我自己发的", true, false),
                message("Carol", "", false, false),
            ],
            "我",
        );
        assert_eq!(contents.len(), 2);
        assert_eq!(contents[0].username, "Alice");
        assert_eq!(contents[0].text, "快速模式可见消息XYZ");
        assert!(!contents[0].own_by_myself);
        assert_eq!(contents[1].username, "我");
        assert_eq!(contents[1].text, "我自己发的");
        assert!(contents[1].own_by_myself);
    }
}
