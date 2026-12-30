use crate::gui_operation;

pub(crate) fn send_message() {
    // 无障碍模式下发送按钮（.send-msg）就在树里：开了“直接触发”时用
    // InvokePattern，否则点击按钮中心；按钮不可用时再退回 Ctrl+Enter。
    if crate::config::try_get().is_some_and(|settings| settings.accessibility_tree) {
        let settings = crate::config::get();
        match crate::accessibility::trigger_send_button(settings.accessibility_direct_action) {
            Ok(true) => return,
            Ok(false) => {}
            Err(error) => crate::log::debug(format!(
                "无障碍树触发发送按钮失败，回退 Ctrl+Enter: {error}"
            )),
        }
    }
    gui_operation::hot_key("ctrl", "enter");
}
