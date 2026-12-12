//! macOS 平台层。
//!
//! 与 Windows / Linux 平台层对外提供同名的一组函数（见 lib.rs 里 `mod os` 的说明），
//! 共享代码只经 `os::` 调用。实现都用系统原生能力：ScreenCaptureKit 录制与
//! 无感窗口截图（经 Swift sidecar）、LaunchAgent 自启。

mod autostart;
mod clipboard;
mod cursor;
mod icon;
pub(crate) mod permissions;
mod recorder;
mod scroll;
mod window;

use crate::capabilities::{CapabilityStatus, PlatformCapabilities};
use crate::capture::Area;
use image::RgbaImage;
use std::{path::Path, process::Command};

pub(crate) use autostart::{
    apply_launch_on_boot as apply_autostart, available as autostart_available,
};
pub(crate) use clipboard::{
    current_marker as clipboard_marker, sample as clipboard_sample,
    supported as clipboard_history_supported,
};
pub(crate) use cursor::cursor_position;
pub(crate) use icon::frontmost_pid;
pub(crate) use icon::png_for_app_name as app_icon_for_name;
pub(crate) use icon::png_for_pid as app_icon_png;
pub(crate) use icon::reconcile_app_id;
pub(crate) use icon::{png_for_app_id as app_icon_for_id, stable_id_for_pid as app_stable_id};
pub(crate) use permissions::require_screen_capture_access;
pub(crate) use recorder::{start_recording, Recording};
pub(crate) use scroll::refresh_scroll_bounce;
pub(crate) use window::{capture_window_image, list_windows, window_server_has_window};

/// 本平台支持的全局快捷键动作，顺序即设置页的显示顺序
pub(crate) const SHORTCUT_ACTIONS: &[&str] = &[
    "snapshot",
    "region",
    "markup",
    "pin",
    "pins",
    "fullscreen",
    "record",
    "polish",
    "prompts",
    "palette",
];

pub(crate) fn text_recognition_available() -> bool {
    recorder::recorder_program().is_file()
}

pub(crate) fn recognize_text(path: &Path) -> Result<String, String> {
    let output = Command::new(recorder::recorder_program())
        .arg("--recognize")
        .arg(path)
        .output()
        .map_err(|_| "本机文字识别不可用")?;
    if !output.status.success() {
        return Err("无法识别图片中的文字".into());
    }
    String::from_utf8(output.stdout).map_err(|_| "无法识别图片中的文字".into())
}

pub(crate) fn recording_uses_system_picker() -> bool {
    false
}

pub(crate) fn can_enumerate_windows() -> bool {
    true
}

/// xcap 截不到光标：截完按窗口原点与 DPI 比例把当前系统光标合成上去。
/// 返回的第二项是光标没合成上的原因（截图本身仍然成功）。
pub(crate) fn capture_with_cursor(
    area: &Area,
    capture: impl FnOnce() -> Result<RgbaImage, String>,
) -> Result<(RgbaImage, Option<String>), String> {
    let mut image = capture()?;
    let failure = cursor::overlay_into(&mut image, (area.x, area.y), area.width).err();
    Ok((image, failure))
}

pub(crate) fn open_folder(path: &Path) -> Result<(), String> {
    Command::new("open")
        .arg(path)
        .spawn()
        .map(crate::reap_in_background)
        .map_err(|error| format!("无法打开访达：{error}"))
}

fn major_version() -> Option<u32> {
    let output = Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout)
        .ok()?
        .trim()
        .split('.')
        .next()?
        .parse()
        .ok()
}

pub(crate) fn capabilities() -> PlatformCapabilities {
    let recording = CapabilityStatus::probe(recorder::probe());
    // 系统声音、麦克风都走 ScreenCaptureKit：录不了窗口就都不行；麦克风还要 macOS 15+
    let recording_system_audio = recording;
    let microphone_supported = major_version()
        .map(|version| version >= 15)
        .unwrap_or(false);
    let recording_microphone = if recording.available && microphone_supported {
        CapabilityStatus::yes()
    } else {
        CapabilityStatus::no()
    };
    PlatformCapabilities {
        os: "macos".into(),
        display_server: "AppKit".into(),
        recording,
        recording_system_audio,
        recording_microphone,
        autostart: CapabilityStatus::probe(autostart::autostart_capability()),
        scrolling: None,
        include_cursor: CapabilityStatus::yes(),
        text_recognition: CapabilityStatus {
            available: text_recognition_available(),
        },
        region: CapabilityStatus { available: true },
        clipboard_history: CapabilityStatus::yes(),
    }
}
