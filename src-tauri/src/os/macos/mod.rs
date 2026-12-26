//! macOS 平台层。
//!
//! 与 Windows / Linux 平台层对外提供同名的一组函数（见 lib.rs 里 `mod os` 的说明），
//! 共享代码只经 `os::` 调用。实现都用系统原生能力：ScreenCaptureKit 录制与
//! 无感窗口截图（经 Swift sidecar）、LaunchAgent 自启。

mod autostart;
#[cfg(not(feature = "lite"))]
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
#[cfg(not(feature = "lite"))]
pub(crate) use clipboard::{
    apps as clipboard_apps, current_marker as clipboard_marker, sample as clipboard_sample,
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
pub(crate) use window::{capture_window_image, list_windows, sample_windows, WindowSample};

/// Dock 已经激活了应用。桌宠和贴图也算可见窗口，所以只看主窗口自身的状态。
pub(crate) fn reopen_main_window(app: &tauri::AppHandle) {
    use tauri::Manager;

    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if window.is_minimized().unwrap_or(false) {
        // AppKit 在还原动画结束时自动聚焦。此时再 show 或 set_focus 会提前闪出完整窗口。
        let _ = window.unminimize();
    } else if !window.is_visible().unwrap_or(false) {
        let _ = window.show();
    } else if !window.is_focused().unwrap_or(false) {
        let _ = window.set_focus();
    }
}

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

/// 选区窗口必须先抬到菜单栏与程序坞层级之上再定位，否则 AppKit 会把窗口下推到菜单栏下方，
/// 且原生全屏 Space 下无法原位覆盖；贴图保持浮动层级并允许跨桌面与全屏辅助显示。
pub(crate) fn configure_overlay(
    window: &tauri::WebviewWindow,
    fullscreen_shield: bool,
) -> Result<(), String> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{
        NSFloatingWindowLevel, NSScreenSaverWindowLevel, NSWindow, NSWindowCollectionBehavior,
    };

    unsafe fn apply(ptr: *mut std::ffi::c_void, fullscreen_shield: bool) {
        let Some(native) = ptr.cast::<NSWindow>().as_ref() else {
            return;
        };
        native.setTitlebarAppearsTransparent(true);
        if fullscreen_shield {
            native.setLevel(NSScreenSaverWindowLevel);
            native.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::Stationary
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );
        } else {
            native.setLevel(NSFloatingWindowLevel);
            native.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary,
            );
        }
    }

    if MainThreadMarker::new().is_some() {
        let ptr = window.ns_window().map_err(|error| error.to_string())?;
        // SAFETY: MainThreadMarker 证明当前在主线程，`ns_window` 由 Tauri `window` 持有。
        unsafe { apply(ptr, fullscreen_shield) };
        return Ok(());
    }

    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    window
        .with_webview(move |webview| {
            // SAFETY: `with_webview` 在 AppKit 主线程回调，`ns_window` 在回调期间有效。
            unsafe { apply(webview.ns_window(), fullscreen_shield) };
            let _ = sender.send(());
        })
        .map_err(|error| error.to_string())?;
    receiver.recv().map_err(|error| error.to_string())
}

/// WKWebView 隐藏一段时间后会暂停读取选区底图。先用透明、鼠标穿透的
/// 窗口唤醒页面，画布就绪后才显示截图并接收鼠标事件。
pub(crate) fn set_region_ready(window: &tauri::WebviewWindow, ready: bool) -> Result<(), String> {
    use objc2_app_kit::NSWindow;
    window
        .with_webview(move |webview| {
            // SAFETY: with_webview 在主线程执行，窗口在回调期间由 Tauri 持有。
            if let Some(native) = unsafe { webview.ns_window().cast::<NSWindow>().as_ref() } {
                native.setIgnoresMouseEvents(!ready);
                native.setAlphaValue(if ready { 1.0 } else { 0.0 });
                if !ready {
                    native.orderFront(None);
                }
            }
        })
        .map_err(|error| error.to_string())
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
        clipboard_history: CapabilityStatus {
            available: !cfg!(feature = "lite"),
        },
    }
}
