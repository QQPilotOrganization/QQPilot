//! 附件上传（对应 C# 的 `upload.cs` + `Upload2.cs`）。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use crate::gui_operation;
use crate::localization;
use crate::log;
use crate::native;
use crate::positions::RectI;
use crate::vision;

const DIALOG_WAIT_MS: i32 = 5000;

/// 对应 `Upload.upload()`：从 `./Images` 随机挑一张图上传。
pub fn upload() -> i32 {
    native::upload_file().upload()
}

fn resolve_template(template_file: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(template_file));
        }
    }
    candidates.push(PathBuf::from(template_file));

    candidates.into_iter().find(|p| p.is_file())
}

fn png_size(path: &Path) -> Option<(u32, u32)> {
    let data = std::fs::read(path).ok()?;
    if data.len() < 24 || &data[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let width = u32::from_be_bytes(data[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(data[20..24].try_into().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

/// 点击“文件”图标打开文件选择对话框。
///
/// 无障碍树模式优先用树里的 `Button name="文件"`；找不到或触发失败时回退到
/// `file.png` 模板匹配。返回是否成功点击到按钮。
fn click_file_button(upload_file_possible: RectI) -> bool {
    let settings = crate::config::try_get();
    let use_tree = settings.is_some_and(|settings| settings.accessibility_tree);
    let direct_action = settings.is_some_and(|settings| settings.accessibility_direct_action);
    if use_tree {
        match crate::accessibility::trigger_icon_button("文件", direct_action) {
            Ok(true) => return true,
            Ok(false) => log::debug("无障碍树里没有找到“文件”按钮，回退到模板匹配".to_string()),
            Err(error) => log::debug(format!(
                "无障碍树触发“文件”按钮失败，回退到模板匹配: {error}"
            )),
        }
    }

    let Some(template) = resolve_template("file.png") else {
        log::error("找不到模板 file.png".to_string());
        return false;
    };
    let Some((width, height)) = png_size(&template) else {
        log::error(format!("模板不是有效的 PNG: {}", template.display()));
        return false;
    };
    if !vision::screenshot(upload_file_possible) {
        log::error("文件按钮区域截图失败".to_string());
        return false;
    }
    let template_path = template.to_string_lossy().into_owned();
    let points = match vision::find_templates(vision::SCREENSHOT_FILE, &template_path, 30, 1) {
        Ok(points) => points,
        Err(error) => {
            log::error(format!("模板匹配失败: {error}"));
            return false;
        }
    };
    let Some(&(x, y)) = points.first() else {
        log::error("截图里没找到 file.png".to_string());
        return false;
    };
    let scale = crate::config::try_get()
        .map(|settings| settings.scale)
        .unwrap_or(1.0);
    let click_x = upload_file_possible.0 + x as i32 + (width as f32 * scale / 2.0).round() as i32;
    let click_y = upload_file_possible.1 + y as i32 + (height as f32 * scale / 2.0).round() as i32;
    gui_operation::click_precise(click_x, click_y);
    true
}

/// 通过 `uploadFile.dll` 的 `uploadSelectedFiles` 上传一批文件并发送。
///
/// 点开“文件”按钮后用 DLL 的 `waitForDialog` 等“请选择”对话框出现，
/// 调用 `uploadSelectedFiles` 后再等它关闭，最后发送。
pub fn upload_files(files: &[String], upload_file_possible: RectI) -> bool {
    if files.is_empty() {
        return true;
    }

    let absolute_files: Vec<String> = files
        .iter()
        .map(|file| {
            std::path::absolute(Path::new(file))
                .unwrap_or_else(|_| PathBuf::from(file))
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    for file in &absolute_files {
        if !Path::new(file).is_file() {
            log::error(format!("要上传的文件不存在: {file}"));
            return false;
        }
    }

    if !click_file_button(upload_file_possible) {
        return false;
    }

    let upload_file = native::upload_file();
    if !upload_file.wait_for_dialog(true, DIALOG_WAIT_MS) {
        log::error("未检测到文件上传对话框（标题包含“请选择”）".to_string());
        upload_file.escape();
        return false;
    }
    thread::sleep(Duration::from_millis(1000));

    let code = upload_file.upload_selected_files(&absolute_files);
    if code != 0 {
        log::error(format!("uploadSelectedFiles 返回 {code}"));
        upload_file.escape();
        return false;
    }
    if !upload_file.wait_for_dialog(false, DIALOG_WAIT_MS) {
        log::error("文件上传对话框未关闭".to_string());
        upload_file.escape();
        return false;
    }
    thread::sleep(Duration::from_millis(1000));
    crate::send::send_message();
    true
}

/// 点击输入区的“图片”图标打开图片选择对话框。
///
/// 无障碍树模式优先用树里的 `Button name="图片"`；找不到或失败时沿用原来的
/// `uploadImage.png` 模板匹配，模板也找不到时退回 `uploadImage2.exe` + Ctrl+V。
/// 返回 `true` 表示成功点了按钮；返回 `false` 表示走了旧的 `uploadImage2.exe` 路径。
fn click_image_button(upload_image_possible: RectI) -> bool {
    vision::screenshot(upload_image_possible);
    thread::sleep(Duration::from_millis(2000));

    let settings = crate::config::try_get();
    let use_tree = settings.is_some_and(|settings| settings.accessibility_tree);
    let direct_action = settings.is_some_and(|settings| settings.accessibility_direct_action);
    if use_tree {
        match crate::accessibility::trigger_icon_button("图片", direct_action) {
            Ok(true) => return true,
            Ok(false) => log::debug("无障碍树里没有找到“图片”按钮，回退到模板匹配".to_string()),
            Err(error) => log::debug(format!(
                "无障碍树触发“图片”按钮失败，回退到模板匹配: {error}"
            )),
        }
    }

    let translate = localization::load();
    let failure = localization::get(&translate, "error.matchtemplate.failed");
    let found =
        vision::find_templates(vision::SCREENSHOT_FILE, "uploadImage.png", 30, 1).expect(&failure);
    if found.is_empty() {
        log::print(failure);
        let _ = Command::new("uploadImage2.exe").status();
        thread::sleep(Duration::from_millis(200));
        gui_operation::hot_key("ctrl", "v");
        false
    } else {
        let (x, y) = found[0];
        // uploadImage.png 是 18x16 的小图标，模板点在图标的左上角，不能加随机偏移。
        gui_operation::click_precise(
            (x + upload_image_possible.0 as u32) as i32,
            (y + upload_image_possible.1 as u32) as i32,
        );
        true
    }
}

/// 对应 `Upload.escape()`：关掉"请选择"对话框。
pub fn escape() {
    native::upload_file().escape();
}

/// 上传随机图片：先点“图片”按钮，再让 DLL 从 `./Images` 里随机挑一张。
pub fn upload_random_image(upload_image_possible_actual_size: RectI) {
    let clicked = click_image_button(upload_image_possible_actual_size);
    thread::sleep(Duration::from_millis(4000));
    if clicked {
        upload();
    }
    thread::sleep(Duration::from_millis(4000));
}

/// 上传指定图片。
pub fn upload_selected_images(upload_image_possible_actual_size: RectI, file: &str) {
    let file = std::path::absolute(Path::new(file))
        .unwrap_or_else(|_| PathBuf::from(file))
        .to_string_lossy()
        .into_owned();
    let clicked = click_image_button(upload_image_possible_actual_size);
    thread::sleep(Duration::from_millis(4000));
    if clicked {
        native::upload_file().upload_selected_image(&file);
    }
    thread::sleep(Duration::from_millis(4000));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 空列表不该去点 QQ 窗口。
    #[test]
    fn empty_file_list_is_a_noop() {
        assert!(upload_files(&[], (0, 0, 0, 0)));
    }

    /// 文件不存在时必须在点击“文件”按钮之前就退出。
    #[test]
    fn missing_file_is_rejected_before_clicking() {
        let missing = std::env::temp_dir().join("qqpilot-missing-upload-file.txt");
        let _ = std::fs::remove_file(&missing);
        assert!(!upload_files(
            &[missing.to_string_lossy().into_owned()],
            (0, 0, 0, 0)
        ));
    }
}
