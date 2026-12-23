//! Windows 平台层。
//!
//! 与 macOS / Linux 平台层对外提供同名的一组函数（见 lib.rs 里 `mod os` 的说明），
//! 共享代码只经 `os::` 调用，不再到处写 `#[cfg(target_os = …)]`。
//! 实现都用系统原生能力：WGC + Media Foundation 录制、注册表自启。

#[cfg(not(feature = "lite"))]
mod apps;
mod autostart;
#[cfg(not(feature = "lite"))]
mod clipboard;
#[path = "../tesseract.rs"]
mod text;
pub(crate) use text::{recognize_text, text_recognition_available};
mod cursor;
mod icon;
mod own_capture;
#[cfg(not(feature = "lite"))]
mod pet_visibility;
mod recorder;
mod window;

use crate::capabilities::{CapabilityStatus, PlatformCapabilities};
use crate::capture::Area;
use crate::recording::RecordOptions;
use image::RgbaImage;
use std::{os::windows::ffi::OsStrExt, path::Path};
use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

#[cfg(not(feature = "lite"))]
pub(crate) use apps::{installed_apps, launch_icon_png, launch_target};
pub(crate) use autostart::apply as apply_autostart;
#[cfg(not(feature = "lite"))]
pub(crate) use clipboard::{
    current_marker as clipboard_marker, sample as clipboard_sample,
    supported as clipboard_history_supported,
};
pub(crate) use icon::app_icon_png;
pub(crate) use own_capture::{capture_own_window, capture_own_window_bounds};
#[cfg(not(feature = "lite"))]
pub(crate) use pet_visibility::{refresh as refresh_pet_visibility, start as start_pet_visibility};
#[cfg(not(feature = "lite"))]
pub(crate) use window::set_window_region;
pub(crate) use window::{
    disable_menu_transitions, place_decorated_window, restore_minimized, set_window_bounds,
    wait_until_hidden,
};

/// 打包应用的启动目标写成 `shell:AppsFolder\AUMID`，ShellExecute 和 shell 取图标都认。
pub(crate) const APPS_FOLDER: &str = "shell:AppsFolder\\";

pub(crate) fn autostart_available() -> bool {
    true
}

pub(crate) fn recording_uses_system_picker() -> bool {
    false
}

pub(crate) fn can_enumerate_windows() -> bool {
    true
}

/// 一次进行中的录制
pub(crate) struct Recording(recorder::ActiveRecording);

impl Recording {
    pub(crate) fn exit_reason(&mut self) -> Option<String> {
        self.0.exit_reason()
    }

    pub(crate) fn stop(self) -> Result<(), String> {
        // 即使此前已写入分片，仍要 Finalize 完成最后一段。
        self.0.stop().map(|_| ())
    }
}

/// xcap 在 Windows 上的窗口 id 就是 HWND，直接交给 WGC 按句柄采集，
/// 不必像 ffmpeg 那样按标题找窗口。
pub(crate) fn start_recording(
    window_id: u32,
    options: &RecordOptions,
    output: &Path,
) -> Result<(Recording, Option<String>), String> {
    // 最小化的窗口 DWM 不再合成，WGC 一帧也拿不到。与截图一致：先还原再录。
    // 不能无条件 SW_RESTORE——那会把最大化的窗口一并还原掉。
    if recorder::is_minimized(window_id as isize) {
        restore_minimized(window_id)
            .map_err(|error| format!("目标窗口已最小化，且无法还原：{error}"))?;
    }
    let active = recorder::start(
        window_id as isize,
        options.include_cursor,
        options.system_audio,
        options.microphone,
        output,
    )?;
    let notice = (!active.fragmented).then(|| {
        crate::ui_text(
        "已开始录制。当前编码器仅支持普通 MP4，意外退出可能无法恢复。",
        "Recording started. This encoder only supports regular MP4. A crash may prevent recovery.",
    ).into()
    });
    Ok((Recording(active), notice))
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

/// 进程的稳定应用标识：可执行文件完整路径。应用退出后路径仍在，历史据此取图标，
/// 不像 pid 那样进程一结束就失效。取不到（进程已退出等）返回 None，历史就不显示角标。
pub(crate) fn app_stable_id(pid: u32) -> Option<String> {
    icon::stable_id_for_pid(pid)
}

/// 按稳定标识（可执行文件路径）取图标 PNG。历史角标用，应用退出后仍有效；
/// 复用启动台那条按路径取图标的串行 STA 线程。
pub(crate) fn app_icon_for_id(id: &str, size: u32) -> Option<Vec<u8>> {
    icon::png_for_path(Path::new(id), size)
}

pub(crate) fn reconcile_app_id(_app_name: &str, app_id: Option<&str>) -> Option<String> {
    app_id.map(str::to_string)
}

pub(crate) fn open_folder(path: &Path) -> Result<(), String> {
    let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let file: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (code as isize) <= 32 {
        return Err(format!("无法打开文件管理器（错误 {}）", code as isize));
    }
    Ok(())
}

pub(crate) fn capabilities() -> PlatformCapabilities {
    let recording = CapabilityStatus::probe(recorder::probe());
    PlatformCapabilities {
        os: "windows".into(),
        display_server: "Win32".into(),
        recording,
        recording_system_audio: recording,
        recording_microphone: recording,
        autostart: CapabilityStatus::yes(),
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
