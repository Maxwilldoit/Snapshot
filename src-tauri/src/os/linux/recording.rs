//! Linux 录制：Wayland 会话优先 xdg-desktop-portal ScreenCast+ PipeWire 帧
//! → ffmpeg rawvideo；X11 会话用 ffmpeg x11grab。Wayland 下门户不可用时才退回 x11grab，
//! 那条退路只抓得到 XWayland 的画面，由能力文案说明。

use crate::recording::child::{exit_diagnostic, protect_output, read_diagnostic_tail};
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use xcap::Window;

use super::portal::{PortalFrame, PortalRecorder};
use super::session::{display_server_label, is_wayland_session, x11_display};

/// 录制后端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingBackend {
    /// portal ScreenCast + PipeWire → ffmpeg
    Portal,
    /// ffmpeg x11grab。`xwayland_only` 表示这是 Wayland 会话里 portal 不可用后的退路，
    /// 抓到的只是 X server 的画面，原生 Wayland 窗口会是黑的。
    X11Grab { xwayland_only: bool },
}

/// Wayland 会话一律**先试 portal**，而不是看 `$DISPLAY` 在不在。
///
/// GNOME / KDE 的 Wayland 会话基本都跑着 XWayland，`$DISPLAY` 是有值的。按 DISPLAY
/// 判断会让这些桌面全部落到 x11grab，而 x11grab 抓不到原生 Wayland 窗口——录出来是
/// 黑屏，且没有任何失败信号，比直接报错更糟。portal 真的不可用时才退回 x11grab，
/// 并由能力文案说明这条退路的局限。
pub fn pick_recording_backend() -> Result<RecordingBackend, String> {
    if is_wayland_session() {
        return match portal_screencast_available() {
            Ok(()) => Ok(RecordingBackend::Portal),
            Err(_) if x11_display().is_some() => Ok(RecordingBackend::X11Grab {
                xwayland_only: true,
            }),
            Err(detail) => {
                let label = display_server_label();
                if crate::interface_is_english() {
                    Err(format!(
                        "This {label} session has no X11 display, and screen sharing isn’t available. {detail}"
                    ))
                } else {
                    Err(format!(
                        "当前是 {label} 会话且没有 X11 DISPLAY。门户录制不可用：{detail}"
                    ))
                }
            }
        };
    }
    if x11_display().is_some() {
        return Ok(RecordingBackend::X11Grab {
            xwayland_only: false,
        });
    }
    let label = display_server_label();
    if crate::interface_is_english() {
        Err(format!(
            "This {label} session has no X11 display. Window recording needs X11 or XWayland, or screen sharing through xdg-desktop-portal."
        ))
    } else {
        Err(format!(
            "当前是 {label} 会话且没有 X11 DISPLAY，窗口录制需要 X11/XWayland 或可用的 xdg-desktop-portal ScreenCast"
        ))
    }
}

fn ensure_ffmpeg() -> Result<(), String> {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return Err(crate::ui_text(
            "未找到 ffmpeg，请安装后将它加入 PATH（如 apt install ffmpeg）",
            "Recording needs ffmpeg. Install it (for example, apt install ffmpeg) and make sure it’s on your PATH.",
        )
        .into());
    }
    Ok(())
}

/// 探测 session bus 上 ScreenCast portal 是否存在（不弹授权框）。
pub fn portal_screencast_available() -> Result<(), String> {
    let conn = zbus::blocking::Connection::session().map_err(|error| {
        if crate::interface_is_english() {
            format!("Couldn’t connect to the session D-Bus, which screen sharing needs. {error}")
        } else {
            format!("无法连接 session D-Bus（ScreenCast 需要）：{error}")
        }
    })?;
    let proxy = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.DBus.Introspectable",
    )
    .map_err(|error| {
        if crate::interface_is_english() {
            format!("xdg-desktop-portal isn’t available. {error}")
        } else {
            format!("xdg-desktop-portal 不可用：{error}")
        }
    })?;
    let xml: String = proxy.call("Introspect", &()).map_err(|error| {
        if crate::interface_is_english() {
            format!("Couldn’t check xdg-desktop-portal. {error}")
        } else {
            format!("无法探测 portal：{error}")
        }
    })?;
    if !xml.contains("org.freedesktop.portal.ScreenCast") {
        return Err(crate::ui_text(
            "桌面未提供 org.freedesktop.portal.ScreenCast（请安装 xdg-desktop-portal 及对应后端，如 portal-gtk / portal-gnome / portal-kde）",
            "Your desktop doesn’t offer screen sharing (org.freedesktop.portal.ScreenCast). Install xdg-desktop-portal and the backend for your desktop, such as portal-gtk, portal-gnome, or portal-kde.",
        )
        .into());
    }
    Ok(())
}

/// 录制是否可用：X11/`$DISPLAY` 或 portal ScreenCast。
pub fn recording_available() -> Result<(), String> {
    ensure_ffmpeg()?;
    pick_recording_backend().map(|_| ())
}

#[derive(Debug, Clone)]
struct AudioInput {
    source: String,
}

fn pulse_sources() -> Result<Vec<String>, String> {
    let output = Command::new("pactl")
        .args(["list", "short", "sources"])
        .output()
        .map_err(|_| {
            crate::ui_text(
                "未找到 pactl；Linux 音频录制需要 PulseAudio 或 PipeWire-Pulse",
                "pactl wasn’t found. Recording audio on Linux needs PulseAudio or PipeWire-Pulse.",
            )
            .to_string()
        })?;
    if !output.status.success() {
        return Err(crate::ui_text(
            "无法读取 PulseAudio/PipeWire 音频输入设备",
            "Couldn’t read your PulseAudio or PipeWire audio devices.",
        )
        .into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1).map(str::to_string))
        .collect())
}

fn pulse_ffmpeg_available() -> Result<(), String> {
    ensure_ffmpeg()?;
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-devices"])
        .output()
        .map_err(|_| {
            crate::ui_text(
                "无法检查 ffmpeg 的 PulseAudio 支持",
                "Couldn’t check whether ffmpeg supports PulseAudio.",
            )
            .to_string()
        })?;
    let listing = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if listing.contains("pulse") {
        Ok(())
    } else {
        Err(crate::ui_text(
            "当前 ffmpeg 未编译 PulseAudio 输入支持",
            "This ffmpeg build can’t record from PulseAudio.",
        )
        .into())
    }
}

fn system_audio_source() -> Result<String, String> {
    pulse_ffmpeg_available()?;
    let sink = Command::new("pactl")
        .args(["get-default-sink"])
        .output()
        .map_err(|_| {
            crate::ui_text(
                "未找到 pactl；无法定位系统播放设备",
                "Couldn’t find your sound output because pactl isn’t installed.",
            )
            .to_string()
        })?;
    if !sink.status.success() {
        return Err(crate::ui_text(
            "没有可用的默认系统播放设备",
            "No audio output device was found.",
        )
        .into());
    }
    let sink = String::from_utf8_lossy(&sink.stdout).trim().to_string();
    if sink.is_empty() {
        return Err(crate::ui_text(
            "没有可用的默认系统播放设备",
            "No audio output device was found.",
        )
        .into());
    }
    let monitor = format!("{sink}.monitor");
    if pulse_sources()?.iter().any(|source| source == &monitor) {
        Ok(monitor)
    } else {
        Err(crate::ui_text(
            "默认播放设备没有可录制的 monitor 输入",
            "The audio output device can’t be recorded (no monitor source).",
        )
        .into())
    }
}

fn microphone_source() -> Result<String, String> {
    pulse_ffmpeg_available()?;
    let source = Command::new("pactl")
        .args(["get-default-source"])
        .output()
        .map_err(|_| {
            crate::ui_text(
                "未找到 pactl；无法定位默认麦克风",
                "Couldn’t find your default microphone because pactl isn’t installed.",
            )
            .to_string()
        })?;
    if !source.status.success() {
        return Err(crate::ui_text("没有可用的默认麦克风输入", "No microphone was found.").into());
    }
    let source = String::from_utf8_lossy(&source.stdout).trim().to_string();
    if source.is_empty() || source.ends_with(".monitor") {
        return Err(crate::ui_text("没有可用的默认麦克风输入", "No microphone was found.").into());
    }
    if pulse_sources()?.iter().any(|item| item == &source) {
        Ok(source)
    } else {
        Err(crate::ui_text(
            "默认麦克风没有可录制的 PulseAudio/PipeWire 输入",
            "The microphone isn’t available through PulseAudio or PipeWire.",
        )
        .into())
    }
}

pub fn system_audio_capability() -> crate::capabilities::CapabilityStatus {
    crate::capabilities::CapabilityStatus::probe(system_audio_source().map(|_| ()))
}

pub fn microphone_capability() -> crate::capabilities::CapabilityStatus {
    crate::capabilities::CapabilityStatus::probe(microphone_source().map(|_| ()))
}

fn selected_audio_inputs(
    record_system_audio: bool,
    record_microphone: bool,
) -> Result<Vec<AudioInput>, String> {
    let mut inputs = Vec::new();
    if record_system_audio {
        inputs.push(AudioInput {
            source: system_audio_source()?,
        });
    }
    if record_microphone {
        inputs.push(AudioInput {
            source: microphone_source()?,
        });
    }
    Ok(inputs)
}

fn wallclock_origin_offset() -> Option<String> {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(format!(
        "-{}.{:06}",
        elapsed.as_secs(),
        elapsed.subsec_micros()
    ))
}

fn build_audio_input_args(inputs: &[AudioInput], origin_offset: Option<&str>) -> Vec<String> {
    let mut args = Vec::with_capacity(inputs.len() * 14);
    for input in inputs {
        if let Some(offset) = origin_offset {
            args.extend(["-itsoffset".into(), offset.into()]);
        }
        args.extend([
            "-thread_queue_size".into(),
            "512".into(),
            "-probesize".into(),
            "32".into(),
            "-analyzeduration".into(),
            "0".into(),
            // 20 ms at 48 kHz stereo s16le prevents PulseAudio's large default record buffer skew.
            "-fragment_size".into(),
            "3840".into(),
            "-f".into(),
            "pulse".into(),
            "-i".into(),
            input.source.clone(),
        ]);
    }
    args
}

fn build_mux_args(audio_count: usize) -> Vec<String> {
    let mut args = vec!["-map".into(), "0:v:0".into()];
    match audio_count {
        0 => {}
        1 => {
            args.extend([
                "-map".into(),
                "1:a:0".into(),
                "-af".into(),
                "aresample=async=1:first_pts=0".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                "160k".into(),
            ]);
        }
        count => {
            let resampled = (1..=count)
                .map(|i| format!("[{i}:a:0]aresample=async=1:first_pts=0[a{i}];"))
                .collect::<String>();
            let mix_inputs = (1..=count).map(|i| format!("[a{i}]")).collect::<String>();
            let filter = format!(
                "{resampled}{mix_inputs}amix=inputs={count}:duration=longest:dropout_transition=0[mixed]"
            );
            args.extend([
                "-filter_complex".into(),
                filter,
                "-map".into(),
                "[mixed]".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                "160k".into(),
            ]);
        }
    }
    args
}

fn build_x11_encoder_args(
    grab_args: &[String],
    audio_inputs: &[AudioInput],
    origin_offset: Option<&str>,
) -> Vec<String> {
    let mut args = vec!["-n".into()];
    if let Some(offset) = origin_offset {
        args.extend(["-copyts".into(), "-itsoffset".into(), offset.into()]);
    }
    args.extend_from_slice(grab_args);
    args.extend(build_audio_input_args(audio_inputs, origin_offset));
    args.extend([
        "-vf".into(),
        "fps=30:start_time=0".into(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "veryfast".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-crf".into(),
        "23".into(),
    ]);
    args.extend(build_mux_args(audio_inputs.len()));
    args
}

fn build_portal_encoder_args(
    width: u32,
    height: u32,
    audio_inputs: &[AudioInput],
    origin_offset: Option<&str>,
) -> Vec<String> {
    let mut args = vec!["-n".into()];
    if let Some(offset) = origin_offset {
        args.extend(["-copyts".into(), "-itsoffset".into(), offset.into()]);
    }
    args.extend([
        "-thread_queue_size".into(),
        "512".into(),
        "-probesize".into(),
        "32".into(),
        "-analyzeduration".into(),
        "0".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgba".into(),
        "-video_size".into(),
        format!("{width}x{height}"),
        "-framerate".into(),
        "30".into(),
        // The portal may deliver 60 fps, 5 fps or only changed frames. Treating
        // every arrival as exactly 1/30 s silently changes video speed vs audio.
        "-use_wallclock_as_timestamps".into(),
        "1".into(),
        "-i".into(),
        "pipe:0".into(),
    ]);
    args.extend(build_audio_input_args(audio_inputs, origin_offset));
    args.extend([
        "-vf".into(),
        "fps=30:start_time=0".into(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "veryfast".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-crf".into(),
        "23".into(),
    ]);
    args.extend(build_mux_args(audio_inputs.len()));
    // 门户的视频通过 stdin 输入。停止时关闭该管道，但 PulseAudio 输入仍是实时流；
    // shortest 让 FFmpeg 在视频 EOF 后结束并封装 MP4，而不是继续等待音频设备。
    if !audio_inputs.is_empty() {
        args.push("-shortest".into());
    }
    args
}

/// 组装 x11grab 输入参数：`-thread_queue_size 512 -probesize 32 -analyzeduration 0 -use_wallclock_as_timestamps 1 -f x11grab … -i :N.N+x,y`
///
/// 旧实现写死 `:0.0`，远程桌面 / 多显示 / `DISPLAY=:3` 会录错屏。
pub fn build_ffmpeg_grab_args(target_id: u32, include_cursor: bool) -> Result<Vec<String>, String> {
    ensure_ffmpeg()?;
    let display = x11_display().ok_or_else(|| {
        crate::ui_text(
            "x11grab 需要 $DISPLAY",
            "Window recording needs an X11 display, and $DISPLAY isn’t set.",
        )
        .to_string()
    })?;
    // ffmpeg 的 x11grab 接受 `:3.0+x,y`；若 DISPLAY 已是 `:3.0` 就原样用。
    let display_spec = if display.contains('.') {
        display
    } else {
        format!("{display}.0")
    };

    let window = Window::all()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|window| window.id().ok() == Some(target_id))
        .ok_or_else(|| "目标窗口已关闭".to_string())?;

    let raw_x = window.x().map_err(|e| e.to_string())?;
    let raw_y = window.y().map_err(|e| e.to_string())?;
    let x = raw_x.max(0);
    let y = raw_y.max(0);
    let width = window
        .width()
        .map_err(|e| e.to_string())?
        .saturating_sub(x.abs_diff(raw_x))
        .max(2);
    let height = window
        .height()
        .map_err(|e| e.to_string())?
        .saturating_sub(y.abs_diff(raw_y))
        .max(2);
    // 奇数边长会导致 yuv420p 编码失败，向下取偶
    let width = width & !1;
    let height = height & !1;

    let mut args = vec![
        "-thread_queue_size".into(),
        "512".into(),
        "-probesize".into(),
        "32".into(),
        "-analyzeduration".into(),
        "0".into(),
        "-use_wallclock_as_timestamps".into(),
        "1".into(),
        "-f".into(),
        "x11grab".into(),
        "-framerate".into(),
        "30".into(),
        "-video_size".into(),
        format!("{width}x{height}"),
    ];
    // x11grab 默认带鼠标；关闭时显式关掉，与设置项对齐
    if !include_cursor {
        args.extend(["-draw_mouse".into(), "0".into()]);
    }
    args.extend(["-i".into(), format!("{display_spec}+{x},{y}")]);
    Ok(args)
}

mod x11_watch {
    use std::ffi::{c_char, c_int, c_uint, c_void, CString};
    use std::ptr::NonNull;
    use std::sync::OnceLock;

    #[repr(C)]
    struct XcbConnection {
        _private: [u8; 0],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct XcbGetWindowAttributesCookie {
        sequence: c_uint,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct XcbInternAtomCookie {
        sequence: c_uint,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct XcbGetPropertyCookie {
        sequence: c_uint,
    }

    #[repr(C)]
    struct XcbGenericError {
        _response_type: u8,
        error_code: u8,
        _sequence: u16,
        _resource_id: u32,
        _minor_code: u16,
        _major_code: u8,
        _pad0: u8,
        _pad: [u32; 5],
        _full_sequence: u32,
    }

    #[repr(C)]
    struct XcbGetWindowAttributesReply {
        _response_type: u8,
        _backing_store: u8,
        _sequence: u16,
        _length: u32,
        _visual: u32,
        _class: u16,
        _bit_gravity: u8,
        _win_gravity: u8,
        _backing_planes: u32,
        _backing_pixel: u32,
        _save_under: u8,
        _map_is_installed: u8,
        map_state: u8,
        _override_redirect: u8,
        _colormap: u32,
        _all_event_masks: u32,
        _your_event_mask: u32,
        _do_not_propagate_mask: u16,
        _pad0: [u8; 2],
    }

    #[repr(C)]
    struct XcbInternAtomReply {
        _response_type: u8,
        _pad0: u8,
        _sequence: u16,
        _length: u32,
        atom: u32,
    }

    #[repr(C)]
    struct XcbGetPropertyReply {
        _response_type: u8,
        format: u8,
        _sequence: u16,
        _length: u32,
        type_: u32,
        _bytes_after: u32,
        _value_len: u32,
        _pad0: [u8; 12],
    }

    const _: () = {
        assert!(std::mem::size_of::<XcbGenericError>() == 36);
        assert!(std::mem::size_of::<XcbGetWindowAttributesReply>() == 44);
        assert!(std::mem::size_of::<XcbInternAtomReply>() == 12);
        assert!(std::mem::size_of::<XcbGetPropertyReply>() == 32);
    };

    const XCB_BAD_WINDOW: u8 = 3;
    const XCB_MAP_STATE_UNMAPPED: u8 = 0;
    const WM_STATE_WITHDRAWN: u32 = 0;

    type ConnectFn = unsafe extern "C" fn(*const c_char, *mut c_int) -> *mut XcbConnection;
    type ConnectionHasErrorFn = unsafe extern "C" fn(*mut XcbConnection) -> c_int;
    type DisconnectFn = unsafe extern "C" fn(*mut XcbConnection);
    type GetWindowAttributesFn =
        unsafe extern "C" fn(*mut XcbConnection, u32) -> XcbGetWindowAttributesCookie;
    type GetWindowAttributesReplyFn = unsafe extern "C" fn(
        *mut XcbConnection,
        XcbGetWindowAttributesCookie,
        *mut *mut XcbGenericError,
    ) -> *mut XcbGetWindowAttributesReply;
    type InternAtomFn =
        unsafe extern "C" fn(*mut XcbConnection, u8, u16, *const c_char) -> XcbInternAtomCookie;
    type InternAtomReplyFn = unsafe extern "C" fn(
        *mut XcbConnection,
        XcbInternAtomCookie,
        *mut *mut XcbGenericError,
    ) -> *mut XcbInternAtomReply;
    type GetPropertyFn = unsafe extern "C" fn(
        *mut XcbConnection,
        u8,
        u32,
        u32,
        u32,
        u32,
        u32,
    ) -> XcbGetPropertyCookie;
    type GetPropertyReplyFn = unsafe extern "C" fn(
        *mut XcbConnection,
        XcbGetPropertyCookie,
        *mut *mut XcbGenericError,
    ) -> *mut XcbGetPropertyReply;
    type GetPropertyValueFn = unsafe extern "C" fn(*const XcbGetPropertyReply) -> *mut c_void;
    type GetPropertyValueLengthFn = unsafe extern "C" fn(*const XcbGetPropertyReply) -> c_int;

    struct XcbApi {
        connect: ConnectFn,
        connection_has_error: ConnectionHasErrorFn,
        disconnect: DisconnectFn,
        get_window_attributes: GetWindowAttributesFn,
        get_window_attributes_reply: GetWindowAttributesReplyFn,
        intern_atom: InternAtomFn,
        intern_atom_reply: InternAtomReplyFn,
        get_property: GetPropertyFn,
        get_property_reply: GetPropertyReplyFn,
        get_property_value: GetPropertyValueFn,
        get_property_value_length: GetPropertyValueLengthFn,
    }

    fn api() -> Option<&'static XcbApi> {
        static API: OnceLock<Option<XcbApi>> = OnceLock::new();
        API.get_or_init(|| unsafe {
            let mut handle = libc::dlopen(c"libxcb.so.1".as_ptr(), libc::RTLD_LAZY);
            if handle.is_null() {
                handle = libc::dlopen(c"libxcb.so".as_ptr(), libc::RTLD_LAZY);
            }
            if handle.is_null() {
                return None;
            }
            macro_rules! sym {
                ($name:literal, $ty:ty) => {{
                    let ptr = libc::dlsym(handle, $name.as_ptr());
                    if ptr.is_null() {
                        return None;
                    }
                    std::mem::transmute::<*mut c_void, $ty>(ptr)
                }};
            }
            Some(XcbApi {
                connect: sym!(c"xcb_connect", ConnectFn),
                connection_has_error: sym!(c"xcb_connection_has_error", ConnectionHasErrorFn),
                disconnect: sym!(c"xcb_disconnect", DisconnectFn),
                get_window_attributes: sym!(c"xcb_get_window_attributes", GetWindowAttributesFn),
                get_window_attributes_reply: sym!(
                    c"xcb_get_window_attributes_reply",
                    GetWindowAttributesReplyFn
                ),
                intern_atom: sym!(c"xcb_intern_atom", InternAtomFn),
                intern_atom_reply: sym!(c"xcb_intern_atom_reply", InternAtomReplyFn),
                get_property: sym!(c"xcb_get_property", GetPropertyFn),
                get_property_reply: sym!(c"xcb_get_property_reply", GetPropertyReplyFn),
                get_property_value: sym!(c"xcb_get_property_value", GetPropertyValueFn),
                get_property_value_length: sym!(
                    c"xcb_get_property_value_length",
                    GetPropertyValueLengthFn
                ),
            })
        })
        .as_ref()
    }

    pub(super) struct X11WindowWatch {
        conn: NonNull<XcbConnection>,
        window_id: u32,
        wm_state_atom: u32,
    }

    // SAFETY: Each ActiveRecording owns its dedicated XCB socket connection exclusively;
    // it is never shared with GTK/Xlib or accessed concurrently without &mut ActiveRecording.
    unsafe impl Send for X11WindowWatch {}

    impl X11WindowWatch {
        pub(super) fn connect(display: &str, window_id: u32) -> Option<Self> {
            if window_id == 0 {
                return None;
            }
            let api = api()?;
            let c_display = CString::new(display).ok()?;
            let mut screen: c_int = 0;
            let raw = unsafe { (api.connect)(c_display.as_ptr(), &mut screen) };
            let conn = NonNull::new(raw)?;
            if unsafe { (api.connection_has_error)(conn.as_ptr()) } != 0 {
                unsafe { (api.disconnect)(conn.as_ptr()) };
                return None;
            }
            let wm_state_atom = unsafe {
                let cookie = (api.intern_atom)(conn.as_ptr(), 0, 8, c"WM_STATE".as_ptr());
                let mut err: *mut XcbGenericError = std::ptr::null_mut();
                let reply = (api.intern_atom_reply)(conn.as_ptr(), cookie, &mut err);
                if !err.is_null() {
                    libc::free(err as *mut c_void);
                }
                if reply.is_null() {
                    0
                } else {
                    let atom = (*reply).atom;
                    libc::free(reply as *mut c_void);
                    atom
                }
            };
            Some(Self {
                conn,
                window_id,
                wm_state_atom,
            })
        }

        /// Returns `true` when the target XID was destroyed (`BadWindow` = 3) OR withdrawn
        /// (`map_state == UNMAPPED` and ICCCM `WM_STATE` is deleted or `WithdrawnState` = 0).
        /// Minimized (`IconicState` = 3) and workspace-unmapped (`NormalState` = 1) windows
        /// return `false` so recording continues uninterrupted.
        pub(super) fn is_closed(&self) -> bool {
            let Some(api) = api() else { return false };
            unsafe {
                if (api.connection_has_error)(self.conn.as_ptr()) != 0 {
                    return false;
                }
                let cookie = (api.get_window_attributes)(self.conn.as_ptr(), self.window_id);
                let mut err: *mut XcbGenericError = std::ptr::null_mut();
                let reply = (api.get_window_attributes_reply)(self.conn.as_ptr(), cookie, &mut err);
                if reply.is_null() {
                    if !err.is_null() {
                        let code = (*err).error_code;
                        libc::free(err as *mut c_void);
                        return code == XCB_BAD_WINDOW;
                    }
                    return false;
                }
                let map_state = (*reply).map_state;
                libc::free(reply as *mut c_void);
                if map_state != XCB_MAP_STATE_UNMAPPED || self.wm_state_atom == 0 {
                    return false;
                }
                let prop_cookie = (api.get_property)(
                    self.conn.as_ptr(),
                    0,
                    self.window_id,
                    self.wm_state_atom,
                    0,
                    0,
                    2,
                );
                let mut prop_err: *mut XcbGenericError = std::ptr::null_mut();
                let prop_reply =
                    (api.get_property_reply)(self.conn.as_ptr(), prop_cookie, &mut prop_err);
                if prop_reply.is_null() {
                    if !prop_err.is_null() {
                        let code = (*prop_err).error_code;
                        libc::free(prop_err as *mut c_void);
                        return code == XCB_BAD_WINDOW;
                    }
                    return false;
                }
                let prop_type = (*prop_reply).type_;
                let prop_format = (*prop_reply).format;
                let byte_len = (api.get_property_value_length)(prop_reply);
                if prop_type == 0 || prop_format != 32 || byte_len < 4 {
                    libc::free(prop_reply as *mut c_void);
                    return true;
                }
                let val_ptr = (api.get_property_value)(prop_reply) as *const u32;
                let state = if val_ptr.is_null() {
                    WM_STATE_WITHDRAWN
                } else {
                    std::ptr::read_unaligned(val_ptr)
                };
                libc::free(prop_reply as *mut c_void);
                state == WM_STATE_WITHDRAWN
            }
        }
    }

    impl Drop for X11WindowWatch {
        fn drop(&mut self) {
            if let Some(api) = api() {
                unsafe { (api.disconnect)(self.conn.as_ptr()) };
            }
        }
    }
}

fn portal_disconnect_message(session_closed: bool) -> String {
    portal_disconnect_message_for_locale(session_closed, crate::interface_is_english())
}

fn portal_disconnect_message_for_locale(session_closed: bool, english: bool) -> String {
    match (session_closed, english) {
        (true, true) => "Screen sharing ended.".into(),
        (true, false) => "屏幕共享已结束".into(),
        (false, true) => "The screen sharing stream ended unexpectedly.".into(),
        (false, false) => "屏幕共享数据流意外中断".into(),
    }
}

fn unexpected_recorder_exit(status: std::process::ExitStatus) -> String {
    unexpected_recorder_exit_for_locale(&status, crate::interface_is_english())
}

fn unexpected_recorder_exit_for_locale(status: &dyn std::fmt::Display, english: bool) -> String {
    if english {
        format!("The recorder exited unexpectedly ({status}).")
    } else {
        format!("录制进程意外退出（{status}）")
    }
}

fn unexpected_recorder_error(error: &std::io::Error) -> String {
    unexpected_recorder_error_for_locale(error, crate::interface_is_english())
}

fn unexpected_recorder_error_for_locale(error: &dyn std::fmt::Display, english: bool) -> String {
    if english {
        format!("The recorder exited unexpectedly. {error}")
    } else {
        format!("录制进程意外退出：{error}")
    }
}

fn stop_screencast_error(error: &dyn std::fmt::Display, english: bool) -> String {
    if english {
        format!("Couldn’t stop screen sharing. {error}")
    } else {
        format!("停止 ScreenCast 失败：{error}")
    }
}

fn notify_ffmpeg_stop_error(error: &dyn std::fmt::Display, english: bool) -> String {
    if english {
        format!("Couldn’t stop ffmpeg. {error}")
    } else {
        format!("通知 ffmpeg 停止失败：{error}")
    }
}

fn wait_ffmpeg_error(error: &dyn std::fmt::Display, english: bool) -> String {
    if english {
        format!("ffmpeg didn’t finish saving the recording. {error}")
    } else {
        format!("等待 ffmpeg 收尾失败：{error}")
    }
}

fn ffmpeg_finalize_error(status: &dyn std::fmt::Display, detail: &str, english: bool) -> String {
    if english {
        if detail.is_empty() {
            format!("ffmpeg couldn’t finish the recording ({status}).")
        } else {
            format!("ffmpeg couldn’t finish the recording ({status}). {detail}")
        }
    } else {
        format!("ffmpeg 收尾失败（{status}） {detail}")
    }
}

fn start_ffmpeg_error(error: &dyn std::fmt::Display, english: bool) -> String {
    if english {
        format!("Couldn’t start ffmpeg. {error}")
    } else {
        format!("启动 ffmpeg 失败：{error}")
    }
}

fn write_first_frame_error(error: &dyn std::fmt::Display, english: bool) -> String {
    if english {
        format!("Couldn’t write the first frame. {error}")
    } else {
        format!("写入首帧失败：{error}")
    }
}

fn write_screen_frame_error(error: &dyn std::fmt::Display, english: bool) -> String {
    if english {
        format!("Couldn’t write the screen capture. {error}")
    } else {
        format!("写入屏幕画面失败：{error}")
    }
}

/// 停止策略：x11grab 写 `q`；portal rawvideo 靠关闭 stdin EOF。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopKind {
    FfmpegQuit,
    StdinEof,
}

/// portal 路径持有的句柄（停录时 stop + 打断写帧线程）。
pub struct PortalHandle {
    video_recorder: PortalRecorder,
    stop_flag: Arc<AtomicBool>,
    pump: thread::JoinHandle<Result<(), String>>,
}

/// 一次已启动的 Linux 录制（ffmpeg 子进程 + 可选 portal）。
pub struct ActiveRecording {
    pub child: Child,
    pub stop_kind: StopKind,
    pub portal: Option<PortalHandle>,
    x11_window: Option<x11_watch::X11WindowWatch>,
    diagnostic: std::sync::mpsc::Receiver<String>,
}

impl ActiveRecording {
    pub fn exit_reason(&mut self) -> Option<String> {
        // When Portal sharing ends or its stream drops, pump closes FFmpeg stdin and FFmpeg
        // normally exits 0 within ~50-150 ms. Check pump completion before treating a clean 0
        // exit as an unexpected encoder crash, while preserving non-zero failures like ENOSPC.
        if let Some(portal) = self.portal.as_ref().filter(|p| p.pump.is_finished()) {
            let reason = portal_disconnect_message(portal.video_recorder.is_session_closed());
            return match self.child.try_wait() {
                Ok(Some(status)) if !status.success() => Some(unexpected_recorder_exit(status)),
                _ => Some(reason),
            };
        }
        match self.child.try_wait() {
            Ok(Some(status)) => Some(unexpected_recorder_exit(status)),
            Ok(None) if self.x11_window.as_ref().is_some_and(|w| w.is_closed()) => {
                Some(crate::ui_text("被录制的窗口已关闭", "The recorded window was closed.").into())
            }
            Ok(None) => None,
            Err(error) => Some(unexpected_recorder_error(&error)),
        }
    }

    /// 优雅停止：portal 先停 PipeWire 泵，再 EOF/quit ffmpeg。
    pub fn stop(mut self) -> Result<(), String> {
        let english = crate::interface_is_english();
        let mut stop_error = None;
        let mut pump = None;
        let mut was_session_closed = false;
        if let Some(portal) = self.portal.take() {
            was_session_closed = portal.video_recorder.is_session_closed();
            portal.stop_flag.store(true, Ordering::SeqCst);
            if let Err(error) = portal.video_recorder.stop() {
                stop_error = Some(stop_screencast_error(&error, english));
            }
            pump = Some(portal.pump);
        }
        match self.stop_kind {
            StopKind::FfmpegQuit => {
                if let Some(mut stdin) = self.child.stdin.take() {
                    if let Err(error) = stdin.write_all(b"q\n") {
                        stop_error.get_or_insert_with(|| notify_ffmpeg_stop_error(&error, english));
                    }
                }
            }
            StopKind::StdinEof => {
                // stdin 已交给写帧线程；再保险关一次（若仍在）
                drop(self.child.stdin.take());
            }
        }
        // Wait for ffmpeg before joining: a blocked pipe write needs the child
        // to exit (or time out) before it can return.
        let status = wait_for_child(&mut self.child, Duration::from_secs(45), english)
            .map_err(|e| wait_ffmpeg_error(&e, english))?;
        if let Some(pump) = pump {
            if let Err(error) = pump.join().unwrap_or_else(|_| {
                Err(if english {
                    "Video capture stopped unexpectedly.".into()
                } else {
                    "写帧线程异常退出".into()
                })
            }) {
                if was_session_closed {
                    stop_error
                        .get_or_insert_with(|| portal_disconnect_message_for_locale(true, english));
                } else {
                    stop_error.get_or_insert(error);
                }
            }
        }
        if !status.success() {
            let detail = exit_diagnostic(&self.diagnostic);
            return Err(ffmpeg_finalize_error(&status, &detail, english));
        }
        stop_error.map_or(Ok(()), Err)
    }
}

impl Drop for ActiveRecording {
    fn drop(&mut self) {
        if let Some(portal) = self.portal.take() {
            portal.stop_flag.store(true, Ordering::SeqCst);
            let _ = portal.video_recorder.stop();
        }
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn wait_for_child(
    child: &mut Child,
    timeout: Duration,
    english: bool,
) -> Result<std::process::ExitStatus, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if english {
                "ffmpeg took too long to finish.".into()
            } else {
                "ffmpeg 收尾超时".into()
            });
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// 启动录制：后端由 [`pick_recording_backend`] 决定（Wayland 会话优先 portal）。
///
/// `target_id` 在 x11grab 路径生效；portal 路径由桌面选择器挑窗口或屏幕，
/// 并按 `include_cursor` 向门户请求对应的光标模式。
pub fn start_recording(
    target_id: u32,
    include_cursor: bool,
    record_system_audio: bool,
    record_microphone: bool,
    output: &Path,
) -> Result<(ActiveRecording, Option<String>), String> {
    ensure_ffmpeg()?;
    let audio_inputs = selected_audio_inputs(record_system_audio, record_microphone)?;
    match pick_recording_backend()? {
        RecordingBackend::Portal => {
            let active = start_portal_recording(include_cursor, &audio_inputs, output)?;
            Ok((active, None))
        }
        RecordingBackend::X11Grab { .. } => {
            let active = start_x11_recording(target_id, include_cursor, &audio_inputs, output)?;
            Ok((active, None))
        }
    }
}

fn spawn_encoder(
    mut cmd: Command,
    output: &Path,
) -> Result<(Child, std::sync::mpsc::Receiver<String>), String> {
    // Flush completed keyframe groups, so ffmpeg need not write one final index
    // for an hours-long session. Keep AAC timing when its first packet is late.
    cmd.args([
        "-g",
        "60",
        "-movflags",
        "+frag_keyframe+delay_moov+default_base_moof",
        "-flush_packets",
        "1",
        "-loglevel",
        "error",
        "-nostats",
    ])
    .arg(output)
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
    // X11 capture can continue even after its stdin reaches EOF. Ask ffmpeg to
    // close the file if the parent dies, also covering the race before prctl.
    protect_output(&mut cmd, output);
    let parent = std::process::id();
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0
                || libc::getppid() as u32 != parent
            {
                return Err(std::io::Error::from_raw_os_error(libc::ECHILD));
            }
            Ok(())
        });
    }
    // On Linux the parent-death signal is tied to the *spawning thread*.
    // A short-lived Tauri worker must not own ffmpeg. Keep its parent alive
    // draining diagnostics until the child exits.
    let (ready, receiver) = std::sync::mpsc::sync_channel(1);
    let (log, diagnostic) = std::sync::mpsc::sync_channel(1);
    thread::spawn(move || match cmd.spawn() {
        Ok(mut child) => {
            let stderr = child.stderr.take();
            let _ = ready.send(Ok(child));
            if let Some(stderr) = stderr {
                let _ = log.send(read_diagnostic_tail(stderr));
            }
        }
        Err(error) => {
            let _ = ready.send(Err(start_ffmpeg_error(
                &error,
                crate::interface_is_english(),
            )));
        }
    });
    let child = receiver.recv().map_err(|_| {
        crate::ui_text("ffmpeg 启动线程意外退出", "ffmpeg stopped during startup.").to_string()
    })??;
    Ok((child, diagnostic))
}

fn start_x11_recording(
    target_id: u32,
    include_cursor: bool,
    audio_inputs: &[AudioInput],
    output: &Path,
) -> Result<ActiveRecording, String> {
    let grab_args = build_ffmpeg_grab_args(target_id, include_cursor)?;
    let x11_window =
        x11_display().and_then(|display| x11_watch::X11WindowWatch::connect(&display, target_id));
    let origin_offset = wallclock_origin_offset();
    let mut command = Command::new("ffmpeg");
    command.args(build_x11_encoder_args(
        &grab_args,
        audio_inputs,
        origin_offset.as_deref(),
    ));
    let (child, diagnostic) = spawn_encoder(command, output)?;
    Ok(ActiveRecording {
        child,
        stop_kind: StopKind::FfmpegQuit,
        portal: None,
        x11_window,
        diagnostic,
    })
}

fn start_portal_recording(
    include_cursor: bool,
    audio_inputs: &[AudioInput],
    output: &Path,
) -> Result<ActiveRecording, String> {
    portal_screencast_available()?;

    // 直接触发门户选择器（支持窗口与屏幕）并连接 PipeWire，不依赖 XWayland / Monitor::all。
    let (video_recorder, frame_rx) = PortalRecorder::start(include_cursor)?;

    // 等首帧以确定真实分辨率（门户裁剪/缩放由用户实际选中的窗口或屏幕决定）
    let first = frame_rx
        .recv_timeout(Duration::from_secs(90))
        .map_err(|err| {
            let closed = video_recorder.is_session_closed();
            let _ = video_recorder.stop();
            match err {
                std::sync::mpsc::RecvTimeoutError::Disconnected => {
                    portal_disconnect_message(closed)
                }
                std::sync::mpsc::RecvTimeoutError::Timeout => crate::ui_text(
                    "等待 ScreenCast 画面超时（请在弹窗中选择屏幕/窗口并允许共享）",
                    "Screen sharing didn’t start in time. Choose a screen or window in the dialog and allow sharing.",
                )
                .to_string(),
            }
        })?;

    let width = first.width & !1;
    let height = first.height & !1;
    if width < 2 || height < 2 {
        let _ = video_recorder.stop();
        return Err(crate::ui_text(
            "ScreenCast 画面尺寸无效",
            "Screen sharing sent a frame with an invalid size.",
        )
        .into());
    }

    let origin_offset = wallclock_origin_offset();
    let mut command = Command::new("ffmpeg");
    command.args(build_portal_encoder_args(
        width,
        height,
        audio_inputs,
        origin_offset.as_deref(),
    ));
    let (mut child, diagnostic) = spawn_encoder(command, output).inspect_err(|_| {
        let _ = video_recorder.stop();
    })?;
    let mut stdin = child.stdin.take().ok_or_else(|| {
        crate::ui_text("ffmpeg stdin 不可用", "Couldn’t send commands to ffmpeg.").to_string()
    })?;

    let stop_flag = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop_flag);
    let session_closed = video_recorder.session_closed_flag();

    let mut latest = fit_frame(first, width, height)
        .and_then(|frame| {
            stdin.write_all(&frame)?;
            Ok(frame)
        })
        .map_err(|error| {
            let _ = video_recorder.stop();
            let _ = child.kill();
            let _ = child.wait();
            write_first_frame_error(&error, crate::interface_is_english())
        })?;

    let pump = thread::spawn(move || {
        let mut written = Instant::now();
        let write = |input: &mut std::process::ChildStdin, frame: &[u8]| {
            input
                .write_all(frame)
                .map_err(|e| write_screen_frame_error(&e, crate::interface_is_english()))
        };
        while !flag.load(Ordering::SeqCst) {
            match frame_rx.recv_timeout(Duration::from_millis(500)) {
                Ok(frame) => {
                    latest = fit_frame(frame, width, height).map_err(|e| e.to_string())?;
                }
                // Keep the video clock and fragments advancing on a static desktop.
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
                    if !flag.load(Ordering::SeqCst) =>
                {
                    if written.elapsed() > Duration::from_millis(33) {
                        let _ = write(&mut stdin, &latest);
                    }
                    return Err(portal_disconnect_message(
                        session_closed.load(Ordering::SeqCst),
                    ));
                }
                Err(_) => break,
            }
            write(&mut stdin, &latest)?;
            written = Instant::now();
        }
        if written.elapsed() > Duration::from_millis(33) {
            write(&mut stdin, &latest)?;
        }
        Ok(()) // dropping stdin signals EOF to ffmpeg
    });

    Ok(ActiveRecording {
        child,
        stop_kind: StopKind::StdinEof,
        portal: Some(PortalHandle {
            video_recorder,
            stop_flag,
            pump,
        }),
        x11_window: None,
        diagnostic,
    })
}

/// Maintain the rawvideo dimensions negotiated on the first frame across resizes.
fn fit_frame(frame: PortalFrame, dst_w: u32, dst_h: u32) -> std::io::Result<Vec<u8>> {
    let PortalFrame {
        width: src_w,
        height: src_h,
        mut raw,
    } = frame;
    let invalid = || {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            crate::ui_text("画面数据不完整", "A video frame was incomplete."),
        )
    };
    let len = (src_w as usize)
        .checked_mul(src_h as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(invalid)?;
    if len == 0 || raw.len() < len {
        return Err(invalid());
    }
    if (src_w & !1) == dst_w && (src_h & !1) == dst_h {
        let stride = src_w as usize * 4;
        let row = dst_w as usize * 4;
        if stride != row {
            for y in 1..dst_h as usize {
                raw.copy_within(y * stride..y * stride + row, y * row);
            }
        }
        raw.truncate(row * dst_h as usize);
        return Ok(raw);
    }
    let frame = image::RgbaImage::from_raw(src_w, src_h, raw).ok_or_else(invalid)?;
    Ok(
        image::imageops::resize(&frame, dst_w, dst_h, image::imageops::FilterType::Triangle)
            .into_raw(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn odd_and_resized_frames_keep_the_original_pipe_dimensions() {
        let odd = PortalFrame {
            width: 3,
            height: 3,
            raw: (0..36).collect(),
        };
        assert_eq!(
            fit_frame(odd, 2, 2).unwrap(),
            [0, 1, 2, 3, 4, 5, 6, 7, 12, 13, 14, 15, 16, 17, 18, 19]
        );
        let resized = PortalFrame {
            width: 6,
            height: 4,
            raw: vec![255; 96],
        };
        assert_eq!(fit_frame(resized, 2, 2).unwrap(), vec![255; 16]);
        let partial = PortalFrame {
            width: 2,
            height: 2,
            raw: vec![0; 15],
        };
        assert!(fit_frame(partial, 2, 2).is_err());
    }

    // env mutations must be serialized across tests
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn restore_env(
        old_w: Option<std::ffi::OsString>,
        old_d: Option<std::ffi::OsString>,
        old_s: Option<std::ffi::OsString>,
    ) {
        unsafe {
            match old_w {
                Some(v) => std::env::set_var("WAYLAND_DISPLAY", v),
                None => std::env::remove_var("WAYLAND_DISPLAY"),
            }
            match old_d {
                Some(v) => std::env::set_var("DISPLAY", v),
                None => std::env::remove_var("DISPLAY"),
            }
            match old_s {
                Some(v) => std::env::set_var("XDG_SESSION_TYPE", v),
                None => std::env::remove_var("XDG_SESSION_TYPE"),
            }
        }
    }

    #[test]
    fn display_label_prefers_wayland_without_x11() {
        let _guard = ENV_LOCK.lock().unwrap();
        let old_w = std::env::var_os("WAYLAND_DISPLAY");
        let old_d = std::env::var_os("DISPLAY");
        let old_s = std::env::var_os("XDG_SESSION_TYPE");
        unsafe {
            std::env::set_var("WAYLAND_DISPLAY", "wayland-0");
            std::env::remove_var("DISPLAY");
        }
        assert_eq!(display_server_label(), "Wayland");
        assert!(is_wayland_session());
        restore_env(old_w, old_d, old_s);
    }

    #[test]
    fn x11_display_prefers_x11grab_not_portal() {
        let _guard = ENV_LOCK.lock().unwrap();
        let old_w = std::env::var_os("WAYLAND_DISPLAY");
        let old_d = std::env::var_os("DISPLAY");
        let old_s = std::env::var_os("XDG_SESSION_TYPE");
        unsafe {
            std::env::remove_var("WAYLAND_DISPLAY");
            std::env::set_var("DISPLAY", ":3");
            std::env::remove_var("XDG_SESSION_TYPE");
        }
        assert!(!is_wayland_session());
        assert_eq!(
            pick_recording_backend(),
            Ok(RecordingBackend::X11Grab {
                xwayland_only: false
            })
        );
        assert_eq!(display_server_label(), "X11");
        restore_env(old_w, old_d, old_s);
    }

    /// `export WAYLAND_DISPLAY=` 这类空值不算 Wayland：X11 桌面上照样走 x11grab、能滚动长截图
    #[test]
    fn empty_wayland_display_is_still_an_x11_session() {
        let _guard = ENV_LOCK.lock().unwrap();
        let old_w = std::env::var_os("WAYLAND_DISPLAY");
        let old_d = std::env::var_os("DISPLAY");
        let old_s = std::env::var_os("XDG_SESSION_TYPE");
        unsafe {
            std::env::set_var("WAYLAND_DISPLAY", "");
            std::env::set_var("DISPLAY", ":3");
            std::env::set_var("XDG_SESSION_TYPE", "");
        }
        assert!(!is_wayland_session());
        assert_eq!(display_server_label(), "X11");
        assert_eq!(
            pick_recording_backend(),
            Ok(RecordingBackend::X11Grab {
                xwayland_only: false
            })
        );
        restore_env(old_w, old_d, old_s);
    }

    #[test]
    fn empty_display_is_no_x11() {
        let _guard = ENV_LOCK.lock().unwrap();
        let old_w = std::env::var_os("WAYLAND_DISPLAY");
        let old_d = std::env::var_os("DISPLAY");
        let old_s = std::env::var_os("XDG_SESSION_TYPE");
        unsafe {
            std::env::remove_var("WAYLAND_DISPLAY");
            std::env::set_var("DISPLAY", "");
            std::env::remove_var("XDG_SESSION_TYPE");
        }
        assert_eq!(x11_display(), None);
        assert_eq!(display_server_label(), "unknown");
        assert!(pick_recording_backend().is_err());
        restore_env(old_w, old_d, old_s);
    }

    #[test]
    fn xwayland_session_is_not_treated_as_plain_x11() {
        let _guard = ENV_LOCK.lock().unwrap();
        let old_w = std::env::var_os("WAYLAND_DISPLAY");
        let old_d = std::env::var_os("DISPLAY");
        let old_s = std::env::var_os("XDG_SESSION_TYPE");
        unsafe {
            std::env::set_var("WAYLAND_DISPLAY", "wayland-0");
            std::env::set_var("DISPLAY", ":0");
            std::env::set_var("XDG_SESSION_TYPE", "wayland");
        }
        assert!(is_wayland_session());
        assert_eq!(display_server_label(), "Wayland (XWayland available)");
        // 有门户就走门户，没门户退回 x11grab 但必须标记成 xwayland_only——
        // 绝不能等同于普通 X11，否则会静默录出黑屏
        let backend = pick_recording_backend();
        assert_ne!(
            backend,
            Ok(RecordingBackend::X11Grab {
                xwayland_only: false
            }),
            "Wayland 会话被当成了普通 X11：{backend:?}"
        );
        restore_env(old_w, old_d, old_s);
    }

    #[test]
    fn recording_rejects_missing_display_without_portal_env_gracefully() {
        let _guard = ENV_LOCK.lock().unwrap();
        let old_w = std::env::var_os("WAYLAND_DISPLAY");
        let old_d = std::env::var_os("DISPLAY");
        let old_s = std::env::var_os("XDG_SESSION_TYPE");
        unsafe {
            std::env::set_var("WAYLAND_DISPLAY", "wayland-0");
            std::env::remove_var("DISPLAY");
            std::env::set_var("XDG_SESSION_TYPE", "wayland");
        }
        // 无真实门户会话时：应得到明确错误（portal 探测或 ffmpeg），而不是 panic
        let result = recording_available();
        if let Err(err) = result {
            assert!(
                err.contains("DISPLAY")
                    || err.contains("Wayland")
                    || err.contains("portal")
                    || err.contains("ScreenCast")
                    || err.contains("D-Bus")
                    || err.contains("ffmpeg"),
                "unexpected: {err}"
            );
        }
        restore_env(old_w, old_d, old_s);
    }

    fn sample_grab_args() -> Vec<String> {
        vec![
            "-thread_queue_size".into(),
            "512".into(),
            "-probesize".into(),
            "32".into(),
            "-analyzeduration".into(),
            "0".into(),
            "-use_wallclock_as_timestamps".into(),
            "1".into(),
            "-f".into(),
            "x11grab".into(),
            "-framerate".into(),
            "30".into(),
            "-video_size".into(),
            "640x360".into(),
            "-i".into(),
            ":0.0+60,60".into(),
        ]
    }

    #[test]
    fn x11_encoder_args_with_zero_audio_aligns_wallclock_without_audio_streams() {
        let origin = "-1797433500.123456";
        let args = build_x11_encoder_args(&sample_grab_args(), &[], Some(origin));
        assert!(!args.iter().any(|arg| arg == "-start_at_zero"));
        assert_eq!(
            args,
            vec![
                "-n",
                "-copyts",
                "-itsoffset",
                origin,
                "-thread_queue_size",
                "512",
                "-probesize",
                "32",
                "-analyzeduration",
                "0",
                "-use_wallclock_as_timestamps",
                "1",
                "-f",
                "x11grab",
                "-framerate",
                "30",
                "-video_size",
                "640x360",
                "-i",
                ":0.0+60,60",
                "-vf",
                "fps=30:start_time=0",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-pix_fmt",
                "yuv420p",
                "-crf",
                "23",
                "-map",
                "0:v:0",
            ]
        );
    }

    #[test]
    fn x11_encoder_args_with_one_audio_shares_itsoffset_and_pads_first_pts_zero() {
        let origin = "-1797433500.123456";
        let audio = [AudioInput {
            source: "virtual_speaker.monitor".into(),
        }];
        let args = build_x11_encoder_args(&sample_grab_args(), &audio, Some(origin));
        assert!(!args.iter().any(|arg| arg == "-start_at_zero"));
        assert_eq!(
            args,
            vec![
                "-n",
                "-copyts",
                "-itsoffset",
                origin,
                "-thread_queue_size",
                "512",
                "-probesize",
                "32",
                "-analyzeduration",
                "0",
                "-use_wallclock_as_timestamps",
                "1",
                "-f",
                "x11grab",
                "-framerate",
                "30",
                "-video_size",
                "640x360",
                "-i",
                ":0.0+60,60",
                "-itsoffset",
                origin,
                "-thread_queue_size",
                "512",
                "-probesize",
                "32",
                "-analyzeduration",
                "0",
                "-fragment_size",
                "3840",
                "-f",
                "pulse",
                "-i",
                "virtual_speaker.monitor",
                "-vf",
                "fps=30:start_time=0",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-pix_fmt",
                "yuv420p",
                "-crf",
                "23",
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-af",
                "aresample=async=1:first_pts=0",
                "-c:a",
                "aac",
                "-b:a",
                "160k",
            ]
        );
    }

    #[test]
    fn x11_and_portal_encoder_args_with_two_audio_inputs_resample_each_before_amix() {
        let origin = "-1797433500.654321";
        let audio = [
            AudioInput {
                source: "virtual_speaker.monitor".into(),
            },
            AudioInput {
                source: "virtual_mic".into(),
            },
        ];
        let x11_args = build_x11_encoder_args(&sample_grab_args(), &audio, Some(origin));
        assert!(!x11_args.iter().any(|arg| arg == "-start_at_zero"));
        assert_eq!(
            x11_args.iter().filter(|arg| arg.as_str() == origin).count(),
            3
        );
        let expected_filter = "[1:a:0]aresample=async=1:first_pts=0[a1];[2:a:0]aresample=async=1:first_pts=0[a2];[a1][a2]amix=inputs=2:duration=longest:dropout_transition=0[mixed]";
        assert!(x11_args
            .windows(2)
            .any(|w| w == ["-filter_complex", expected_filter]));
        assert!(x11_args.windows(2).any(|w| w == ["-map", "[mixed]"]));

        let portal_args = build_portal_encoder_args(480, 270, &audio, Some(origin));
        assert!(portal_args
            .windows(4)
            .any(|w| w == ["-itsoffset", origin, "-thread_queue_size", "512"]));
        assert!(portal_args.windows(2).any(|w| w == ["-i", "pipe:0"]));
        assert!(portal_args
            .windows(2)
            .any(|w| w == ["-vf", "fps=30:start_time=0"]));
        assert!(portal_args
            .windows(2)
            .any(|w| w == ["-filter_complex", expected_filter]));
        assert_eq!(portal_args.last().map(String::as_str), Some("-shortest"));
    }

    #[test]
    fn stop_and_runtime_errors_format_clean_english_without_chinese_leaks() {
        fn has_han(text: &str) -> bool {
            text.chars().any(|c| ('\u{3400}'..='\u{9FFF}').contains(&c))
        }

        struct LocaleReset(bool);
        impl Drop for LocaleReset {
            fn drop(&mut self) {
                crate::INTERFACE_ENGLISH.store(self.0, Ordering::Relaxed);
            }
        }

        assert_eq!(
            portal_disconnect_message_for_locale(true, false),
            "屏幕共享已结束"
        );
        assert_eq!(
            portal_disconnect_message_for_locale(true, true),
            "Screen sharing ended."
        );
        assert_eq!(
            portal_disconnect_message_for_locale(false, false),
            "屏幕共享数据流意外中断"
        );
        assert_eq!(
            portal_disconnect_message_for_locale(false, true),
            "The screen sharing stream ended unexpectedly."
        );

        assert_eq!(
            unexpected_recorder_exit_for_locale(&"signal: 9 (SIGKILL)", false),
            "录制进程意外退出（signal: 9 (SIGKILL)）"
        );
        assert_eq!(
            unexpected_recorder_exit_for_locale(&"signal: 9 (SIGKILL)", true),
            "The recorder exited unexpectedly (signal: 9 (SIGKILL))."
        );
        assert_eq!(
            unexpected_recorder_error_for_locale(&"ECHILD", false),
            "录制进程意外退出：ECHILD"
        );
        assert_eq!(
            unexpected_recorder_error_for_locale(&"ECHILD", true),
            "The recorder exited unexpectedly. ECHILD"
        );

        assert_eq!(
            ffmpeg_finalize_error(&"signal: 9 (SIGKILL)", "", false),
            "ffmpeg 收尾失败（signal: 9 (SIGKILL)） "
        );
        assert_eq!(
            ffmpeg_finalize_error(&"signal: 9 (SIGKILL)", "", true),
            "ffmpeg couldn’t finish the recording (signal: 9 (SIGKILL))."
        );
        assert_eq!(
            ffmpeg_finalize_error(&"exit status: 1", "No space left on device", true),
            "ffmpeg couldn’t finish the recording (exit status: 1). No space left on device"
        );

        for formatted in [
            stop_screencast_error(&"D-Bus closed", true),
            notify_ffmpeg_stop_error(&"Broken pipe", true),
            wait_ffmpeg_error(&"ffmpeg took too long to finish.", true),
            start_ffmpeg_error(&"No such file", true),
            write_first_frame_error(&"A video frame was incomplete.", true),
            write_screen_frame_error(&"Broken pipe", true),
        ] {
            assert!(!has_han(&formatted), "Chinese leaked in: {formatted}");
        }

        // End-to-end ActiveRecording::exit_reason() + ActiveRecording::stop() under INTERFACE_ENGLISH=true
        // when child is killed by SIGKILL (reproducing Challenger 2's live watchdog failure path).
        let _guard = ENV_LOCK.lock().unwrap();
        let _reset = LocaleReset(crate::INTERFACE_ENGLISH.swap(true, Ordering::Relaxed));

        let mut killed_child = Command::new("/bin/sh")
            .args(["-c", "sleep 30"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        killed_child.kill().unwrap();
        let _ = killed_child.wait();

        let (diag_tx, diag_rx) = std::sync::mpsc::sync_channel(1);
        drop(diag_tx);
        let mut active = ActiveRecording {
            child: killed_child,
            stop_kind: StopKind::FfmpegQuit,
            portal: None,
            x11_window: None,
            diagnostic: diag_rx,
        };
        let exit_msg = active.exit_reason().expect("killed child has exit_reason");
        assert!(
            exit_msg.starts_with("The recorder exited unexpectedly ("),
            "unexpected exit_reason: {exit_msg}"
        );
        assert!(
            !has_han(&exit_msg),
            "Chinese leaked in exit_reason: {exit_msg}"
        );

        let stop_msg = active.stop().expect_err("killed child stop returns Err");
        assert!(
            stop_msg.starts_with("ffmpeg couldn’t finish the recording ("),
            "unexpected stop error: {stop_msg}"
        );
        assert!(!has_han(&stop_msg), "Chinese leaked in stop(): {stop_msg}");

        // Also verify wait_for_child timeout under English locale.
        let mut hung = Command::new("/bin/sh")
            .args(["-c", "sleep 30"])
            .spawn()
            .unwrap();
        let timeout_err = wait_for_child(&mut hung, Duration::from_millis(25), true).unwrap_err();
        assert_eq!(timeout_err, "ffmpeg took too long to finish.");
        assert!(!has_han(&timeout_err));
    }
}
