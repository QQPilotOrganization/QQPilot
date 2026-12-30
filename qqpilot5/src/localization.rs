use serde_json::Value::{self};
type Translation = Value;

use crate::log;

/// 支持的语言。**第一项是兜底语言**，任何找不到的文案都从这里取。
pub(crate) const LOCALES: [&str; 2] = ["zh-CN", "en-US"];
const FALLBACK_LOCALE: &str = "zh-CN";

/// 当前系统语言对应的翻译。
///
/// 系统语言不在 [`LOCALES`] 里时返回兜底语言，所以调用方拿到的永远是受支持的 key。
pub(crate) fn locale() -> &'static str {
    let current = current_locale::current_locale().unwrap_or_default();
    LOCALES
        .iter()
        .copied()
        .find(|name| name.eq_ignore_ascii_case(&current))
        .unwrap_or(FALLBACK_LOCALE)
}

/// 读某个语言的翻译文件。
///
/// 文件缺失、内容为空、或者顶层不是对象，都返回 `None` —— 这样"建了个空文件占位"
/// 也会正确地回退到兜底语言，而不是让整份界面变成 `X<key>`。
fn read_locale(name: &str) -> Option<Translation> {
    let data = std::fs::read_to_string(format!("{name}.json")).ok()?;
    match serde_json::from_str::<Translation>(&data) {
        Ok(Value::Object(map)) if !map.is_empty() => Some(Value::Object(map)),
        _ => None,
    }
}

/// 按 `当前语言 -> 兜底语言` 的顺序加载。
pub(crate) fn load() -> Translation {
    load_for(locale())
}

fn load_for(name: &str) -> Translation {
    read_locale(name)
        .or_else(|| read_locale(FALLBACK_LOCALE))
        .unwrap_or_else(|| serde_json::from_str(r#"{}"#).unwrap())
}

pub(crate) fn get(localization: &Translation, src: &str) -> String {
    if let Some(result) = localization.get(src)
        && let serde_json::Value::String(text) = result
    {
        return String::from(text);
    }
    log::error(format!("未发现{}的翻译。", src));
    String::from("X") + src
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 几个测试共用同一批 locale 文件，而 `fs::write` 会先截断再写，
    /// 并发跑就会读到写了一半的内容，所以用锁串起来。
    static FILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn lock() -> std::sync::MutexGuard<'static, ()> {
        FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 中文翻译表，也就是键集合的唯一来源。
    ///
    /// 新增文案时改这张表，再跑一次测试即可生成 `zh-CN.json`。
    /// 注意这里写死的目标是 `zh-CN.json`（兜底语言），不能跟着开发机的系统语言跑，
    /// 否则在英文机器上会把中文写进 `en-US.json`。
    ///
    /// 这是不带锁的裸版本：`Mutex` 不可重入，加锁交给 [`with_default_cfg`]
    /// 和下面那个 `default_cfg` 测试，这里再拿一次会死锁。
    ///
    /// 因此它**不是**测试用例：加了 `#[test]` 就会绕过锁并发截断 `zh-CN.json`，
    /// 让其它用例读到空文件或半截 JSON 而随机失败。
    ///
    /// 要重新生成 `zh-CN.json`，跑 `cargo test localization::tests::default_cfg`
    /// 就行（它拿着锁调这个函数），不必再临时加 `#[test]`。
    fn write_default_cfg() {
        let value: serde_json::Value = serde_json::from_str(
            r#"{
    "warning.dpi": "⚠️ 警告: DPI 感知设置失败（可能影响高分屏坐标精度）",
    "default.loading": "正在初始化",
    "default.loading.success": "初始化完成",
    "program.name": "QQPilot",
    "warning.minimum.bar": "请将消息栏拉到最小!",
    "warning.nevermovemouse": "运行时请勿移动鼠标!",
    "info.welcome": "欢迎您",
    "info.autofocus": "自动聚焦已开启",
    "info.autologin": "自动登录已开启",
    "info.login.try": "正在尝试登录",
    "info.quit": "退出程序",
    "info.searchingnewmessage": "正在寻找新消息",
    "info.found.reddot": "发现红点",
    "error.matchtemplate.failed": "使用模板匹配查找复制按钮失败",
    "warning.message.notextracted": "未提取到消息",
    "info.waitinganswer": "等待语言模型生成答案",
    "info.tokencount": "token使用总量",
    "warning.notgenerated": "答案未生成",
    "info.quitconversation": "退出会话",
    "info.uploadimage": "上传图片",
    "info.uploadgotmedia": "上传收到的媒体",
    "info.sentmessage": "发送消息",
    "info.sendmessage": "发消息->",
    "error.imagefoldernotfound": "未找到图片目录",
    "error.image.tinier": "大图尺寸小于模板图尺寸",
    "error.image.loadfailed": "无法加载大图",
    "error.template.loadfailed": "无法加载模板图",
    "error.unknown.code": "未知错误代码",
    "error.answer.missing": "响应中缺少答案字段",
    "info.elapsed": "用时",
    "info.token.usage": "Token 用量",
    "info.token.input": "输入",
    "info.token.output": "输出",
    "info.token.total": "总计",
    "info.image.found": "找到",
    "info.image.unit": "张图片",
    "info.image.dataurl": "图片 DataURL",
    "info.image.baselength": "Base64 长度",
    "info.image.saved": "图片已保存到",
    "info.audio.found": "找到",
    "info.audio.unit": "个音频",
    "info.audio.dataurl": "音频 DataURL",
    "info.audio.baselength": "Base64 长度",
    "info.file.found": "找到",
    "info.file.unit": "个文件",
    "info.file.dataurl": "文件 DataURL",
    "info.file.baselength": "Base64 长度",
    "info.file.saved": "文件已保存到",
    "info.saved": "已保存到",
    "info.remote.disabled": "对应的 remote_* 选项未启用，已跳过这类附件",
    "info.update.found": "发现新版本: ",
    "info.update.current": "当前版本: ",
    "info.update.url": "发布页: ",
    "info.update.download": "下载地址: ",
    "info.update.noasset": "没有找到适合当前架构的下载文件",
    "info.update.notes": "更新内容:",
    "info.update.latest": "已是最新版本: ",
    "warning.update.failed": "检查更新失败: ",
    "error.update.parse": "无法解析版本信息",
    "error.download.failed": "下载失败",
    "error.uploadfile.failed": "用 UploadFiles.exe 上传文件失败",
    "error.uploadaudio.failed": "上传音频失败",
    "info.uploadgotaudio": "上传收到的音频",
    "info.uploadgotfile": "上传收到的文件",    
    "warning.image.notfound": "没有找到图片",
    "warning.image.readfailed": "读取图片失败",
    "error.image.badformat": "图片数据格式不正确",
    "error.image.unknownmime": "无法识别图片 MIME 前缀",
    "error.base64.decode": "base64 解码失败",
    "error.file.writefailed": "写入失败",
    "error.http.client": "创建 HTTP 客户端失败",
    "error.builtin.uninitialized": "内置模型尚未初始化",
    "error.dataset.notfound": "找不到数据集文件",
    "error.dataset.parsefailed": "解析数据集失败",
    "error.dataset.badanswer": "数据集中的答案不是字符串",
    "error.dataset.empty": "数据集中没有问题",
    "chat.self.prefix": "[你]",
    "chat.noimage": "无",
    "chat.image.label": "图片：",
    "error.key.unknown": "未知键名",
    "error.key.modifier": "未知修饰键",
    "error.key.press": "未知按键",
    "error.clipboard.lock": "剪贴板状态锁已损坏",
    "error.clipboard.open": "打开剪贴板失败",
    "error.clipboard.write": "写入剪贴板失败",
    "error.config.readfailed": "读取配置失败",
    "warning.config.missingkey": "缺少配置项",
    "warning.config.badvalue": "配置值无法解析",
    "warning.config.usedefault": "使用默认值",
    "warning.config.badjson": "配置文件顶层不是 JSON 对象",
    "warning.config.parsefailed": "解析配置文件失败",
    "error.dll.notfound": "找不到动态库",
    "error.dll.loadfailed": "无法加载动态库",
    "error.dll.symbolmissing": "缺少导出函数",
    "info.waiting": "等待",
    "info.second": "秒",
    "info.spinner.done": "✅ 完成！用时",
    "error.lock.poisoned": "状态锁已损坏",
    "option.title": "设置",
    "option.save": "保存设置",
    "option.reset.token": "重置计数器",
    "option.extra.json": "请求的额外参数",
    "option.version": "版本",
    "option.user.name": "用户名",
    "option.user.name.hint": "用于判断是否是自身消息",
    "option.window.width": "窗口宽度",
    "option.window.height": "窗口高度",
    "option.token.count": "Token用量",
    "option.max.image.count": "解析图片数",
    "option.max.image.hint": "(本地模型解析>1张图片时速度极慢)",
    "option.model.name": "模型名称",
    "option.vision.model": "视觉模型",
    "option.api.key": "API Key",
    "option.server": "服务器",
    "option.force.ollama": "强制使用OllamaAPI",
    "option.scroll": "框选消息时长",
    "option.with.image": "上传图片",
    "option.auto.login": "自动点击登录",
    "option.auto.focusing": "持续将窗口置于最前",
    "option.send.image.possibility": "发送图片概率 (%)",
    "option.at.detect": "只检查 @",
    "option.sleep": "发送完消息后等待 (秒):",
    "option.timeout": "远程服务器超时 (秒):",
    "option.tab.times": "tab按下次数",
    "option.system.text": "提示文本",
    "option.server.builtin": "内置模型",
    "option.server.custom": "自定义",
    "option.server.websocket": "WebSocket",
    "option.mouse.smooth":"平滑鼠标移动",
    "option.random.offset": "随机点击偏移",
    "option.random.offset.max": "普通偏移(px)",
    "option.red.dot.offset": "红点偏移(px)",
    "error.config.read": "读取配置失败",
    "error.config.write": "写入配置失败",
    "error.token.reset": "重置计数器失败",
    "error.extra.json.open": "打开 extra.json 失败",
    "error.subprocess.launch": "启动子进程失败",
    "error.jobobjects.create": "创建 Job 对象失败",
    "error.jobobjects.limit": "设置 Job 对象限制失败",
    "error.jobobjects.subprocess.handle": "无法打开子进程句柄",
    "error.jobobjects.attach": "无法将子进程加入 Job 对象",
    "error.overlay.launch": "启动运行浮窗失败",
    "error.ui.init": "初始化界面失败",
    "error.ui.build": "构建界面失败",
    "option.warning.testconnect.consume": "向填写的服务器发送一次请求，会消耗token，是否继续？",
    "option.testconnect.success.title": "连接成功",
    "option.testconnect.failed.title": "连接失败",
    "option.testconnect.url": "地址",
    "option.testconnect.reply": "答复",
    "option.testconnect.timeout": "请求超时",
    "option.testconnect.notjson": "响应不是合法的 JSON（地址可能不是 API 根路径）",
    "option.run_connect_test":"连通性测试",
    "option.testconnect.testing": "测试中…",
    "option.max_output":"最大输出字数",
    "option.rest.schedule":"休息时间表",
    "option.rest.schedule.hint":"在设定时间内不工作,以本地时间小时为单位,用英文逗号分隔,例如:1,2,3,4,5;None为不启用",
    "info.rest.schedule":"处于休息时间表",
    "option.simulate.output.speed":"模拟输出速度",
    "option.tab.after.match.template.failed":"模板匹配失败后使用tab选择复制按钮",
    "option.hint.window.size": "设置QQ窗口的宽高",
    "option.hint.model": "例如 Qwen/Qwen3-8B",
    "option.hint.api.key": "sk-****",
    "option.hint.server": "https://example.com/v1",
    "option.hint.timeout": "等服务器响应的最长时间",
    "option.hint.system.text": "模型提示词",
    "option.remote.images": "下载远程图片",
    "option.remote.audios": "下载远程音频",
    "option.remote.files": "下载远程文件",
    "option.upload.image.when.answer.none": "回答为空时仍上传图片",
    "option.send.log": "把运行日志附带发送",
    "option.hallucination.guard": "解析LLM幻觉导致的结构化输出",
    "option.hint.remote": "模型把图片/音频/文件以链接给出时，是否上传", 
    "option.warning.testconnect.consume": "向填写的服务器发送一次请求，会消耗token，是否继续？",
    "option.testconnect.success.title": "连接成功",
    "option.testconnect.failed.title": "连接失败",
    "option.testconnect.builtin": "内置模型不联网，不需要测试连接。",
    "option.testconnect.url": "地址",
    "option.testconnect.reply": "答复",
    "option.testconnect.timeout": "请求超时",
    "option.testconnect.notjson": "响应不是合法的 JSON（地址可能不是 API 根路径）",
    "option.group.basic": "基本",
    "option.group.model": "模型与接口",
    "option.group.media": "图片与消息",
    "option.group.rhythm": "节奏与输出",
    "option.group.system": "提示文本",
    "option.group.plan": "运行计划",
    "option.group.auto": "自动化",
    "option.group.status": "状态",
    "option.group.other": "其他",
    "option.group.accessibility": "无障碍",
    "option.accessibility.tree": "启用无障碍树",
    "option.accessibility.direct_action": "使用 UI Automation 直接触发元素（降低鼠标占用）*",
    "option.accessibility.best_effort_usernames": "尽力提供聊天内的用户名*",
    "option.accessibility.fast_mode": "快速模式（仅从无障碍树读取消息）*",
    "option.accessibility.add_chat_name": "将聊天名称加入提示词*",
    "option.accessibility.websocket_port": "WebSocket 端口*",
    "option.hint.accessibility.tree": "通过 UI Automation 读取 QQ 界面；启用后红点、复制按钮和自身昵称改为从无障碍树提取。带 * 的选项依赖“启用无障碍树”",
    "error.qq.window.notready": "QQ 窗口尚未就绪（隐藏、最小化或尺寸过小）",
    "error.accessibility.tree.get.name": "无障碍树读取自身昵称失败，暂时使用 config.ini 的 name",
    "error.websocket.requires_accessibility": "启用 WebSocket 模式需要同时启用无障碍树",
    "option.api.key.in.env":"环境变量读取(QQPILOT_LLM_API_KEY)",
    "error.env.notfound.QQPILOT_LLM_API_KEY":"未找到环境变量QQPILOT_LLM_API_KEY(set QQPILOT_LLM_API_KEY=api-key)",

    "launcher.title": "QQPilot菜单",
    "launcher.start": "启动QQPilot",
    "launcher.settings": "设置",
    "launcher.image.import": "图片导入",
    "launcher.close": "关闭",
    "launcher.start.failed": "启动失败",

    "imageimport.title": "导入图片",
    "imageimport.desc": "导入图片工具可以快速的将一个文件夹内的所有图片全部复制到Images文件夹下",
    "imageimport.folder.label": "文件夹位置",
    "imageimport.folder.pick": "选择文件夹",
    "imageimport.start": "开始",
    "imageimport.status": "状态",
    "imageimport.done": "完成",
    "imageimport.status.ready": "完毕。",
    "imageimport.status.processing": "正在处理：{0}",
    "imageimport.status.copied": "成功复制：{0} -> {1}",
    "imageimport.status.copy.failed": "复制失败：{0}",
    "imageimport.status.complete": "复制完成！",
    "imageimport.found.ntdata": "找到nt_data文件夹：{0}\n",
    "imageimport.error": "错误",
    "imageimport.error.missing.dirs": "一个或多个中间目录不存在",
    "imageimport.error.cant.create.dir": "无法创建文件夹",
    "imageimport.error.folder.missing": "文件夹不存在",
    "imageimport.pick.title": "请选择",
    "imageimport.summary": "成功复制：{0}张，失败：{1}张，总共：{2}张",
    "option.reset.key":"将会重置配置文件中的API Key,是否确认?",
    "info.ws.launch":"WebSocket 服务器已启动",
    "info.ws.push.message":"WebSocket 推送",
    "error.ws.accept":"WebSocket accept 失败",
    "info.ws.connected":"WebSocket 客户端已连接",
    "info.ws.disconnected":"WebSocket 客户端已断开",
    "warn.ws.remote":"你正在将无鉴权的websocket服务器绑定到0.0.0.0，这是非常危险的。不怀好意的用户可能会直接连接服务器，造成严重后果。"
}"#,
        )
        .expect("不是合法的json");
        // 写成缩进格式，而且缩进用 4 空格（`to_string_pretty` 只给 2 空格）：
        // `zh-CN.json` 是要提交的，这个测试每次跑都会重写它，格式必须和仓库里那份
        // 完全一致，否则每跑一次测试整个文件都会被算成一次改动。
        // JSON 里的换行都会被转义成 `\n`，所以按行处理是安全的，不会动到值里的内容。
        let pretty = serde_json::to_string_pretty(&value).expect("翻译表一定是合法 JSON");
        let text = pretty
            .lines()
            .map(|line| {
                let indent = line.len() - line.trim_start_matches(' ').len();
                format!("{}{}", " ".repeat(indent * 2), &line[indent..])
            })
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write("zh-CN.json", text).unwrap();
    }

    /// 把中文表写出来（这是生成 `zh-CN.json` 的入口）。
    #[test]
    pub fn default_cfg() {
        let _guard = lock();
        write_default_cfg();
    }

    /// 生成中文表并跑一段断言。
    ///
    /// 交给闭包的是**兜底语言**的表，而不是 `load()`：`load()` 会跟着开发机的
    /// 系统语言走，断言具体文案的测试在英文机器上就会挂。
    fn with_default_cfg<T>(f: impl FnOnce(&Translation) -> T) -> T {
        let _guard = lock();
        write_default_cfg();
        f(&load_for(FALLBACK_LOCALE))
    }

    #[test]
    pub fn test() {
        with_default_cfg(|translate| {
            assert_eq!(get(translate, "default.loading"), "正在初始化");
        });
    }
    #[test]
    #[should_panic(expected = "invalid_json")]
    fn invalid_json() {
        let _: serde_json::Value =
            serde_json::from_str(r#"{"sdadasds":"22231321233",,m}"#).expect("invalid_json");
    }
    #[test]
    pub fn test_default() {
        with_default_cfg(|translate| {
            assert_eq!(get(translate, "1111111"), "X1111111");
        });
    }

    /// 每个受支持语言的文件都要存在，而且键集合必须和兜底语言完全一致 ——
    /// 少一条就会在界面上显示成 `X<key>`，多一条则说明漏了代码引用。
    #[test]
    fn every_locale_has_the_same_keys() {
        let _guard = lock();
        write_default_cfg();

        let reference: Vec<String> = match read_locale(FALLBACK_LOCALE) {
            Some(Value::Object(map)) => map.keys().cloned().collect(),
            other => panic!("{FALLBACK_LOCALE}.json 不可用: {other:?}"),
        };
        assert!(!reference.is_empty(), "兜底语言表是空的");

        for name in LOCALES {
            let Some(Value::Object(map)) = read_locale(name) else {
                panic!("缺少 {name}.json（或它是空的）");
            };
            let keys: Vec<String> = map.keys().cloned().collect();

            let missing: Vec<&String> = reference.iter().filter(|k| !keys.contains(k)).collect();
            let extra: Vec<&String> = keys.iter().filter(|k| !reference.contains(k)).collect();
            assert!(missing.is_empty(), "{name}.json 少了这些键: {missing:?}");
            assert!(extra.is_empty(), "{name}.json 多了这些键: {extra:?}");
        }
    }

    /// 系统语言没被支持（或对应文件是空的）时，必须回退到兜底语言，
    /// 而不是返回一张空表让整份界面变成 `X<key>`。
    #[test]
    fn unsupported_locale_falls_back() {
        let _guard = lock();
        write_default_cfg();
        let translate = load_for("xx-XX");
        assert_eq!(get(&translate, "default.loading"), "正在初始化");
    }

    /// 空文件（建了占位但还没翻译）同样要回退，不能当成"这个语言没有文案"。
    #[test]
    fn empty_locale_file_falls_back() {
        let _guard = lock();
        write_default_cfg();
        std::fs::write("yy-YY.json", "").unwrap();
        let translate = load_for("yy-YY");
        let _ = std::fs::remove_file("yy-YY.json");
        assert_eq!(get(&translate, "default.loading"), "正在初始化");
    }

    /// `locale()` 必须落在支持列表里，否则拼出来的文件名读不到东西。
    #[test]
    fn locale_is_always_supported() {
        assert!(LOCALES.contains(&locale()));
    }

    /// `load()` 要按当前系统语言给出完整的表。
    ///
    /// 不管最后落到哪个语言，都不能出现 `get` 的兜底值 `X<key>` ——
    /// 那正是"机器语言没有对应文件"时会看到的症状。
    #[test]
    fn load_serves_a_complete_table_for_the_current_locale() {
        let _guard = lock();
        write_default_cfg();
        let translate = load();

        for key in ["default.loading", "info.welcome", "error.dll.notfound"] {
            assert_ne!(
                get(&translate, key),
                format!("X{key}"),
                "当前语言 {} 的表里缺 {key}",
                locale()
            );
        }
    }
}
