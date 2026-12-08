//! 检查 GitHub 上有没有比当前版本更新的 release。
//!
//! 只做"查 + 打印提示"，不自动下载。主循环空闲时调用 [`spawn_check`]，
//! 真正的 HTTP 请求在后台线程里跑，避免把自动化卡住。
//!
//! 接口返回的 JSON 里我们只用这几个字段（其余忽略）：
//! ```json
//! {
//!   "name": "1.5.20",
//!   "tag_name": "1.5.20r",
//!   "html_url": "https://github.com/QQPilotOrganization/QQPilot/releases/tag/1.5.20r",
//!   "body": "更新说明……",
//!   "assets": [
//!     { "name": "1.5.20.x64.7z",   "browser_download_url": "…" },
//!     { "name": "1.5.20.ARM64.7z", "browser_download_url": "…" }
//!   ]
//! }
//! ```

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

use crate::localization;
use crate::log;
use crate::log::Color;

/// GitHub 上"最新 release"的接口。
const RELEASE_API: &str =
    "https://api.github.com/repos/QQPilotOrganization/QQPilot/releases/latest";

/// 当前版本：直接用 Cargo.toml 里的版本号（`config.ini` 的 `version` 只是给人看的）。
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 空闲多久（秒）检查一次更新。
pub const IDLE_CHECK_SECS: u64 = 7200;

/// 启动后第一次检查的等待时间（秒）。只看空闲累计，所以程序刚起来不会立刻发请求。
pub const FIRST_CHECK_SECS: u64 = 300;

/// 检查更新的超时。和模型请求的 `remote_server_timeout` 分开：
/// 这里只是问一下 GitHub，不该跟着模型配置拖几分钟。
const TIMEOUT_SECS: u64 = 15;

/// 更新说明最多打印多少行 / 每行多少字符，防止把控制台刷爆。
const MAX_BODY_LINES: usize = 40;
const MAX_BODY_LINE_CHARS: usize = 200;

static CHECK_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static HAS_UPDATE: AtomicBool = AtomicBool::new(false);

/// 解析出来的一次 release（只留提示要用的字段）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// 版本号（优先用 `name`，没有再用 `tag_name`）。
    pub version: String,
    /// 发布页地址。
    pub html_url: String,
    /// 更新说明。
    pub body: String,
    /// 当前架构对应的下载地址；没找到就是 `None`。
    pub asset_url: Option<String>,
}

/// 当前 CPU 架构在 release 资源名里的关键字。
fn arch_keyword() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "ARM64",
        other => other,
    }
}

/// 在 asset 列表里挑名字含 `keyword` 的那一个的下载地址。
fn pick_asset<'a>(assets: &'a [Value], keyword: &str) -> Option<&'a str> {
    let keyword = keyword.to_ascii_lowercase();
    assets
        .iter()
        .filter_map(|asset| {
            let name = asset.get("name")?.as_str()?;
            let url = asset.get("browser_download_url")?.as_str()?;
            Some((name, url))
        })
        .find(|(name, _)| name.to_ascii_lowercase().contains(&keyword))
        .map(|(_, url)| url)
}

/// 把版本号拆成数字段：`1.5.20r` → `[1, 5, 20]`，`v1.6` → `[1, 6]`。
///
/// 每段只取开头的数字，尾缀（`r` / `-beta`）直接忽略；解析不出来的段跳过。
fn version_parts(version: &str) -> Vec<u64> {
    let trimmed = version.trim().trim_start_matches(['v', 'V']);
    trimmed
        .split(['.', '_', '-', '+'])
        .filter_map(|piece| {
            let digits: String = piece.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.is_empty() {
                return None; // "r" 之类纯尾缀
            }
            digits.parse::<u64>().ok()
        })
        .collect()
}

/// `remote` 是否比 `local` 新。任一侧解析不出数字时一律当作"没有更新"。
pub fn is_newer(remote: &str, local: &str) -> bool {
    let remote = version_parts(remote);
    let local = version_parts(local);
    if remote.is_empty() || local.is_empty() {
        return false;
    }
    for index in 0..remote.len().max(local.len()) {
        let r = remote.get(index).copied().unwrap_or(0);
        let l = local.get(index).copied().unwrap_or(0);
        if r != l {
            return r > l;
        }
    }
    false
}

/// 解析接口返回的 JSON；缺版本号时返回 `None`。
pub fn parse_release(body: &str) -> Option<Release> {
    let document: Value = serde_json::from_str(body).ok()?;

    let text = |key: &str| {
        document
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };

    let mut version = text("name");
    if version.trim().is_empty() {
        version = text("tag_name");
    }
    if version.trim().is_empty() {
        return None;
    }

    let assets = document
        .get("assets")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();

    Some(Release {
        version: version.trim().to_string(),
        html_url: text("html_url"),
        body: text("body"),
        asset_url: pick_asset(assets, arch_keyword()).map(str::to_string),
    })
}

/// 真正发一次请求：有新版本返回它（并打印提示），无更新或失败返回 `None`。
pub fn check() -> Option<Release> {
    let translate = localization::load();
    let t = |key: &str| localization::get(&translate, key);

    let client = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(TIMEOUT_SECS))
        // GitHub API 必须带 User-Agent，否则直接 403。
        // .user_agent(concat!("QQPilot/", env!("CARGO_PKG_VERSION")))
        // .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36 Edg/158.0.0.0")
        .user_agent("curl/8.14.1")
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            log::debug(format!("{}{error}", t("warning.update.failed")));
            return None;
        }
    };

    let response = match client.get(RELEASE_API).send() {
        Ok(response) => response,
        Err(error) => {
            log::debug(format!("{}{error}", t("warning.update.failed")));
            return None;
        }
    };
    if !response.status().is_success() {
        log::debug(format!(
            "{}{}",
            t("warning.update.failed"),
            response.status()
        ));
        return None;
    }

    let body = match response.text() {
        Ok(body) => body,
        Err(error) => {
            log::debug(format!("{}{error}", t("warning.update.failed")));
            return None;
        }
    };
    let Some(release) = parse_release(&body) else {
        log::debug(format!(
            "{}{}",
            t("warning.update.failed"),
            t("error.update.parse")
        ));
        return None;
    };

    if !is_newer(&release.version, CURRENT_VERSION) {
        log::debug(format!("{}{CURRENT_VERSION}", t("info.update.latest")));
        return None;
    }

    log::set_color(Color::Green);
    log::print(format!("{}{}", t("info.update.found"), release.version));
    log::print(format!("{}{CURRENT_VERSION}", t("info.update.current")));
    if !release.html_url.is_empty() {
        log::print(format!("{}{}", t("info.update.url"), release.html_url));
    }
    match &release.asset_url {
        Some(url) => log::print(format!("{}{}", t("info.update.download"), url)),
        None => log::print(t("info.update.noasset")),
    }
    if !release.body.trim().is_empty() {
        log::print(t("info.update.notes"));
        for line in release.body.lines().take(MAX_BODY_LINES) {
            let line: String = line.chars().take(MAX_BODY_LINE_CHARS).collect();
            log::print(format!("  {}", line.trim_end()));
        }
    }
    log::reset();

    Some(release)
}

/// 后台检查一次；已经在检查时直接返回，不重复发请求。
pub fn spawn_check() {
    if CHECK_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let found = check().is_some();
        HAS_UPDATE.store(found, Ordering::SeqCst);
        CHECK_IN_FLIGHT.store(false, Ordering::SeqCst);
    });
}

/// 是否已经发现过新版本（发现后主循环就不再重复检查）。
pub fn has_update() -> bool {
    HAS_UPDATE.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_numerically() {
        assert!(!is_newer("1.5.20", "1.5.21"));
        assert!(is_newer("1.5.22", "1.5.21"));
        assert!(is_newer("1.6", "1.5.21"));
        assert!(is_newer("2.0.0", "1.9.9"));
        assert!(!is_newer("1.5.21", "1.5.21"));
        // 尾缀 / v 前缀 / 位数不同都要能比
        assert!(!is_newer("1.5.20r", "1.5.21"));
        assert!(is_newer("v1.5.21.1", "1.5.21"));
        assert!(is_newer("1.5.21-beta", "1.5.20"));
        // 解析不出数字时当作"没有更新"
        assert!(!is_newer("latest", "1.5.21"));
        assert!(!is_newer("1.5.22", "latest"));
    }

    #[test]
    fn parses_release_fields() {
        let body = r#"{
            "name": "1.5.20",
            "tag_name": "1.5.20r",
            "html_url": "https://github.com/QQPilotOrganization/QQPilot/releases/tag/1.5.20r",
            "body": "修复若干问题",
            "assets": [
                {"name": "1.5.20.x64.7z", "browser_download_url": "https://example.com/x64.7z"},
                {"name": "1.5.20.ARM64.7z", "browser_download_url": "https://example.com/arm64.7z"}
            ]
        }"#;
        let release = parse_release(body).expect("应该能解析");
        assert_eq!(release.version, "1.5.20");
        assert_eq!(release.body, "修复若干问题");
        assert!(release.html_url.ends_with("1.5.20r"));

        let assets = serde_json::from_str::<Value>(body).unwrap();
        let assets = assets.get("assets").unwrap().as_array().unwrap();
        assert_eq!(
            pick_asset(assets, "x64"),
            Some("https://example.com/x64.7z")
        );
        assert_eq!(
            pick_asset(assets, "arm64"),
            Some("https://example.com/arm64.7z")
        );
        assert_eq!(pick_asset(assets, "mips"), None);
    }

    #[test]
    fn release_without_version_is_rejected() {
        assert!(parse_release(r#"{"html_url": "x"}"#).is_none());
        assert!(parse_release("not json").is_none());
    }

    /// 真机联调用：`cargo test update::tests::live_check -- --ignored --nocapture`
    #[test]
    #[ignore = "会真的请求 GitHub API"]
    fn live_check() {
        let release = check();
        println!("{release:?}");
    }
}
