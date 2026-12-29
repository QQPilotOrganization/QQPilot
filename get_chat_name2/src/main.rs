use std::{path::Path, vec};

use image::DynamicImage;
mod completion;

use win_screenshot::prelude::*;
mod config;
pub mod rapidocr;
mod umiocr;
const CHAT_NAME_BBOX_POSSIBLE_SIZE: (u32, u32, u32, u32) = (237, 46, 534, 40);
const DEFAULT_SIZE: (u32, u32) = (1280, 720);
/// 截下来的图默认存到这里（和 ScreenCapture.dll 用的是同一个名字）。
const DEFAULT_CROP: &str = "cropped.jpg";
/// 默认的配置文件。
const DEFAULT_CONFIG: &str = "config.ini";

/// 自身更多设置的配置文件
const DEFAULT_CONFIG_SELF: &str = "getChatName.ini";
use base64::engine::general_purpose::STANDARD;
use image::ImageFormat;
use std::io::Cursor;

fn to_data_url(img: &DynamicImage, format: ImageFormat) -> image::ImageResult<String> {
    let mime = match format {
        ImageFormat::Png => "image/png",
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::WebP => "image/webp",
        ImageFormat::Gif => "image/gif",
        _ => "application/octet-stream",
    };
    let b64 = dynamic_image_to_base64(img, format)?;
    Ok(format!("data:{};base64,{}", mime, b64))
}

/// 将 DynamicImage 编码为 base64 字符串（不含 data URL 前缀）
fn dynamic_image_to_base64(img: &DynamicImage, format: ImageFormat) -> image::ImageResult<String> {
    let mut buf = Vec::new();
    // write_to 需要 Write + Seek，所以用 Cursor 包一下 Vec
    img.write_to(&mut Cursor::new(&mut buf), format)?;
    Ok(base64::Engine::encode(&STANDARD, &buf))
}

const fn to_relative_rect(rect: (u32, u32, u32, u32), size: (u32, u32)) -> (f64, f64, f64, f64) {
    (
        rect.0 as f64 / size.0 as f64,
        rect.1 as f64 / size.1 as f64,
        rect.2 as f64 / size.0 as f64,
        rect.3 as f64 / size.1 as f64,
    )
}
fn chat_name_region(config: &config::Config) -> (i32, i32, i32, i32) {
    let (width, height) = config.pixel_size();
    let (x1, y1, x2, y2) = CHAT_NAME_BBOX_RELATIVE_SIZE;
    let round = |value: f64| value.round() as i32;
    //xywh
    let temp: (i32, i32, i32, i32) = (
        round(x1 * width),
        round(y1 * height),
        round((x2) * width),
        round((y2) * height),
    );
    temp
}
const CHAT_NAME_BBOX_RELATIVE_SIZE: (f64, f64, f64, f64) =
    to_relative_rect(CHAT_NAME_BBOX_POSSIBLE_SIZE, DEFAULT_SIZE);

fn main() {
    let mut args = std::env::args().skip(1);
    let mut filename: Option<String> = None;
    while let Some(arg) = args.next() {
        let mut value = || -> Option<String> { args.next() };
        if arg == "-h" || arg == "--help" {
            println!(
                "         选项:\n\
         \x20 -h, --help            显示帮助\n\
        \x20 -o, --output <文件>    输出到文件"
            );
            return;
        }
        if arg == "-o" || arg == "--output" {
            filename = Some(value().expect("未输入输出文件名称"));
        }
    }

    if !std::fs::exists(DEFAULT_CONFIG_SELF).unwrap_or(false) {
        // std::fs::write(DEFAULT_CONFIG_SELF, )
        println!("不存在配置文件，自动生成。");
        config::ConfigOCR::default()
            .to_ini(DEFAULT_CONFIG_SELF)
            .expect("写入文件失败");
        return;
    }

    let buffer = capture_display().unwrap();
    let image = image::RgbaImage::from_raw(buffer.width, buffer.height, buffer.pixels)
        .expect("failed to convert.");
    let config_section = config::Config::load(Path::new(DEFAULT_CONFIG));
    let config_self = config::ConfigOCR::load(Path::new(if !cfg!(debug_assertions) {
        DEFAULT_CONFIG_SELF
    } else {
        "getChatName2_Dbg.ini"
    }));
    let crop_area = chat_name_region(&config_section);
    if cfg!(debug_assertions) {
        eprintln!(
            "{}~{}~{}",
            config_section.width, config_section.height, config_section.scale
        );
        eprintln!("api={} server={}", config_self.api, config_self.server_url);
        if config_self.api == config::ApiProtocol::ChatCompletion {
            eprintln!("model={}~key=sk-**********", config_self.model_name);
        }
        if let Some(language) = &config_self.ocr_language {
            eprintln!("ocr.language={language}");
        }
        eprintln!("crop:{:?}", crop_area);
    }
    let dyn_image = DynamicImage::ImageRgba8(image);
    let cropped_image: DynamicImage = dyn_image.crop_imm(
        crop_area.0 as u32,
        crop_area.1 as u32,
        crop_area.2 as u32,
        crop_area.3 as u32,
    );
    if cfg!(debug_assertions) {
        cropped_image
            .save_with_format(DEFAULT_CROP, ImageFormat::Jpeg)
            .unwrap();
    }

    let agent = build_agent();
    let ocr_result=match config_self.api {
        config::ApiProtocol::ChatCompletion => {
            recognize_with_chat_completion(&config_self, &cropped_image, &agent)
        }
        config::ApiProtocol::UmiOcr => recognize_with_umi_ocr(&config_self, &cropped_image, &agent),
        config::ApiProtocol::Dll => recognize_with_rapid_ocr(&config_self, &cropped_image),
    };
    if let Some(filename2)=filename && let Some(ocr_text)=ocr_result
    {
        std::fs::write(filename2, ocr_text).expect("写入文件失败");
    }
}

/// 发请求用的 agent。
///
/// TLS 用系统自带的（Windows 上就是 SChannel），不用 rustls/ring：
/// ring 要 clang 才能编译，这个项目不想被一个 C 工具链卡住。
///
/// 两个都必须在 Agent 上显式指定：
///   * provider 默认还是 Rustls，不改的话 https 会 panic（"feature is not enabled: rustls"）；
///   * root_certs 默认是 WebPki（只用 Mozilla 内置根），对 native-tls 会
///     "unable to find any user-specified roots"，改成 PlatformVerifier 用系统根证书。
fn build_agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .http_status_as_error(false) // 4xx/5xx 也当成正常响应，才能读到错误 body
        .tls_config(tls)
        .build()
        .into()
}

/// `api = cc`：把截图丢给多模态模型，让它读出群名。
fn recognize_with_chat_completion(
    config: &config::ConfigOCR,
    cropped_image: &DynamicImage,
    agent: &ureq::Agent,
) -> Option<String> {
    if config.model_name.trim().is_empty() {
        panic!("api=cc 时必须配置 modelName。");
    }
    if config.server_url.trim().is_empty() {
        panic!("api=cc 时必须配置 serverUrl。");
    }
    let base64image = to_data_url(cropped_image, ImageFormat::Jpeg).expect("转换Base64失败");

    let message = completion::ChatRequest {
        model: config.model_name.clone(),
        messages: vec![completion::Message {
            role: String::from("user"),
            content: vec![
                completion::Content::ImageUrl {
                    image_url: completion::ImageUrl {
                        url: base64image.clone(),
                    },
                },
                completion::Content::Text {
                    text: String::from("OCR:"),
                },
            ],
        }],
    };
    let message_json = serde_json::to_string(&message).unwrap_or_else(|err| panic!("{err}"));
    if cfg!(debug_assertions) {
        eprintln!("{message_json}");
    }
    let mut resp = agent
        .post(&config.server_url)
        .header("Authorization", &format!("Bearer {}", config.api_key))
        .header("Content-Type", "application/json")
        .send_json(&message)
        .expect("请求发送失败");
    let status = resp.status();
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    if !status.is_success() {
        panic!(
            "HTTP {} {}\n请求地址: {}\n响应: {}",
            status.as_u16(),
            status.canonical_reason().unwrap_or(""),
            config.server_url,
            body
        );
    }
    match serde_json::from_str::<completion::ChatResponse>(&body) {
        Ok(parsed) => {
            let res = parsed.choices[0].message.content.clone();
            println!("{res}");
            return Some(res);
        }
        Err(_) => {
            eprintln!("{body}");
            return None;
        }
    }
}

/// `api = umiocr`：把截图丢给本机 Umi-OCR（1224 / 1225 两个实例协议相同）。
///
/// 没有识别到文字时只在 stderr 提示，stdout 不输出内容，免得调用方把
/// 空行当成群名。
fn recognize_with_umi_ocr(
    config: &config::ConfigOCR,
    cropped_image: &DynamicImage,
    agent: &ureq::Agent,
) -> Option<String> {
    if config.server_url.trim().is_empty() {
        panic!("api=umiocr 时必须配置 serverUrl（如 http://localhost:1224）。");
    }
    let base64image =
        dynamic_image_to_base64(cropped_image, ImageFormat::Jpeg).expect("转换Base64失败");
    let result = umiocr::recognize(
        agent,
        &config.server_url,
        &base64image,
        config.ocr_language.as_deref(),
    );
    match result {
        Ok(Some(text)) => {
            let text = text.trim();
            if text.is_empty() {
                eprintln!("Umi-OCR: 图片里没有文字。");
                return None;
            } else {
                println!("{text}");
                return Some(text.to_string());
            }
        }
        Ok(None) => {
            eprintln!("Umi-OCR: 图片里没有文字。");
            return None;
        }
        Err(err) => panic!("{err}"),
    }
}
/// `api = dll`：用本机的 `RapidOCR-json.dll` 离线识别（实现在 `rapidocr` 模块）。
fn recognize_with_rapid_ocr(
    config: &config::ConfigOCR,
    cropped_image: &DynamicImage,
) -> Option<String> {
    let models = config
        .config_ocr_dll
        .as_ref()
        .expect("api=dll 时没有读到 [dll] 段的模型配置");
    match rapidocr::recognize(models, cropped_image) {
        Ok(Some(text)) => {
            let text = text.trim();
            if text.is_empty() {
                eprintln!("RapidOCR: 图片里没有文字。");
                return None;
            } else {
                println!("{text}");
                return Some(text.to_string());
            }
        }
        Ok(None) => {
            eprintln!("RapidOCR: 图片里没有文字。");
            return None;
        }
        Err(err) => panic!("{err}"),
    }
}
