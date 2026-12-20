//! Native alerts have no scroll view. Keep the OS error, paths and encoder output
//! in the button callback, out of recording status events and transient messages.
use super::*;
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};

pub(super) fn summary(detail: &str) -> String {
    let text = detail.trim();
    if text.chars().count() <= 180
        && text.lines().count() <= 3
        && text.lines().all(|line| line.chars().count() <= 100)
        && !text.contains(['\0', '\r', '\t', '\u{2028}', '\u{2029}'])
    {
        return text.to_owned();
    }
    // Recovery puts the disposition before the file path and encoder diagnostics.
    let first = text
        .split(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        .next()
        .unwrap_or_default()
        .trim();
    if first.is_empty() || first.starts_with("***") {
        return ui_text(
            "请检查录制目录中的文件",
            "Check the files in the recordings folder.",
        )
        .into();
    }
    let mut chars = first.chars();
    let mut result: String = chars.by_ref().take(100).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}

// Short command errors are already visible in the invoking window.
pub(crate) fn command_error(app: &AppHandle, detail: String) -> String {
    let message = summary(&detail);
    if message != detail.trim() {
        show(app, &message, detail);
    }
    message
}

pub(crate) fn report_failure(app: &AppHandle, detail: String) {
    show(app, &summary(&detail), detail);
}

fn show(app: &AppHandle, message: &str, detail: String) {
    let dialog = app
        .dialog()
        .message(message)
        .title(ui_text("录制未正常完成", "Recording interrupted"))
        .kind(MessageDialogKind::Error);
    if message == detail.trim() {
        dialog.show(|_| {});
        return;
    }
    let folder = ui_text("打开录制目录", "Open recordings folder");
    let copy = ui_text("复制详情", "Copy details");
    let app = app.clone();
    dialog
        .buttons(MessageDialogButtons::YesNoCancelCustom(
            folder.into(),
            copy.into(),
            ui_text("关闭", "Close").into(),
        ))
        .show_with_result(move |result| {
            let MessageDialogResult::Custom(label) = result else {
                return;
            };
            let result = if label == copy {
                clipboard::copy_text(detail)
            } else if label == folder {
                open_recordings_dir(app.state()).map(|_| ())
            } else {
                return;
            };
            if let Err(error) = result {
                app.dialog()
                    .message(summary(&error))
                    .title(ui_text("操作未完成", "Action failed"))
                    .kind(MessageDialogKind::Error)
                    .show(|_| {});
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_alerts_never_expand_a_trace_or_an_unbroken_path() {
        for text in [
            "堆栈\n".repeat(4096),
            "📁".repeat(4096),
            "failure\r".repeat(400),
            "error\u{2028}".repeat(400),
            "\0stack".to_owned(),
        ] {
            let message = summary(&text);
            assert!(message.chars().count() <= 101);
            assert!(!message.is_empty());
            assert!(!message.contains(['\n', '\r', '\0', '\u{2028}']));
        }
        assert_eq!(
            summary("Microphone permission denied."),
            "Microphone permission denied."
        );
    }
}
