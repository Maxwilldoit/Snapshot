//! Linux 平台层。
//!
//! 与 Windows / macOS 平台层对外提供同名的一组函数（见 lib.rs 里 `mod os` 的说明），
//! 共享代码只经 `os::` 调用。成熟的系统能力直接用（ffmpeg / xdotool / XDG / Freedesktop /
//! portal），不为了语言统一重写。不可用时返回可读错误，不静默假装成功。

#[cfg(not(feature = "lite"))]
mod apps;
mod autostart;
#[cfg(not(feature = "lite"))]
mod clipboard;
#[path = "../tesseract.rs"]
mod text;
pub(crate) use text::{recognize_text, text_recognition_available};
mod icon;
mod portal;
mod recording;
mod scrolling;
mod session;
mod still;
mod window;
mod x11;

use crate::capabilities::{CapabilityStatus, PlatformCapabilities};
use crate::capture::Area;
use crate::recording::RecordOptions;
use image::RgbaImage;
use std::{path::Path, process::Command};

#[cfg(not(feature = "lite"))]
pub(crate) use apps::{installed_apps, launch_icon_png, launch_target};
pub(crate) use autostart::apply_launch_on_boot as apply_autostart;
#[cfg(not(feature = "lite"))]
pub(crate) use clipboard::{
    current_marker as clipboard_marker, sample as clipboard_sample,
    supported as clipboard_history_supported, ClipboardChanges,
};
pub(crate) use scrolling::capture_scrolling_window;
pub(crate) use session::global_coordinates_available;
pub(crate) use window::restore_minimized;

/// Wayland 门户录制由系统对话框挑选窗口或屏幕，不依赖应用内的 X11 窗口列表或「上一个应用」。
pub(crate) fn recording_uses_system_picker() -> bool {
    matches!(
        recording::pick_recording_backend(),
        Ok(recording::RecordingBackend::Portal)
    )
}

/// X11 / XWayland 有 `$DISPLAY` 时才能枚举其他应用的窗口；纯 Wayland 下不可用。
pub(crate) fn region_available() -> bool {
    !session::is_wayland_session() && session::x11_display().is_some()
}

pub(crate) fn can_enumerate_windows() -> bool {
    session::x11_display().is_some()
}

/// 一次进行中的录制（ffmpeg 子进程 + 可选 portal）
pub(crate) struct Recording(recording::ActiveRecording);

impl Recording {
    pub(crate) fn exit_reason(&mut self) -> Option<String> {
        self.0.exit_reason()
    }

    pub(crate) fn stop(self) -> Result<(), String> {
        self.0.stop()
    }
}

/// 第二个返回值是启动时给界面的提示（portal 需用户重新选窗/屏）。
pub(crate) fn start_recording(
    window_id: u32,
    options: &RecordOptions,
    output: &Path,
) -> Result<(Recording, Option<String>), String> {
    let (active, message) = recording::start_recording(
        window_id,
        options.include_cursor,
        options.system_audio,
        options.microphone,
        output,
    )?;
    Ok((Recording(active), message))
}

/// X11 下让 ffmpeg x11grab 直接带光标抓这块矩形；抓不了就退回不带光标的截法，
/// 返回的第二项是原因（截图本身仍然成功）。
pub(crate) fn capture_with_cursor(
    area: &Area,
    capture: impl FnOnce() -> Result<RgbaImage, String>,
) -> Result<(RgbaImage, Option<String>), String> {
    match still::capture_region_with_cursor(area.x, area.y, area.width, area.height) {
        Ok(image) => Ok((image, None)),
        Err(error) => Ok((capture()?, Some(error))),
    }
}

/// 进程图标，编码成 PNG（媒体协议 icon/<pid>/<边长> 用）。
pub(crate) fn app_icon_png(pid: u32, size: u32) -> Option<Vec<u8>> {
    crate::capture::encode_png(&icon::icon_for_process(pid, size)?).ok()
}

/// 进程的稳定应用标识：可执行文件完整路径。应用退出后路径仍在，历史据此取图标，
/// 不像 pid 那样进程一结束就失效。取不到（进程已退出等）返回 None，历史就不显示角标。
pub(crate) fn app_stable_id(pid: u32) -> Option<String> {
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    Some(exe.to_string_lossy().into_owned())
}

/// 按稳定标识（可执行文件路径）取图标 PNG。历史角标用，应用退出后仍有效。
pub(crate) fn app_icon_for_id(id: &str, size: u32) -> Option<Vec<u8>> {
    let image = icon::icon_for_exe(Path::new(id), size)?;
    crate::capture::encode_png(&image).ok()
}

pub(crate) fn reconcile_app_id(_app_name: &str, app_id: Option<&str>) -> Option<String> {
    app_id.map(str::to_string)
}

pub(crate) fn open_folder(path: &Path) -> Result<(), String> {
    Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map(crate::reap_in_background)
        .map_err(|error| format!("无法打开文件管理器：{error}"))
}

pub(crate) fn autostart_available() -> bool {
    autostart::autostart_capability().is_ok()
}

pub(crate) fn capabilities() -> PlatformCapabilities {
    // 滚动长截图要 X11，翻页靠 xdotool；纯 Wayland 做不了，没装 xdotool 也做不了
    let scrolling = if session::is_wayland_session() || session::x11_display().is_none() {
        CapabilityStatus::no()
    } else {
        CapabilityStatus::probe(scrolling::ensure_xdotool())
    };
    let recording = CapabilityStatus::probe(recording::recording_available());
    let audio = recording::audio_devices(true, true);
    PlatformCapabilities {
        os: "linux".into(),
        display_server: session::display_server_label().into(),
        recording,
        recording_system_audio: CapabilityStatus {
            available: audio.system.is_some(),
        },
        recording_microphone: CapabilityStatus {
            available: audio.microphone.is_some(),
        },
        autostart: CapabilityStatus::probe(autostart::autostart_capability()),
        scrolling: Some(scrolling),
        include_cursor: CapabilityStatus::yes(),
        text_recognition: CapabilityStatus {
            available: text_recognition_available(),
        },
        region: CapabilityStatus {
            available: region_available(),
        },
        #[cfg(feature = "lite")]
        clipboard_history: CapabilityStatus::no(),
        #[cfg(not(feature = "lite"))]
        clipboard_history: if clipboard::supported() {
            CapabilityStatus::yes()
        } else {
            CapabilityStatus::no()
        },
    }
}
