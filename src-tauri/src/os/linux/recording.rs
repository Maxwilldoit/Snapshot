//! Wayland 通过 ScreenCast + PipeWire 取帧，X11 / XWayland 只读目标窗口的
//! XComposite pixmap。两者共用同一条带时间戳的分片 MP4 编码路径。

use crate::recording::child::{exit_diagnostic, protect_output, read_diagnostic_tail};
use fast_image_resize::{
    images::{Image, ImageRef},
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer,
};
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use super::portal::PortalRecorder;
use super::session::{display_server_label, is_wayland_session, x11_display};
use super::x11::{self, WindowCapture};

/// 录制后端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingBackend {
    /// portal ScreenCast + PipeWire → ffmpeg
    Portal,
    /// 无门户时只能录制 XWayland 中真实存在的 X11 窗口。
    X11Window { xwayland_only: bool },
}

/// Wayland 会话可能同时设置 DISPLAY，优先让用户通过门户选择录制目标。
pub fn pick_recording_backend() -> Result<RecordingBackend, String> {
    if is_wayland_session() {
        return match portal_screencast_available() {
            Ok(()) => Ok(RecordingBackend::Portal),
            Err(_) if x11_display().is_some() => Ok(RecordingBackend::X11Window {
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
        return Ok(RecordingBackend::X11Window {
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

fn ffmpeg_launch_error(error: std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::NotFound {
        return crate::ui_text(
            "未找到 ffmpeg，请安装后将它加入 PATH（如 apt install ffmpeg）",
            "Recording needs ffmpeg. Install it (for example, apt install ffmpeg) and make sure it’s on your PATH.",
        )
        .into();
    }
    start_ffmpeg_error(&error, crate::interface_is_english())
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
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .map_err(ffmpeg_launch_error)?;
    match pick_recording_backend()? {
        RecordingBackend::Portal => Ok(()),
        RecordingBackend::X11Window { .. } => x11::available(),
    }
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

fn supports_pulse_input(listing: &str) -> bool {
    listing.lines().any(|line| {
        let mut fields = line.split_whitespace();
        fields.next().is_some_and(|flags| flags.starts_with('D')) && fields.next() == Some("pulse")
    })
}

fn pulse_ffmpeg_available() -> Result<(), String> {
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
    if output.status.success()
        && (supports_pulse_input(&String::from_utf8_lossy(&output.stdout))
            || supports_pulse_input(&String::from_utf8_lossy(&output.stderr)))
    {
        Ok(())
    } else {
        Err(crate::ui_text(
            "当前 ffmpeg 未编译 PulseAudio 输入支持",
            "This ffmpeg build can’t record from PulseAudio.",
        )
        .into())
    }
}

fn system_audio_source(sources: &[String]) -> Result<String, String> {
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
    if sources.iter().any(|source| source == &monitor) {
        Ok(monitor)
    } else {
        Err(crate::ui_text(
            "默认播放设备没有可录制的 monitor 输入",
            "The audio output device can’t be recorded (no monitor source).",
        )
        .into())
    }
}

fn microphone_source(sources: &[String]) -> Result<String, String> {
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
    if sources.iter().any(|item| item == &source) {
        Ok(source)
    } else {
        Err(crate::ui_text(
            "默认麦克风没有可录制的 PulseAudio/PipeWire 输入",
            "The microphone isn’t available through PulseAudio or PipeWire.",
        )
        .into())
    }
}

#[derive(Default)]
pub(super) struct AudioDevices {
    pub(super) system: Option<String>,
    pub(super) microphone: Option<String>,
    warning: Option<String>,
}

// Use the same snapshot for capability checks and device selection within
// each request. Never cache a default source across recordings.
pub(super) fn audio_devices(system: bool, microphone: bool) -> AudioDevices {
    let mut devices = AudioDevices::default();
    if !system && !microphone {
        return devices;
    }
    let sources = match pulse_ffmpeg_available().and_then(|_| pulse_sources()) {
        Ok(sources) => sources,
        Err(error) => {
            devices.warning = Some(error);
            return devices;
        }
    };
    if system {
        match system_audio_source(&sources) {
            Ok(name) => devices.system = Some(name),
            Err(error) => devices.warning = Some(error),
        }
    }
    if microphone {
        match microphone_source(&sources) {
            Ok(name) => devices.microphone = Some(name),
            Err(error) => {
                devices.warning = Some(match devices.warning {
                    Some(system_error) => format!("{system_error} {error}"),
                    None => error,
                })
            }
        }
    }
    devices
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
    let mut args = Vec::with_capacity(inputs.len() * 11);
    for input in inputs {
        if let Some(offset) = origin_offset {
            args.extend(["-itsoffset".into(), offset.into()]);
        }
        args.extend([
            "-thread_queue_size".into(),
            "512".into(),
            // Pulse already describes the PCM stream. Waiting for its first
            // packet here can block the video pipe for seconds on idle sinks.
            "-nofind_stream_info".into(),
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

const VIDEO_FPS: u32 = 30;
const FRAME_PERIOD: Duration = Duration::from_nanos(1_000_000_000 / VIDEO_FPS as u64);

// FFmpeg can block on the first packets from a sleeping Pulse device.
// Buffer up to two seconds of timestamped video for small windows, using
// at most the same space as the normal four raw frames at 1080p.
fn video_queue_size(width: u32, height: u32, with_audio: bool) -> u64 {
    const BASE_FRAMES: u64 = 4;
    const PIXEL_BUDGET: u64 = BASE_FRAMES * 1920 * 1080;
    if !with_audio {
        return BASE_FRAMES;
    }
    let pixels = u64::from(width) * u64::from(height);
    (PIXEL_BUDGET / pixels).clamp(BASE_FRAMES, u64::from(2 * VIDEO_FPS))
}

fn build_video_encoder_args(
    pixel_format: &str,
    width: u32,
    height: u32,
    audio_inputs: &[AudioInput],
    origin_offset: Option<&str>,
) -> Vec<String> {
    let mut args = vec!["-n".into()];
    // Audio and video need a shared clock. For video alone let FFmpeg start
    // at the first packet so encoder startup isn't padded with frozen frames.
    if let Some(offset) = origin_offset.filter(|_| !audio_inputs.is_empty()) {
        args.extend(["-copyts".into(), "-itsoffset".into(), offset.into()]);
    }
    args.extend([
        "-thread_queue_size".into(),
        video_queue_size(width, height, !audio_inputs.is_empty()).to_string(),
        "-probesize".into(),
        "32".into(),
        "-analyzeduration".into(),
        "0".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        pixel_format.into(),
        "-video_size".into(),
        format!("{width}x{height}"),
        "-framerate".into(),
        VIDEO_FPS.to_string(),
        // A live source may deliver 60 fps, 5 fps or only changed frames. Treating
        // every arrival as exactly 1/30 s silently changes video speed vs audio.
        "-use_wallclock_as_timestamps".into(),
        "1".into(),
        "-i".into(),
        "pipe:0".into(),
    ]);
    args.extend(build_audio_input_args(audio_inputs, origin_offset));
    // Convert changed frames once, before fps duplicates frames during quiet
    // periods. Avoid a full set of filter and encoder workers per host CPU.
    args.extend([
        "-filter_threads".into(),
        "2".into(),
        "-vf".into(),
        format!("format=yuv420p,fps={VIDEO_FPS}:start_time=0"),
        "-c:v".into(),
        "libx264".into(),
        "-threads:v".into(),
        "4".into(),
        "-preset".into(),
        "veryfast".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-crf".into(),
        "23".into(),
    ]);
    args.extend(build_mux_args(audio_inputs.len()));
    // 视频通过 stdin 输入。停止时关闭该管道，但 PulseAudio 输入仍是实时流；
    // shortest 让 FFmpeg 在视频 EOF 后结束并封装 MP4，而不是继续等待音频设备。
    if !audio_inputs.is_empty() {
        args.push("-shortest".into());
    }
    args
}

pub(super) struct VideoFrame {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) raw: Vec<u8>,
}

enum FrameSource {
    Window(Box<WindowCapture>),
    Portal {
        frames: mpsc::Receiver<VideoFrame>,
        closed: Arc<AtomicBool>,
    },
}

impl FrameSource {
    fn pixel_format(&self) -> &'static str {
        match self {
            Self::Window(_) => "bgr0",
            Self::Portal { .. } => "rgba",
        }
    }

    fn next_frame(&mut self, next: &mut Instant) -> Result<Option<VideoFrame>, String> {
        match self {
            Self::Window(window) => {
                thread::sleep(next.saturating_duration_since(Instant::now()));
                *next = Instant::now() + FRAME_PERIOD;
                window.frame()
            }
            Self::Portal { frames, closed } => {
                match frames.recv_timeout(Duration::from_millis(500)) {
                    Ok(frame) => Ok(Some(frame)),
                    Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        Err(portal_disconnect_message(closed.load(Ordering::SeqCst)))
                    }
                }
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

pub struct ActiveRecording {
    child: Child,
    portal: Option<PortalRecorder>,
    stop_flag: Arc<AtomicBool>,
    pump: Option<thread::JoinHandle<Result<(), String>>>,
    diagnostic: mpsc::Receiver<String>,
}

impl ActiveRecording {
    pub fn exit_reason(&mut self) -> Option<String> {
        // The actual capture error is returned by stop() after joining the pump.
        // Keep blocking X11 calls off the watchdog's recorder lock.
        match self.child.try_wait() {
            Ok(Some(status)) if !status.success() => Some(unexpected_recorder_exit(status)),
            Ok(_) if self.pump.as_ref().is_some_and(|p| p.is_finished()) => {
                Some(match &self.portal {
                    Some(portal) => portal_disconnect_message(portal.is_session_closed()),
                    None => crate::ui_text("窗口画面采集已停止", "Window capture ended.").into(),
                })
            }
            Ok(Some(status)) => Some(unexpected_recorder_exit(status)),
            Ok(None) => None,
            Err(error) => Some(unexpected_recorder_error(&error)),
        }
    }

    pub fn stop(mut self) -> Result<(), String> {
        let english = crate::interface_is_english();
        self.stop_flag.store(true, Ordering::SeqCst);
        let mut stop_error = None;
        let mut session_closed = false;
        if let Some(recorder) = self.portal.take() {
            session_closed = recorder.is_session_closed();
            if let Err(error) = recorder.stop() {
                stop_error = Some(stop_screencast_error(&error, english));
            }
        }
        // Wait for ffmpeg before joining: a blocked pipe write needs the child
        // to exit (or time out) before it can return.
        let status = wait_for_child(&mut self.child, Duration::from_secs(45), english)
            .map_err(|e| wait_ffmpeg_error(&e, english))?;
        if let Some(pump) = self.pump.take() {
            if let Err(error) = pump.join().unwrap_or_else(|_| {
                Err(if english {
                    "Video capture stopped unexpectedly.".into()
                } else {
                    "写帧线程异常退出".into()
                })
            }) {
                stop_error.get_or_insert_with(|| {
                    if session_closed {
                        portal_disconnect_message_for_locale(true, english)
                    } else {
                        error
                    }
                });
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
        self.stop_flag.store(true, Ordering::SeqCst);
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
/// X11 只录制目标窗口；portal 路径由桌面选择器挑窗口或屏幕，
/// 并按 `include_cursor` 向门户请求对应的光标模式。
pub fn start_recording(
    target_id: u32,
    include_cursor: bool,
    record_system_audio: bool,
    record_microphone: bool,
    output: &Path,
) -> Result<(ActiveRecording, Option<String>), String> {
    let devices = audio_devices(record_system_audio, record_microphone);
    let audio_inputs: Vec<_> = devices
        .system
        .into_iter()
        .chain(devices.microphone)
        .map(|source| AudioInput { source })
        .collect();
    let active = match pick_recording_backend()? {
        RecordingBackend::Portal => start_portal_recording(include_cursor, &audio_inputs, output)?,
        RecordingBackend::X11Window { .. } => {
            start_x11_recording(target_id, include_cursor, &audio_inputs, output)?
        }
    };
    Ok((active, devices.warning))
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
    // Ask ffmpeg to close the file if the parent dies, including the race before prctl.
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
            let _ = ready.send(Err(ffmpeg_launch_error(error)));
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
    let (capture, first) = WindowCapture::start(target_id, include_cursor)?;
    start_stream(
        FrameSource::Window(Box::new(capture)),
        None,
        first,
        audio_inputs,
        output,
    )
}

fn start_portal_recording(
    include_cursor: bool,
    audio_inputs: &[AudioInput],
    output: &Path,
) -> Result<ActiveRecording, String> {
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

    let source = FrameSource::Portal {
        frames: frame_rx,
        closed: video_recorder.session_closed_flag(),
    };
    start_stream(source, Some(video_recorder), first, audio_inputs, output)
}

fn start_stream(
    mut source: FrameSource,
    portal: Option<PortalRecorder>,
    first: VideoFrame,
    audio_inputs: &[AudioInput],
    output: &Path,
) -> Result<ActiveRecording, String> {
    let mut latest = FrameBuffer::new(first)?;
    let origin_offset = wallclock_origin_offset();
    let mut command = Command::new("ffmpeg");
    command.args(build_video_encoder_args(
        source.pixel_format(),
        latest.width,
        latest.height,
        audio_inputs,
        origin_offset.as_deref(),
    ));
    let (mut child, diagnostic) = spawn_encoder(command, output)?;
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(
            crate::ui_text("ffmpeg stdin 不可用", "Couldn’t send frames to ffmpeg.").into(),
        );
    };
    if let Err(error) = stdin.write_all(&latest.bytes) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(write_first_frame_error(
            &error,
            crate::interface_is_english(),
        ));
    }
    let stop_flag = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop_flag);
    let pump = thread::spawn(move || {
        let mut written = Instant::now();
        let mut next = written;
        let mut outcome = Ok(());
        let mut write = |frame: &[u8]| {
            stdin
                .write_all(frame)
                .map_err(|e| write_screen_frame_error(&e, crate::interface_is_english()))
        };
        while !flag.load(Ordering::SeqCst) {
            let frame = source.next_frame(&mut next);
            if flag.load(Ordering::SeqCst) {
                break;
            }
            match frame {
                Ok(Some(frame)) => latest.set(frame)?,
                // Keep timestamps and MP4 fragments advancing without sampling
                // elsewhere when the source is static, hidden or being remapped.
                Ok(None) if written.elapsed() < Duration::from_millis(500) => continue,
                Ok(None) => {}
                Err(error) => {
                    outcome = Err(error);
                    break;
                }
            }
            write(&latest.bytes)?;
            written = Instant::now();
        }
        if written.elapsed() > FRAME_PERIOD {
            write(&latest.bytes)?;
        }
        outcome // dropping stdin flushes the encoder, including on source loss
    });
    Ok(ActiveRecording {
        child,
        portal,
        stop_flag,
        pump: Some(pump),
        diagnostic,
    })
}

/// Maintain the rawvideo dimensions negotiated on the first frame across resizes.
struct FrameBuffer {
    width: u32,
    height: u32,
    bytes: Vec<u8>,
    resizer: Resizer,
}

impl FrameBuffer {
    fn new(first: VideoFrame) -> Result<Self, String> {
        let (width, height) = (first.width & !1, first.height & !1);
        if width < 2 || height < 2 {
            return Err(
                crate::ui_text("录制画面尺寸无效", "The video frame size is invalid.").into(),
            );
        }
        let mut output = Self {
            width,
            height,
            bytes: Vec::new(),
            resizer: Resizer::new(),
        };
        output.set(first)?;
        Ok(output)
    }

    fn set(&mut self, frame: VideoFrame) -> Result<(), String> {
        let (dst_w, dst_h) = (self.width, self.height);
        let VideoFrame {
            width: src_w,
            height: src_h,
            mut raw,
        } = frame;
        let invalid =
            || crate::ui_text("画面数据不完整", "A video frame was incomplete.").to_string();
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
            self.bytes = raw;
            self.resizer.reset_internal_buffers();
            return Ok(());
        }
        // Keep the previous output allocation and the scaler's scratch space.
        // BGR0 has a padding byte instead of alpha. Treat all four channels
        // independently, just like the original triangle filter.
        let src = ImageRef::new(src_w, src_h, &raw, PixelType::U8x4).map_err(|_| invalid())?;
        let mut dst = Image::from_slice_u8(dst_w, dst_h, &mut self.bytes, PixelType::U8x4)
            .map_err(|_| invalid())?;
        let options = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
            .use_alpha(false);
        self.resizer
            .resize(&src, &mut dst, &options)
            .map_err(|_| invalid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn odd_and_resized_frames_keep_the_original_pipe_dimensions() {
        let odd = VideoFrame {
            width: 3,
            height: 3,
            raw: (0..36).collect(),
        };
        let mut buffer = FrameBuffer::new(odd).unwrap();
        assert_eq!(
            buffer.bytes,
            [0, 1, 2, 3, 4, 5, 6, 7, 12, 13, 14, 15, 16, 17, 18, 19]
        );
        let resized = VideoFrame {
            width: 6,
            height: 4,
            raw: vec![255; 96],
        };
        buffer.set(resized).unwrap();
        assert_eq!(buffer.bytes, vec![255; 16]);
        let partial = VideoFrame {
            width: 2,
            height: 2,
            raw: vec![0; 15],
        };
        assert!(buffer.set(partial).is_err());
    }

    #[test]
    fn resized_frames_keep_colors_even_with_zero_x11_padding() {
        let mut buffer = FrameBuffer::new(VideoFrame {
            width: 40,
            height: 24,
            raw: vec![0; 40 * 24 * 4],
        })
        .unwrap();
        let allocation = buffer.bytes.as_ptr();
        for (w, h) in [(25u32, 13u32), (81, 49), (38, 22)] {
            let raw: Vec<_> = (0..w * h)
                .flat_map(|i| [(i * 63) as u8, (i * 17) as u8, (i * 5) as u8, 0])
                .collect();
            let reference = image::imageops::resize(
                &image::RgbaImage::from_raw(w, h, raw.clone()).unwrap(),
                40,
                24,
                image::imageops::FilterType::Triangle,
            );
            buffer
                .set(VideoFrame {
                    width: w,
                    height: h,
                    raw,
                })
                .unwrap();
            assert_eq!(buffer.bytes.as_ptr(), allocation);
            let max_error = buffer
                .bytes
                .iter()
                .zip(reference.as_raw())
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert!(
                max_error <= 2,
                "resize {w}x{h} changed color by {max_error}"
            );
        }
        buffer
            .set(VideoFrame {
                width: 40,
                height: 24,
                raw: vec![5; 40 * 24 * 4],
            })
            .unwrap();
        assert_eq!(buffer.resizer.size_of_internal_buffers(), 0);
    }

    #[test]
    fn video_only_needs_no_pulse_device() {
        let audio = audio_devices(false, false);
        assert!(audio.system.is_none() && audio.microphone.is_none() && audio.warning.is_none());
    }

    #[test]
    fn pulse_capture_requires_an_input_device_in_ffmpeg() {
        assert!(supports_pulse_input("Devices:\n DE pulse  Pulse audio"));
        assert!(supports_pulse_input(" D  pulse  Pulse audio input"));
        assert!(!supports_pulse_input("  E pulse  Pulse audio output"));
        assert!(!supports_pulse_input(" D  alsa   alsa with pulse plugin"));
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
    fn x11_display_prefers_composite_not_portal() {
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
            Ok(RecordingBackend::X11Window {
                xwayland_only: false
            })
        );
        assert_eq!(display_server_label(), "X11");
        restore_env(old_w, old_d, old_s);
    }

    /// `export WAYLAND_DISPLAY=` 这类空值不算 Wayland：X11 桌面上照样走 XComposite、能滚动长截图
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
            Ok(RecordingBackend::X11Window {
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
        // 有门户就走门户，没门户退回 XComposite 但必须标记成 xwayland_only——
        // 绝不能等同于普通 X11，否则会静默录出黑屏
        let backend = pick_recording_backend();
        assert_ne!(
            backend,
            Ok(RecordingBackend::X11Window {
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

    #[test]
    fn audio_startup_queue_is_bounded_by_time_and_frame_size() {
        assert_eq!(video_queue_size(360, 240, false), 4);
        assert_eq!(video_queue_size(360, 240, true), 60);
        assert_eq!(video_queue_size(640, 360, true), 36);
        assert_eq!(video_queue_size(1280, 720, true), 9);
        assert_eq!(video_queue_size(1920, 1080, true), 4);
        assert_eq!(video_queue_size(3840, 2160, true), 4);
    }

    #[test]
    fn x11_encodes_only_supplied_pixels_with_or_without_audio() {
        let origin = "-1797433500.123456";
        for audio in [
            vec![],
            vec![AudioInput {
                source: "virtual_speaker.monitor".into(),
            }],
        ] {
            let args = build_video_encoder_args("bgr0", 640, 360, &audio, Some(origin));
            let queue = if audio.is_empty() { "4" } else { "36" };
            assert!(args.windows(2).any(|w| w == ["-thread_queue_size", queue]));
            assert!(args
                .windows(2)
                .any(|w| w == ["-use_wallclock_as_timestamps", "1"]));
            assert_eq!(args.iter().any(|arg| arg == "-copyts"), !audio.is_empty());
            assert_eq!(
                args.iter().any(|arg| arg == "-itsoffset"),
                !audio.is_empty()
            );
            assert!(args.windows(2).any(|w| w == ["-f", "rawvideo"]));
            assert!(args.windows(2).any(|w| w == ["-i", "pipe:0"]));
            assert!(args.windows(2).any(|w| w == ["-pix_fmt", "bgr0"]));
            assert!(args.windows(2).any(|w| w == ["-video_size", "640x360"]));
            assert!(args
                .windows(2)
                .any(|w| w == ["-vf", "format=yuv420p,fps=30:start_time=0"]));
            assert_eq!(
                args.iter().filter(|arg| arg.as_str() == origin).count(),
                if audio.is_empty() { 0 } else { 1 + audio.len() }
            );
            assert!(!args.iter().any(|arg| arg == "x11grab"));
            assert_eq!(
                args.iter()
                    .filter(|arg| arg.as_str() == "-nofind_stream_info")
                    .count(),
                audio.len()
            );
            assert_eq!(args.iter().any(|arg| arg == "-shortest"), !audio.is_empty());
            assert_eq!(
                args.iter()
                    .any(|arg| arg == "aresample=async=1:first_pts=0"),
                !audio.is_empty()
            );
        }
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
        let x11_args = build_video_encoder_args("bgr0", 640, 360, &audio, Some(origin));
        assert_eq!(
            x11_args
                .iter()
                .filter(|arg| arg.as_str() == "-nofind_stream_info")
                .count(),
            2
        );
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

        let portal_args = build_video_encoder_args("rgba", 480, 270, &audio, Some(origin));
        assert!(portal_args
            .windows(4)
            .any(|w| w == ["-itsoffset", origin, "-thread_queue_size", "60"]));
        assert!(portal_args.windows(2).any(|w| w == ["-i", "pipe:0"]));
        assert!(portal_args
            .windows(2)
            .any(|w| w == ["-vf", "format=yuv420p,fps=30:start_time=0"]));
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
            stop_flag: Arc::new(AtomicBool::new(false)),
            portal: None,
            pump: None,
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
