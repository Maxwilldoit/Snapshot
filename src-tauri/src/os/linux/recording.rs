//! Wayland 通过 ScreenCast + PipeWire 取帧，X11 / XWayland 只读目标窗口的
//! XComposite pixmap。两者共用同一条带时间戳的分片 MP4 编码路径。

use crate::recording::child::{
    exit_diagnostic, inherit_file, opening_path, protect_output, read_diagnostic_tail,
};
use bytes::BytesMut;
use fast_image_resize::{
    images::{Image, ImageRef},
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer,
};
use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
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

mod capture_time;
mod mixed_mp4;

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
    ffmpeg_features(true).map_err(ffmpeg_launch_error)?;
    match pick_recording_backend()? {
        RecordingBackend::Portal => Ok(()),
        RecordingBackend::X11Window { .. } => x11::available(),
    }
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

fn supports_format(listing: &str, name: &str, required: &str) -> bool {
    listing.lines().any(|line| {
        let mut fields = line.split_whitespace();
        fields
            .next()
            .is_some_and(|flags| flags.starts_with(required))
            && fields
                .next()
                .is_some_and(|formats| formats.split(',').any(|f| f == name))
    })
}

#[derive(Clone, Copy)]
enum PacketPipe {
    Nut,
    NutWithOpening,
}

#[derive(Clone, Copy)]
struct FfmpegFeatures {
    pulse: bool,
    packet_pipe: Option<PacketPipe>,
    matroska: bool,
    variable_rate: &'static str,
    progress: bool,
}

// Refresh when the UI checks recording availability. Do not start FFmpeg
// twice more between selecting a window and opening the microphone. Only
// executable features are reusable. Resolve the actual devices on every start.
fn ffmpeg_features(refresh: bool) -> std::io::Result<FfmpegFeatures> {
    static FEATURES: parking_lot::Mutex<Option<FfmpegFeatures>> = parking_lot::Mutex::new(None);
    if !refresh {
        if let Some(features) = *FEATURES.lock() {
            return Ok(features);
        }
    }
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-formats"])
        .output()
        .inspect_err(|_| *FEATURES.lock() = None)?;
    let support = |name, flags| {
        output.status.success()
            && (supports_format(&String::from_utf8_lossy(&output.stdout), name, flags)
                || supports_format(&String::from_utf8_lossy(&output.stderr), name, flags))
    };
    let packet_pipe = support("nut", "DE").then(|| {
        if support("tee", "E") {
            PacketPipe::NutWithOpening
        } else {
            PacketPipe::Nut
        }
    });
    let (variable_rate, progress) = window_options();
    let features = FfmpegFeatures {
        pulse: support("pulse", "D"),
        packet_pipe,
        matroska: support("matroska", "D"),
        variable_rate,
        progress,
    };
    *FEATURES.lock() = output.status.success().then_some(features);
    Ok(features)
}

fn pulse_formats() -> Result<Option<PacketPipe>, String> {
    let features = ffmpeg_features(false).map_err(|_| {
        crate::ui_text(
            "无法检查 ffmpeg 的 PulseAudio 支持",
            "Couldn’t check whether ffmpeg supports PulseAudio.",
        )
        .to_string()
    })?;
    if features.pulse {
        Ok(features.packet_pipe)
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
    packet_pipe: Option<PacketPipe>,
}

impl AudioDevices {
    fn dual(&self) -> bool {
        self.system.is_some() && self.microphone.is_some()
    }
}

// Use the same snapshot for capability checks and device selection within
// each request. Never cache a default source across recordings.
pub(super) fn audio_devices(system: bool, microphone: bool) -> AudioDevices {
    let mut devices = AudioDevices::default();
    if !system && !microphone {
        return devices;
    }
    let sources = match pulse_formats().and_then(|packet_pipe| {
        devices.packet_pipe = packet_pipe;
        pulse_sources()
    }) {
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

fn add_pulse_inputs(args: &mut Vec<String>, devices: &AudioDevices, origin_offset: Option<&str>) {
    for input in devices.system.iter().chain(&devices.microphone) {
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
            input.clone(),
        ]);
    }
}

fn add_audio_output(args: &mut Vec<String>, count: usize, origin: Option<&str>) {
    if count == 1 {
        args.extend([
            "-map".into(),
            "0:a:0".into(),
            "-af".into(),
            "aresample=async=1:first_pts=0".into(),
        ]);
    } else {
        // On a cold source Pulse's estimated latency can change by hundreds of
        // milliseconds during the first packets. Feeding those jumps straight
        // into async resampling inserts silence or drops part of the first word.
        // Keep prompt sources on their own timestamps even if the other source
        // takes seconds. Clock the opening by the samples actually delivered.
        let opening = origin.map_or_else(String::new, |offset| {
            format!(
                "asetpts='if(eq(N,0),st(0,if(gt(STARTPTS*TB,0.25),\
                 max(STARTPTS,(time(0){offset}-NB_SAMPLES/SR)/TB),STARTPTS)));\
                 if(lt(N,2*SR),ld(0)+N/SR/TB,PTS)',"
            )
        });
        // Independent device clocks drift over long takes. Ignore jitter below
        // half a packet, then correct up to 48 samples/s (0.1% at 48 kHz)
        // instead of accumulating a 100 ms jump that drops or pads a word.
        // Initialize resampling now. On FFmpeg 4.4/6.1 enabling it at the
        // first adjustment resets the clock and inserts the elapsed time again.
        let resampled = (0..count)
            .map(|i| {
                format!("[{i}:a:0]{opening}aresample=async=48:min_comp=0.01:flags=res:first_pts=0[a{i}];")
            })
            .collect::<String>();
        let mix_inputs = (0..count).map(|i| format!("[a{i}]")).collect::<String>();
        args.extend([
            "-filter_complex".into(),
            format!("{resampled}{mix_inputs}amix=inputs={count}:duration=longest:dropout_transition=0[mixed]"),
            "-map".into(), "[mixed]".into(),
        ]);
    }
    // The video pipe reaches EOF on stop. Pulse inputs stay live.
    args.extend([
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "160k".into(),
        "-shortest".into(),
    ]);
}

const VIDEO_FPS: u32 = 30;
const MP4_FLAGS: &str = "+frag_keyframe+delay_moov+default_base_moof";
const HD_PIXELS: u64 = 1920 * 1080;
pub(super) const RAW_BUDGET: u64 = 4 * HD_PIXELS;
pub(super) const FRAME_PERIOD: Duration = Duration::from_nanos(1_000_000_000 / VIDEO_FPS as u64);

// Ubuntu 22.04's FFmpeg exposes only -vsync. Current FFmpeg uses -fps_mode.
// Check the installed command before taking the shared A/V clock origin.
fn window_options() -> (&'static str, bool) {
    let Ok(output) = Command::new("ffmpeg")
        .args(["-hide_banner", "-h", "long"])
        .output()
    else {
        return ("-vsync", false);
    };
    let help = String::from_utf8_lossy(&output.stdout);
    let supports = |flag: &str| help.lines().any(|line| line.starts_with(flag));
    let rate = if supports("-fps_mode") {
        "-fps_mode:v"
    } else {
        "-vsync"
    };
    (rate, supports("-progress ") && supports("-stats_period "))
}

#[derive(Clone, Copy)]
enum VideoInput {
    Raw(&'static str),
    TimedWindow,
}

impl FfmpegFeatures {
    fn window_input(self, devices: &AudioDevices) -> VideoInput {
        // Stamp silent windows at capture time too. A direct Pulse input
        // on a reduced FFmpeg build still requires its rawvideo clock.
        if self.matroska
            && (devices.packet_pipe.is_some()
                || (devices.system.is_none() && devices.microphone.is_none()))
        {
            VideoInput::TimedWindow
        } else {
            VideoInput::Raw("bgr0")
        }
    }
}

impl VideoInput {
    fn write(self, out: &mut impl Write, pixels: &[u8], pts: Duration) -> std::io::Result<()> {
        match self {
            Self::Raw(_) => out.write_all(pixels),
            Self::TimedWindow => capture_time::frame(out, pixels, pts),
        }
    }
}

fn encoder_args(
    input: VideoInput,
    width: u32,
    height: u32,
    devices: &AudioDevices,
    origin_offset: Option<&str>,
    variable_rate: Option<&str>,
) -> (Vec<String>, Option<Vec<String>>) {
    const STARTUP_PACKETS: u64 = (2 * VIDEO_FPS) as u64;
    let count = usize::from(devices.system.is_some()) + usize::from(devices.microphone.is_some());
    let pixels = u64::from(width) * u64::from(height);
    // Keep one process for silent captures and windows small enough that
    // the entire queue fits in the normal four-frame 1080p budget.
    let split = count > 0 && devices.packet_pipe.is_some() && pixels > RAW_BUDGET / STARTUP_PACKETS;
    let origin = origin_offset.filter(|_| count > 0);
    let command = || {
        let mut args = vec!["-n".to_owned()];
        if origin.is_some() {
            args.push("-copyts".into());
        }
        args
    };
    let mut args = command();
    let direct_audio = count > 0 && !split;
    let queue = if direct_audio {
        // Minimal FFmpeg builds may have only rawvideo and Pulse inputs.
        // Bound that queue by both time and the size of two seconds of 1080p.
        add_pulse_inputs(&mut args, devices, origin);
        (STARTUP_PACKETS * HD_PIXELS / pixels).clamp(1, STARTUP_PACKETS)
    } else {
        (RAW_BUDGET / pixels).clamp(1, 4)
    };
    args.extend([
        "-thread_queue_size".into(),
        queue.to_string(),
        "-probesize".into(),
        "32".into(),
        "-analyzeduration".into(),
        "0".into(),
    ]);
    match input {
        VideoInput::TimedWindow => args.extend(["-f".into(), "matroska".into()]),
        VideoInput::Raw(pixel_format) => {
            if let Some(offset) = origin {
                args.extend(["-itsoffset".into(), offset.into()]);
            }
            // A live source can send only changed frames. Counting packets
            // as 1/30 s each silently changes the video speed vs audio.
            args.extend([
                "-f".into(),
                "rawvideo".into(),
                "-pix_fmt".into(),
                pixel_format.into(),
                "-video_size".into(),
                format!("{width}x{height}"),
                "-framerate".into(),
                VIDEO_FPS.to_string(),
                "-use_wallclock_as_timestamps".into(),
                "1".into(),
            ]);
        }
    }
    args.extend(["-i".into(), "pipe:0".into()]);
    // At 4K, encoding copies of an unchanged frame can occupy the encoder
    // longer than the next capture. Keep the 30 Hz clock and present every
    // change at its capture time, with the first picture visible from t=0.
    let filter = if let Some(option) = variable_rate {
        args.extend([option.into(), "vfr".into()]);
        if matches!(input, VideoInput::TimedWindow) {
            // FFmpeg 7 can pass Matroska's millisecond time base through to
            // x264 as 1000 fps, changing rate control even at the same CRF.
            // Keep the capture clock without filling gaps with duplicates.
            args.extend(["-enc_time_base:v".into(), format!("1:{VIDEO_FPS}")]);
        }
        "format=yuv420p,setpts='if(eq(N,0),0,PTS)'".to_owned()
    } else {
        format!("format=yuv420p,fps={VIDEO_FPS}:start_time=0")
    };
    args.extend([
        "-filter_threads".into(),
        "2".into(),
        "-vf".into(),
        filter,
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
    if variable_rate.is_some() || devices.dual() {
        // Don't hold a lookahead queue of full-size frames. The audio writer
        // also needs the video header before it can report the first mix.
        args.extend([
            "-tune".into(),
            "zerolatency".into(),
            "-x264-params".into(),
            "ref=2".into(),
        ]);
    }
    let video = if direct_audio { count } else { 0 };
    args.extend([
        "-map".into(),
        format!("{video}:v:0"),
        "-g".into(),
        "60".into(),
        // Commit a playable opening fragment early, then resume the usual
        // two-second boundaries. This also applies before the NUT handoff.
        "-force_key_frames".into(),
        if variable_rate.is_some() {
            "expr:gte(t,if(lte(n_forced,1),n_forced/2,2*(n_forced-1)))".into()
        } else {
            "0.5,2".into()
        },
    ]);
    if !split {
        if direct_audio {
            add_audio_output(&mut args, count, origin);
        }
        return (args, None);
    }

    // FFmpeg 6 can stop reading video until Pulse supplies its first packet.
    // Queue compressed packets in a pipe, not seconds of full-size raw frames.
    let mut mux = command();
    add_pulse_inputs(&mut mux, devices, origin);
    mux.extend([
        // FFmpeg 4.4 carries -nofind_stream_info over from Pulse. Without
        // parsing the H.264 header it invents constant-rate DTS for NUT,
        // and -shortest cuts the audio at the wrong time on sparse video.
        "-find_stream_info".into(),
        "-thread_queue_size".into(),
        STARTUP_PACKETS.to_string(),
        "-probesize".into(),
        if devices.dual() { "32" } else { "32M" }.into(),
        "-analyzeduration".into(),
        if devices.dual() { "1" } else { "100000" }.into(),
        "-f".into(),
        "nut".into(),
        "-i".into(),
        "pipe:0".into(),
        "-map".into(),
        format!("{count}:v:0"),
        "-c:v".into(),
        "copy".into(),
    ]);
    add_audio_output(&mut mux, count, origin);
    (args, Some(mux))
}

pub(super) struct VideoFrame {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) raw: BytesMut,
}

enum FrameSource {
    Window(Box<WindowCapture>),
    Portal {
        frames: mpsc::Receiver<VideoFrame>,
        closed: Arc<AtomicBool>,
    },
}

impl FrameSource {
    fn next_frame(
        &mut self,
        next: &mut Instant,
        previous: &mut BytesMut,
    ) -> Result<Option<(VideoFrame, Instant)>, String> {
        match self {
            Self::Window(window) => {
                thread::sleep(next.saturating_duration_since(Instant::now()));
                *next = Instant::now() + FRAME_PERIOD;
                window.frame_reusing(previous)
            }
            Self::Portal { frames, closed } => {
                match frames.recv_timeout(Duration::from_millis(500)) {
                    Ok(frame) => Ok(Some((frame, Instant::now()))),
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

struct MixedOutput {
    started: mpsc::Receiver<()>,
    finished: mpsc::Receiver<std::io::Result<()>>,
    writer: thread::JoinHandle<()>,
}

struct Encoder {
    child: Child,
    diagnostic: mpsc::Receiver<String>,
    mixed: Option<MixedOutput>,
}

impl Encoder {
    fn finish(&mut self, timeout: Duration, english: bool) -> Result<(), String> {
        let begin = Instant::now();
        let status = wait_for_child(&mut self.child, timeout, english)
            .map_err(|e| wait_ffmpeg_error(&e, english))?;
        // The sink drains the pipe until EOF. Surface a disk error before
        // any secondary broken-pipe diagnostic reported by FFmpeg.
        if let Some(mixed) = &self.mixed {
            let result = mixed
                .finished
                .recv_timeout(timeout.saturating_sub(begin.elapsed()))
                .map_err(|error| wait_ffmpeg_error(&error, english))?;
            result.map_err(|error| wait_ffmpeg_error(&error, english))?;
        }
        if !status.success() {
            return Err(ffmpeg_finalize_error(
                &status,
                &exit_diagnostic(&self.diagnostic),
                english,
            ));
        }
        Ok(())
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub struct ActiveRecording {
    video: Encoder,
    mux: Option<Encoder>,
    portal: Option<PortalRecorder>,
    stop_flag: Arc<AtomicBool>,
    pump: Option<thread::JoinHandle<Result<(), String>>>,
}

impl ActiveRecording {
    pub fn exit_reason(&mut self) -> Option<String> {
        // The actual capture error is returned by stop() after joining the pump.
        // Keep blocking X11 calls off the watchdog's recorder lock.
        for process in self.mux.iter_mut().chain([&mut self.video]) {
            // A full disk can close the sink before FFmpeg tries to flush
            // the next fragment. Stop now and let finish() report the I/O error.
            if process
                .mixed
                .as_ref()
                .is_some_and(|mixed| mixed.writer.is_finished())
            {
                return Some(
                    crate::ui_text("录像文件写入已停止", "The recording file writer stopped.")
                        .into(),
                );
            }
            match process.child.try_wait() {
                Ok(Some(status)) => return Some(unexpected_recorder_exit(status)),
                Err(error) => return Some(unexpected_recorder_error(&error)),
                Ok(None) => {}
            }
        }
        self.pump
            .as_ref()
            .filter(|p| p.is_finished())
            .map(|_| match &self.portal {
                Some(portal) => portal_disconnect_message(portal.is_session_closed()),
                None => crate::ui_text("窗口画面采集已停止", "Window capture ended.").into(),
            })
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
        let timeout = Duration::from_secs(45);
        let start = Instant::now();
        let video = self.video.finish(timeout, english);
        // Always let the writer drain any complete packets, even on encoder
        // failure. Its disk error is more useful than an upstream broken pipe.
        if let Some(writer) = &mut self.mux {
            writer.finish(timeout.saturating_sub(start.elapsed()), english)?;
        }
        video?;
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
        stop_error.map_or(Ok(()), Err)
    }
}

impl Drop for ActiveRecording {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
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
    let lookup = || audio_devices(record_system_audio, record_microphone);
    let mut devices = AudioDevices::default();
    let mut active = match pick_recording_backend()? {
        RecordingBackend::Portal => {
            devices = lookup();
            start_portal_recording(include_cursor, &devices, output)?
        }
        RecordingBackend::X11Window { .. } => {
            // Resolving the two device names and reading the first 4K pixmap
            // are independent. Open the inputs only after validating the window.
            let (capture, first) = thread::scope(|scope| {
                if record_system_audio || record_microphone {
                    scope.spawn(|| devices = lookup());
                }
                WindowCapture::start(target_id, include_cursor)
            })?;
            start_stream(
                FrameSource::Window(Box::new(capture)),
                None,
                first,
                &devices,
                output,
            )?
        }
    };
    if devices.dual() {
        // Keep pumping the window and the first available input while the
        // other device wakes up. The UI stays in Starting until the actual
        // output advances, including when both inputs deliver digital silence.
        let writer = active.mux.as_mut().unwrap_or(&mut active.video);
        let started = writer
            .mixed
            .as_ref()
            .is_some_and(|output| output.started.recv_timeout(Duration::from_secs(4)).is_ok());
        if !started {
            if let Some(reason) = active.exit_reason() {
                return Err(active.stop().err().unwrap_or(reason));
            }
            return Ok((active, Some(crate::ui_text(
                "尚未确认系统声音和麦克风都已就绪，请检查音频设备。",
                "System audio and microphone startup is still unconfirmed. Check your audio devices.",
            ).into())));
        }
    }
    Ok((active, devices.warning))
}

fn configure_output(
    cmd: &mut Command,
    output: &Path,
    pipe: Option<PacketPipe>,
) -> Result<(), String> {
    // Both NUT paths keep negative DTS and omit the growing seek index.
    match pipe {
        Some(PacketPipe::NutWithOpening) => {
            // Pulse can stall the muxer before it writes a single byte. Mirror
            // up to two seconds of the same encoded packets in short fragments.
            // The noise filter only drops later packets on the secondary output.
            // Pass an fd so even a path containing tee delimiters is safe.
            let file = std::fs::File::options()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(opening_path(output))
                .map_err(|e| format!("{e}\n{}", output.display()))?;
            let fd = inherit_file(cmd, file);
            let packets = VIDEO_FPS * 2;
            cmd.args(["-flags:v", "+global_header", "-f", "tee"])
                .arg(format!(
                    "[f=mp4:bsfs/v=noise=drop=floor(n/{packets})+floor(pts*tb/2):movflags={MP4_FLAGS}:frag_duration=250000:flush_packets=1:onfail=ignore]pipe:{fd}|\
                     [f=nut:write_index=0:avoid_negative_ts=disabled:flush_packets=1]pipe:1"
                ))
                .stdout(Stdio::piped());
        }
        Some(PacketPipe::Nut) => {
            cmd.args([
                "-avoid_negative_ts",
                "disabled",
                "-write_index",
                "0",
                "-f",
                "nut",
                "pipe:1",
            ])
            .stdout(Stdio::piped());
        }
        None => {
            cmd.args(["-movflags", MP4_FLAGS])
                .arg(output)
                .stdout(Stdio::null());
        }
    }
    if !matches!(pipe, Some(PacketPipe::Nut)) {
        protect_output(cmd, output);
    }
    Ok(())
}

fn spawn_encoder(
    mut cmd: Command,
    output: &Path,
    pipe: Option<PacketPipe>,
    mixing: bool,
    large_window_video: bool,
) -> Result<Encoder, String> {
    if mixing {
        // Older Pulse inputs don't request low device latency when given
        // an explicit fragment size. Limit the request to this child.
        cmd.env("PULSE_LATENCY_MSEC", "20");
    }
    cmd.args(["-loglevel", "error", "-nostats", "-flush_packets", "1"])
        .stderr(Stdio::piped());
    let sink = if mixing {
        debug_assert!(pipe.is_none());
        cmd.args(["-movflags", MP4_FLAGS, "-f", "mp4", "pipe:1"])
            .stdout(Stdio::piped());
        protect_output(&mut cmd, output);
        Some(
            std::fs::File::options()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(output)
                .map_err(|e| format!("{e}\n{}", output.display()))?,
        )
    } else {
        configure_output(&mut cmd, output, pipe)?;
        None
    };
    // Ask ffmpeg to close the file if the parent dies, including the race before prctl.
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
    thread::spawn(move || {
        if large_window_video {
            // Yield to interactive work under load. Linux applies nice to this
            // launch thread and the encoder it spawns, not to the UI or mixer.
            // SAFETY: no pointers or shared process state are passed to nice.
            unsafe {
                libc::nice(4);
            }
        }
        match cmd.spawn() {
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
        }
    });
    let mut child = receiver.recv().map_err(|_| {
        crate::ui_text("ffmpeg 启动线程意外退出", "ffmpeg stopped during startup.").to_string()
    })??;
    let mixed = if let Some(file) = sink {
        let packets = child.stdout.take().expect("piped MP4 output");
        let (tx, started) = mpsc::sync_channel(1);
        let (done, finished) = mpsc::sync_channel(1);
        let writer = thread::spawn(move || {
            let _ = done.send(mixed_mp4::write(packets, file, tx));
        });
        Some(MixedOutput {
            started,
            finished,
            writer,
        })
    } else {
        None
    };
    Ok(Encoder {
        child,
        diagnostic,
        mixed,
    })
}

fn start_portal_recording(
    include_cursor: bool,
    devices: &AudioDevices,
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
    start_stream(source, Some(video_recorder), first, devices, output)
}

// FFmpeg can queue many decoded frames internally even with input queue size 1.
// Let it catch up before requesting another pixmap. Never discard a captured
// image, change its timestamp or make recording depend on the progress feed.
fn video_pacer(command: &mut Command) -> Option<impl FnMut(Duration)> {
    use std::io::{BufRead, BufReader};

    let (read, write) = UnixStream::pair().ok()?;
    let (send, updates) = mpsc::sync_channel(8);
    thread::Builder::new()
        .spawn(move || {
            for line in BufReader::new(read).lines().map_while(Result::ok) {
                if let Some(us) = line
                    .strip_prefix("out_time_us=")
                    .and_then(|s| s.parse().ok())
                {
                    // Keep draining through shutdown. Blocking here could
                    // wedge the encoder while the pump writes a large frame.
                    let _ = send.try_send(Duration::from_micros(us));
                }
            }
        })
        .ok()?;
    let fd = inherit_file(command, std::fs::File::from(OwnedFd::from(write)));
    command.args(["-stats_period", "0.03", "-progress", &format!("pipe:{fd}")]);

    const DEPTH: usize = 4;
    let mut recent = [Duration::ZERO; DEPTH];
    let mut encoded = Some(Duration::ZERO);
    Some(move |pts| {
        recent.rotate_left(1);
        recent[DEPTH - 1] = pts;
        if let Some(through) = updates.try_iter().last() {
            encoded = Some(through);
        }
        // Account for rounding from milliseconds to the 30 Hz encoder clock.
        let target = recent[0].saturating_sub(Duration::from_millis(20));
        let limit = Instant::now() + Duration::from_millis(170);
        while encoded.is_some_and(|through| through < target) {
            // A missing clock disables waiting until another report arrives.
            encoded = updates
                .recv_timeout(limit.saturating_duration_since(Instant::now()))
                .ok();
        }
    })
}

fn start_stream(
    mut source: FrameSource,
    portal: Option<PortalRecorder>,
    first: VideoFrame,
    devices: &AudioDevices,
    output: &Path,
) -> Result<ActiveRecording, String> {
    let mut latest = FrameBuffer::new(first)?;
    let pixels = u64::from(latest.width) * u64::from(latest.height);
    let (input, variable_rate, progress) = match source {
        FrameSource::Window(_) if pixels > RAW_BUDGET / 2 => {
            let features = ffmpeg_features(false).map_err(ffmpeg_launch_error)?;
            let input = features.window_input(devices);
            (input, Some(features.variable_rate), features.progress)
        }
        FrameSource::Window(_) => (VideoInput::Raw("bgr0"), None, false),
        FrameSource::Portal { .. } => (VideoInput::Raw("rgba"), None, false),
    };
    let start = Instant::now();
    let (args, writer_args) = encoder_args(
        input,
        latest.width,
        latest.height,
        devices,
        wallclock_origin_offset().as_deref(),
        variable_rate,
    );
    let mut command = Command::new("ffmpeg");
    command.args(args).stdin(Stdio::piped());
    // In this path the video process has no audio streams, so the
    // reported output timestamp always belongs to the video.
    let mut pace = if progress && matches!(input, VideoInput::TimedWindow) {
        video_pacer(&mut command)
    } else {
        None
    };
    // A stream socket takes fewer wakeups per 4K frame. Only use it
    // where encoder progress bounds the number of frames in flight.
    let stream = if pace.is_some() {
        UnixStream::pair().ok().map(|(read, write)| {
            command.stdin(Stdio::from(OwnedFd::from(read)));
            OwnedFd::from(write)
        })
    } else {
        None
    };
    let mut video = spawn_encoder(
        command,
        output,
        writer_args.as_ref().and(devices.packet_pipe),
        devices.dual() && writer_args.is_none(),
        pace.is_some(),
    )?;
    let mux = if let Some(args) = writer_args {
        let packets = video.child.stdout.take().ok_or_else(|| {
            crate::ui_text("无法读取编码画面", "Couldn’t read the encoded video.").to_string()
        })?;
        let mut writer = Command::new("ffmpeg");
        writer.args(args).stdin(packets);
        Some(spawn_encoder(writer, output, None, devices.dual(), false)?)
    } else {
        None
    };
    let mut stdin = std::fs::File::from(
        stream
            .or_else(|| video.child.stdin.take().map(OwnedFd::from))
            .ok_or_else(|| {
                crate::ui_text("ffmpeg stdin 不可用", "Couldn’t send frames to ffmpeg.").to_string()
            })?,
    );
    let header = match input {
        VideoInput::Raw(_) => Ok(()),
        VideoInput::TimedWindow => {
            stdin.write_all(&capture_time::header(latest.width, latest.height))
        }
    };
    if let Err(error) = header.and_then(|()| input.write(&mut stdin, &latest.bytes, Duration::ZERO))
    {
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
        let mut write = |frame: &[u8], time: Instant| {
            input
                .write(&mut stdin, frame, time.duration_since(start))
                .map_err(|e| write_screen_frame_error(&e, crate::interface_is_english()))
        };
        while !flag.load(Ordering::SeqCst) {
            let frame = source.next_frame(&mut next, &mut latest.bytes);
            let captured = match frame {
                Ok(Some((frame, captured))) => {
                    latest.set(frame)?;
                    captured
                }
                _ if flag.load(Ordering::SeqCst) => break,
                // Keep timestamps and MP4 fragments advancing without sampling
                // elsewhere when the source is static, hidden or being remapped.
                Ok(None) if written.elapsed() < Duration::from_millis(500) => continue,
                Ok(None) => Instant::now(),
                Err(error) => {
                    outcome = Err(error);
                    break;
                }
            };
            if flag.load(Ordering::SeqCst) {
                break;
            }
            write(&latest.bytes, captured)?;
            if let Some(pace) = pace.as_mut() {
                pace(captured.duration_since(start));
            }
            written = match input {
                VideoInput::TimedWindow => captured,
                VideoInput::Raw(_) => Instant::now(),
            };
        }
        // A failed shared-memory read may have taken the old pixel buffer.
        // Don't append an empty block while flushing the good frames.
        if !latest.bytes.is_empty() && written.elapsed() > FRAME_PERIOD {
            write(&latest.bytes, Instant::now())?;
        }
        outcome // dropping stdin flushes the encoder, including on source loss
    });
    Ok(ActiveRecording {
        video,
        mux,
        portal,
        stop_flag,
        pump: Some(pump),
    })
}

/// Maintain the rawvideo dimensions negotiated on the first frame across resizes.
struct FrameBuffer {
    width: u32,
    height: u32,
    bytes: BytesMut,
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
            bytes: BytesMut::new(),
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
        // A rotated window can reuse the allocation while changing its stride.
        self.bytes.resize(dst_w as usize * dst_h as usize * 4, 0);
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
            buffer.bytes[..],
            [0, 1, 2, 3, 4, 5, 6, 7, 12, 13, 14, 15, 16, 17, 18, 19]
        );
        let resized = VideoFrame {
            width: 6,
            height: 4,
            raw: BytesMut::from(&[255; 96][..]),
        };
        buffer.set(resized).unwrap();
        assert_eq!(buffer.bytes, vec![255; 16]);
        let partial = VideoFrame {
            width: 2,
            height: 2,
            raw: BytesMut::zeroed(15),
        };
        assert!(buffer.set(partial).is_err());
    }

    #[test]
    fn rotating_a_reused_surface_keeps_the_negotiated_size() {
        let mut buffer = FrameBuffer::new(VideoFrame {
            width: 16,
            height: 8,
            raw: BytesMut::zeroed(16 * 8 * 4),
        })
        .unwrap();
        let mut raw = std::mem::take(&mut buffer.bytes);
        raw.fill(81);
        buffer
            .set(VideoFrame {
                width: 8,
                height: 16,
                raw,
            })
            .unwrap();
        assert_eq!((buffer.width, buffer.height), (16, 8));
        assert_eq!(&buffer.bytes[..], &[81; 16 * 8 * 4]);
    }

    #[test]
    fn resized_frames_keep_colors_even_with_zero_x11_padding() {
        let mut buffer = FrameBuffer::new(VideoFrame {
            width: 40,
            height: 24,
            raw: BytesMut::zeroed(40 * 24 * 4),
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
                    raw: BytesMut::from(raw.as_slice()),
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
                raw: BytesMut::from(&[5; 40 * 24 * 4][..]),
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
        assert!(supports_format(
            "File formats:\n DE pulse  Pulse audio",
            "pulse",
            "D"
        ));
        assert!(supports_format(
            " D  pulse  Pulse audio input",
            "pulse",
            "D"
        ));
        assert!(!supports_format(
            "  E pulse  Pulse audio output",
            "pulse",
            "D"
        ));
        assert!(!supports_format(
            " D  alsa   alsa with pulse plugin",
            "pulse",
            "D"
        ));
        assert!(supports_format(" DE nut NUT", "nut", "DE"));
        assert!(!supports_format(" D  nut NUT", "nut", "DE"));
        assert!(supports_format(
            " D  matroska,webm Matroska",
            "matroska",
            "D"
        ));
        assert!(!supports_format(" E  matroska Matroska", "matroska", "D"));
    }

    #[test]
    fn plain_nut_does_not_require_a_second_output() {
        let mut command = Command::new("ffmpeg");
        configure_output(&mut command, Path::new("unused"), Some(PacketPipe::Nut)).unwrap();
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(
            args,
            [
                "-avoid_negative_ts",
                "disabled",
                "-write_index",
                "0",
                "-f",
                "nut",
                "pipe:1"
            ]
        );
    }

    #[test]
    #[ignore = "requires FFmpeg with libx264, tee, nut and the noise bitstream filter"]
    fn bounded_opening_matches_the_full_video_frame_for_frame() {
        let dir = std::env::temp_dir().join(format!("snapshot-tee-|:{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let output = dir.join("recording.mp4");
        let opening = opening_path(&output);
        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=30",
            "-frames:v",
            "120",
            "-c:v",
            "libx264",
            "-map",
            "0:v:0",
            "-g",
            "60",
            "-force_key_frames",
            "0.5,2",
        ]);
        configure_output(&mut cmd, &output, Some(PacketPipe::NutWithOpening)).unwrap();
        let packets = cmd.output().unwrap();
        assert!(
            packets.status.success(),
            "{}",
            String::from_utf8_lossy(&packets.stderr)
        );
        assert!(!output.exists());
        let nut = dir.join("full.nut");
        std::fs::write(&nut, packets.stdout).unwrap();
        let hashes = |path: &Path| {
            let result = Command::new("ffmpeg")
                .args([
                    "-v", "error", "-xerror", "-i", "pipe:0", "-f", "framemd5", "-",
                ])
                .stdin(std::fs::File::open(path).unwrap())
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            String::from_utf8_lossy(&result.stdout)
                .lines()
                .filter(|l| l.starts_with("0,"))
                .map(|l| l.rsplit(',').next().unwrap().trim().to_owned())
                .collect::<Vec<_>>()
        };
        let full = hashes(&nut);
        assert_eq!(full.len(), 120);
        assert_eq!(hashes(&opening), full[..60]);
        std::fs::remove_dir_all(dir).unwrap();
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
    fn raw_video_keeps_the_capture_clock_without_buffering_seconds_of_pixels() {
        let origin = "-1797433500.123456";
        for pixel_format in ["bgr0", "rgba"] {
            for offset in [None, Some(origin)] {
                let devices = AudioDevices {
                    system: offset.map(|_| "monitor".into()),
                    packet_pipe: Some(PacketPipe::Nut),
                    ..Default::default()
                };
                let (args, mux) = encoder_args(
                    VideoInput::Raw(pixel_format),
                    1920,
                    1080,
                    &devices,
                    Some(origin),
                    None,
                );
                assert_eq!(mux.is_some(), offset.is_some());
                let (large, _) = encoder_args(
                    VideoInput::Raw(pixel_format),
                    3840,
                    2160,
                    &devices,
                    Some(origin),
                    Some("-fps_mode:v"),
                );
                assert!(large.windows(2).any(|w| w == ["-thread_queue_size", "1"]));
                for pair in [
                    ["-thread_queue_size", "4"],
                    ["-use_wallclock_as_timestamps", "1"],
                    ["-f", "rawvideo"],
                    ["-i", "pipe:0"],
                    ["-pix_fmt", pixel_format],
                    ["-video_size", "1920x1080"],
                    ["-vf", "format=yuv420p,fps=30:start_time=0"],
                    ["-c:v", "libx264"],
                    ["-g", "60"],
                    ["-force_key_frames", "0.5,2"],
                ] {
                    assert!(args.windows(2).any(|w| w == pair));
                }
                assert_eq!(args.iter().any(|arg| arg == "-copyts"), offset.is_some());
                assert_eq!(
                    args.windows(2).any(|w| w == ["-itsoffset", origin]),
                    offset.is_some()
                );
                assert!(!args
                    .iter()
                    .any(|arg| matches!(&**arg, "x11grab" | "pulse" | "-shortest")));
            }
        }
    }

    #[test]
    fn silent_window_uses_capture_timestamps_without_requiring_pulse_or_nut() {
        let mut features = FfmpegFeatures {
            pulse: false,
            packet_pipe: None,
            matroska: true,
            variable_rate: "-fps_mode:v",
            progress: true,
        };
        let silent = AudioDevices::default();
        let input = features.window_input(&silent);
        assert!(matches!(input, VideoInput::TimedWindow));
        let (video, audio) = encoder_args(
            input,
            3840,
            2160,
            &silent,
            Some("-123"),
            Some(features.variable_rate),
        );
        assert!(audio.is_none());
        assert!(video.windows(2).any(|w| w == ["-f", "matroska"]));
        assert!(!video.iter().any(|s| matches!(
            s.as_str(),
            "-copyts" | "-itsoffset" | "pulse" | "-use_wallclock_as_timestamps"
        )));
        let mic = AudioDevices {
            microphone: Some("mic".into()),
            ..Default::default()
        };
        assert!(matches!(
            features.window_input(&mic),
            VideoInput::Raw("bgr0")
        ));
        features.matroska = false;
        assert!(matches!(
            features.window_input(&silent),
            VideoInput::Raw("bgr0")
        ));
    }

    #[test]
    fn timestamped_window_does_not_apply_the_wallclock_offset_twice() {
        let devices = AudioDevices {
            system: Some("monitor".into()),
            microphone: Some("mic".into()),
            packet_pipe: Some(PacketPipe::Nut),
            ..Default::default()
        };
        let (video, audio) = encoder_args(
            VideoInput::TimedWindow,
            3840,
            2160,
            &devices,
            Some("-1797433500.123456"),
            Some("-fps_mode:v"),
        );
        assert!(video.windows(2).any(|w| w == ["-f", "matroska"]));
        assert!(video.windows(2).any(|w| w == ["-enc_time_base:v", "1:30"]));
        assert!(video.iter().any(|s| s == "-copyts"));
        assert!(!video
            .iter()
            .any(|s| matches!(s.as_str(), "-itsoffset" | "-use_wallclock_as_timestamps")));
        assert_eq!(
            audio.unwrap().iter().filter(|s| *s == "-itsoffset").count(),
            2
        );
    }

    #[test]
    #[ignore = "requires FFmpeg with lavfi"]
    fn slow_audio_clock_drift_does_not_cut_or_silence_a_word() {
        // A device running 0.08% fast or slow accumulates 144 ms of error
        // in three minutes. Exercise the real mix without waiting in real time.
        let mut args = Vec::new();
        add_audio_output(&mut args, 2, Some("-0.0"));
        args.truncate(args.iter().position(|s| s == "-c:a").unwrap());
        for rate in [1.0008, 0.9992] {
            let tone = format!("sine=r=48000:f=431:d=180,asetpts=PTS*{rate}");
            let pcm = Command::new("ffmpeg")
                .args(["-v", "error", "-f", "lavfi", "-i", &tone])
                .args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=mono:d=179"])
                .args(&args)
                .args(["-ar", "8000", "-ac", "1", "-f", "s16le", "-"])
                .output()
                .unwrap();
            assert!(
                pcm.status.success(),
                "{}",
                String::from_utf8_lossy(&pcm.stderr)
            );
            assert!(pcm
                .stdout
                .as_chunks::<320>()
                .0
                .iter()
                .all(|block| block.iter().any(|&b| b != 0)));
            let seconds = pcm.stdout.len() as f64 / 16000.0;
            assert!(
                (seconds - 180.0 * rate).abs() < 0.02,
                "{seconds}s at {rate}"
            );
        }
    }

    #[test]
    #[ignore = "requires FFmpeg with libx264, lavfi, nut and AAC"]
    fn sparse_video_does_not_cut_the_mix_short() {
        // A missed NUT probe on FFmpeg 4.4 turns four seconds of sparse
        // pictures into less than one second of audio with -shortest.
        let rate = window_options().0;
        let mut video = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=160x90:r=30:d=4",
            ])
            .args(["-vf", "select='not(mod(n,5))'", rate, "vfr"])
            .args(["-c:v", "libx264", "-tune", "zerolatency", "-f", "nut", "-"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let devices = AudioDevices {
            system: Some("sine=frequency=400:duration=5".into()),
            microphone: Some("sine=frequency=800:duration=5".into()),
            packet_pipe: Some(PacketPipe::Nut),
            ..Default::default()
        };
        let (_, mux) = encoder_args(
            VideoInput::Raw("bgr0"),
            3840,
            2160,
            &devices,
            Some("-0.0"),
            Some(rate),
        );
        // Substitute deterministic sources, keeping the real input order,
        // stream probing, timestamp filters and muxing options.
        let mut args = mux.unwrap();
        while let Some(i) = args.iter().position(|arg| arg == "-fragment_size") {
            args.drain(i..i + 2);
            assert_eq!(args[i + 1], "pulse");
            args[i + 1] = "lavfi".into();
        }
        let mut mixed = Command::new("ffmpeg")
            .args(["-v", "error"])
            .args(args)
            .args(["-movflags", MP4_FLAGS, "-f", "mp4", "-"])
            .stdin(video.stdout.take().unwrap())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut bytes = Vec::new();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        mixed_mp4::write(mixed.stdout.take().unwrap(), &mut bytes, tx).unwrap();
        rx.recv().unwrap();
        assert!(bytes.windows(8).any(|p| p == b"sgpd\x01\0\0\0"));
        assert!(bytes.windows(8).any(|p| p == b"sbgp\0\0\0\0"));
        let mut decoder = Command::new("ffmpeg")
            .args(["-v", "error", "-xerror", "-i", "-", "-map", "0:a:0"])
            .args(["-ac", "1", "-ar", "8000", "-f", "s16le", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = decoder.stdin.take().unwrap();
        let send = std::thread::spawn(move || input.write_all(&bytes));
        let pcm = decoder.wait_with_output().unwrap();
        send.join().unwrap().unwrap();
        assert!(video.wait().unwrap().success());
        assert!(mixed.wait().unwrap().success());
        assert!(
            pcm.status.success(),
            "{}",
            String::from_utf8_lossy(&pcm.stderr)
        );
        let seconds = pcm.stdout.len() as f64 / 16000.0;
        assert!((3.75..4.1).contains(&seconds), "audio lasted {seconds}s");
    }

    #[test]
    fn large_windows_keep_capture_time_quality_and_fragment_boundaries() {
        for option in ["-vsync", "-fps_mode:v"] {
            let (args, mux) = encoder_args(
                VideoInput::Raw("bgr0"),
                3840,
                2160,
                &AudioDevices::default(),
                None,
                Some(option),
            );
            assert!(mux.is_none());
            for pair in [
                ["-video_size", "3840x2160"],
                ["-framerate", "30"],
                [option, "vfr"],
                ["-thread_queue_size", "1"],
                ["-c:v", "libx264"],
                ["-preset", "veryfast"],
                ["-crf", "23"],
                ["-tune", "zerolatency"],
            ] {
                assert!(args.windows(2).any(|w| w == pair));
            }
            assert!(args.iter().any(|a| a.contains("setpts=")));
            assert!(!args.iter().any(|a| a.contains("fps=")));
            assert!(args
                .windows(2)
                .any(|w| w[0] == "-force_key_frames" && w[1].starts_with("expr:gte(t,")));
        }
    }

    #[test]
    fn audio_writer_opens_pulse_first_and_copies_timestamped_video() {
        let origin = "-1797433500.654321";
        let audio = ["virtual_speaker.monitor", "virtual_mic"];
        for count in 1..=2 {
            let mut devices = AudioDevices {
                system: Some(audio[0].into()),
                microphone: (count == 2).then(|| audio[1].into()),
                packet_pipe: Some(PacketPipe::Nut),
                ..Default::default()
            };
            let (_, mux) = encoder_args(
                VideoInput::Raw("bgr0"),
                1920,
                1080,
                &devices,
                Some(origin),
                None,
            );
            let (small, helper) = encoder_args(
                VideoInput::Raw("bgr0"),
                360,
                240,
                &devices,
                Some(origin),
                None,
            );
            assert!(helper.is_none());
            assert!(small.windows(2).any(|w| w == ["-thread_queue_size", "60"]));
            let args = mux.unwrap();
            devices.packet_pipe = None;
            let (raw, mux) = encoder_args(
                VideoInput::Raw("rgba"),
                1920,
                1080,
                &devices,
                Some(origin),
                None,
            );
            assert!(mux.is_none());
            assert!(!raw.iter().any(|v| v == "nut"));
            assert!(raw
                .windows(2)
                .any(|w| w == ["-map", &format!("{count}:v:0")]));
            assert!(raw.windows(2).any(|w| w == ["-thread_queue_size", "60"]));
            assert_eq!(raw.last().map(String::as_str), Some("-shortest"));
            let (large, _) = encoder_args(
                VideoInput::Raw("bgr0"),
                3840,
                2160,
                &devices,
                Some(origin),
                Some("-fps_mode:v"),
            );
            assert!(large.windows(2).any(|w| w == ["-thread_queue_size", "15"]));
            let position = |value: &str| args.iter().position(|v| v == value).unwrap();
            for input in &audio[..count] {
                assert!(position(input) < position("-find_stream_info"));
            }
            assert!(position("-find_stream_info") < position("pipe:0"));
            assert_eq!(args.iter().filter(|s| *s == origin).count(), count);
            assert_eq!(
                args.iter().filter(|s| *s == "-nofind_stream_info").count(),
                count
            );
            assert!(args.iter().any(|v| v == "-copyts"));
            assert!(!args.iter().any(|v| matches!(
                &**v,
                "-use_wallclock_as_timestamps" | "-start_at_zero" | "rawvideo"
            )));
            assert!(args.windows(2).any(|w| w == ["-thread_queue_size", "60"]));
            assert!(args
                .windows(2)
                .any(|w| w == ["-map", &format!("{count}:v:0")]));
            assert!(args.windows(2).any(|w| w == ["-c:v", "copy"]));
            assert_eq!(args.last().map(String::as_str), Some("-shortest"));
            if count == 1 {
                assert!(args.windows(2).any(|w| w == ["-map", "0:a:0"]));
                assert!(args
                    .windows(2)
                    .any(|w| w == ["-af", "aresample=async=1:first_pts=0"]));
            } else {
                let filter = &args[position("-filter_complex") + 1];
                assert_eq!(filter.matches("asetpts=").count(), 2);
                assert_eq!(
                    filter
                        .matches("aresample=async=48:min_comp=0.01:flags=res:first_pts=0")
                        .count(),
                    2
                );
                assert_eq!(filter.matches(origin).count(), 2);
                assert!(filter.ends_with(
                    "[a0][a1]amix=inputs=2:duration=longest:dropout_transition=0[mixed]"
                ));
                for path in [&small, &raw, &large] {
                    assert!(path
                        .windows(2)
                        .any(|pair| pair == ["-filter_complex", filter]));
                }
                assert!(args.windows(2).any(|w| w == ["-map", "[mixed]"]));
            }
        }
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
            video: Encoder {
                child: killed_child,
                diagnostic: diag_rx,
                mixed: None,
            },
            mux: None,
            stop_flag: Arc::new(AtomicBool::new(false)),
            portal: None,
            pump: None,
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
