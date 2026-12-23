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
use parking_lot::Mutex;
use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use super::portal::PortalRecorder;
use super::session::{display_server_label, is_wayland_session, x11_display};
use super::x11::{self, WindowCapture};

mod capture_time;
mod codec;
use codec::Codec;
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
    NutWithOpening { packet_filter: bool },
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
// again between selecting a window and opening the microphone. Only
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
            // A tee muxer can exist without the packet-drop expression (e.g.
            // Ubuntu 22.04). With onfail=ignore this silently writes only
            // the MP4 header, losing the opening if audio fails to start.
            let packet_filter = Command::new("ffmpeg")
                .args(["-hide_banner", "-h", "bsf=noise"])
                .output()
                .is_ok_and(|help| {
                    help.status.success()
                        && String::from_utf8_lossy(&help.stdout)
                            .lines()
                            .any(|line| line.split_whitespace().next() == Some("-drop"))
                });
            PacketPipe::NutWithOpening { packet_filter }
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

#[derive(Clone, Default)]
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
        // The wall clock is read when the filter runs, *after* the video
        // header and both inputs arrive. A busy 4K encoder can queue several
        // hundred ms of valid PCM there. Moving those packets to "now" makes
        // the resampler discard the same amount of speech at the 2 s handoff.
        // Keep the device clock for streams starting within 0.5 s, even
        // when the other audio device is still waking up.
        // A late device wake can still need the arrival-time correction.
        let opening = origin.map_or_else(String::new, |offset| {
            format!(
                "asetpts='if(eq(N,0),st(0,if(gt(STARTPTS*TB,0.5),\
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
    codec: &Codec,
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
    codec.device_args(&mut args);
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
        "setpts='if(eq(N,0),0,PTS)'".to_owned()
    } else {
        format!("fps={VIDEO_FPS}:start_time=0")
    };
    codec.encode_args(
        &mut args,
        &filter,
        variable_rate.is_some() || devices.dual(),
    );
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
    finished: mpsc::Receiver<std::io::Result<()>>,
    writer: thread::JoinHandle<()>,
}

#[derive(Default)]
struct InputProgress {
    stalled_at: OnceLock<Instant>,
    writing_raw: AtomicBool,
}

struct Encoder {
    child: Child,
    input: Arc<InputProgress>,
    opening: Option<mpsc::Receiver<std::io::Result<()>>>,
    diagnostic: mpsc::Receiver<String>,
    mixed: Option<MixedOutput>,
}

impl Encoder {
    fn finish(&mut self, timeout: Duration, english: bool) -> Result<(), String> {
        let begin = Instant::now();
        let pid = self.child.id();
        let mut interrupted = None;
        let expired = || {
            // Rawvideo gets the time at the end of the read. Completing a
            // blocked frame after Stop can include seconds of new microphone
            // audio via -shortest. Let FFmpeg drain only the earlier packets.
            if interrupted.is_none()
                && begin.elapsed() >= Duration::from_millis(100)
                && self.input.writing_raw.load(Ordering::Acquire)
            {
                // SAFETY: wait_for_child just checked this owned child is
                // unreaped. Its PID cannot be reused until we reap it.
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGINT) };
                interrupted = Some(Instant::now());
            }
            // The pump can detect a stalled socket while Stop owns the
            // child. Keep the full drain budget when input closed normally.
            begin.elapsed() >= timeout
                || interrupted.is_some_and(|t| t.elapsed() >= Duration::from_secs(2))
                || self
                    .input
                    .stalled_at
                    .get()
                    .is_some_and(|t| t.elapsed() >= Duration::from_millis(250))
        };
        let status = wait_for_child(&mut self.child, expired, english)
            .map_err(|e| wait_ffmpeg_error(&e, english))?;
        // Wait for the last mirrored bytes before inspecting either file.
        if let Some(opening) = self.opening.take() {
            opening
                .recv_timeout(timeout.saturating_sub(begin.elapsed()))
                .map_err(|e| wait_ffmpeg_error(&e, english))?
                .map_err(|e| wait_ffmpeg_error(&e, english))?;
        }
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

struct Encoders {
    video: Encoder,
    mux: Option<Encoder>,
    hardware: bool,
}

impl Encoders {
    fn exit_reason(&mut self) -> Option<String> {
        // The pump still owns the capture source and the rejected frame. Let
        // it drain the old muxer and replace a failed GPU before stopping.
        if self.hardware && matches!(self.video.child.try_wait(), Ok(Some(_))) {
            return None;
        }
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
        None
    }

    fn finish(mut self, switching: bool, english: bool) -> Result<(), String> {
        let timeout = Duration::from_secs(if switching { 5 } else { 45 });
        let start = Instant::now();
        let video = self.video.finish(
            if switching {
                Duration::from_millis(250)
            } else if self.hardware {
                // The user may have stopped while a device was already hung.
                // Keep the full drain budget for any independent audio muxer.
                Duration::from_secs(8)
            } else {
                timeout
            },
            english,
        );
        // Even after a driver crash, drain already encoded packets. A muxer
        // which never saw a NUT header has no packets to finalize.
        if let Some(mut writer) = self.mux {
            if let Err(error) = writer.finish(timeout.saturating_sub(start.elapsed()), english) {
                if !switching || video.is_ok() || !codec::missing_video_header(&error) {
                    return Err(error);
                }
            }
        }
        if switching {
            if let Err(detail) = &video {
                if codec::storage_or_input_error(detail) {
                    return video;
                }
                eprintln!("snapshot: video encoder failed: {detail}");
            }
            return Ok(());
        }
        video
    }
}

type SharedEncoders = Arc<Mutex<Option<Encoders>>>;

pub struct ActiveRecording {
    encoders: SharedEncoders,
    started: mpsc::Receiver<()>,
    portal: Option<PortalRecorder>,
    stopped_at: Arc<OnceLock<Instant>>,
    pump: Option<thread::JoinHandle<Result<(), String>>>,
}

impl ActiveRecording {
    pub fn exit_reason(&mut self) -> Option<String> {
        // Never wait for a driver or the muxer under the recorder lock.
        if let Some(mut guard) = self.encoders.try_lock() {
            if let Some(reason) = guard.as_mut().and_then(Encoders::exit_reason) {
                return Some(reason);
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
        self.stopped_at.get_or_init(Instant::now);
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
        let encoders = self.encoders.lock().take();
        let saved = encoders.map_or(Ok(()), |set| set.finish(false, english));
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
        saved?;
        stop_error.map_or(Ok(()), Err)
    }
}

impl Drop for ActiveRecording {
    fn drop(&mut self) {
        self.stopped_at.get_or_init(Instant::now);
    }
}

fn wait_for_child(
    child: &mut Child,
    mut expired: impl FnMut() -> bool,
    english: bool,
) -> Result<std::process::ExitStatus, String> {
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Ok(status);
        }
        if expired() {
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
    let backend = pick_recording_backend()?;
    let wait_for_video = matches!(backend, RecordingBackend::X11Window { .. });
    let mut devices = AudioDevices::default();
    let mut active = match backend {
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
    if devices.dual() || wait_for_video {
        // 双音频等待混合输出推进。其他 X11 录制要确认首帧之后仍能写入，
        // 避免只把一帧排进管道就开始计时。
        let started = active.started.recv_timeout(Duration::from_secs(4)).is_ok();
        if !started {
            if let Some(reason) = active.exit_reason() {
                return Err(active.stop().err().unwrap_or(reason));
            }
            if !devices.dual() {
                return Err(active.stop().err().unwrap_or_else(|| {
                    crate::ui_text(
                        "未能确认窗口画面开始录制，请重试。",
                        "Window recording did not start in time. Please try again.",
                    )
                    .into()
                }));
            }
            return Ok((active, Some(crate::ui_text(
                "尚未确认系统声音和麦克风都已就绪，请检查音频设备。",
                "System audio and microphone startup is still unconfirmed. Check your audio devices.",
            ).into())));
        }
    }
    Ok((active, devices.warning))
}

// When FFmpeg cannot limit packets, consume eight 250 ms fragments from
// the tee's optional output, then disconnect that output. Stream bytes as
// they arrive so a crash still leaves the last complete frames on disk.
fn write_opening(mut input: impl std::io::Read, mut file: impl Write) -> std::io::Result<()> {
    use std::io::{self, Read};
    let mut fragments = 0;
    while fragments < 8 {
        let mut header = [0u8; 8];
        match input.read_exact(&mut header) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        }
        let len = u32::from_be_bytes(header[..4].try_into().unwrap());
        if len < 8 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        file.write_all(&header)?;
        let bytes = u64::from(len - 8);
        if io::copy(&mut input.by_ref().take(bytes), &mut file)? != bytes {
            break;
        }
        if &header[4..] == b"mdat" {
            fragments += 1;
        }
    }
    Ok(())
}

fn configure_output(
    cmd: &mut Command,
    output: &Path,
    pipe: Option<PacketPipe>,
) -> Result<Option<mpsc::Receiver<std::io::Result<()>>>, String> {
    let mut opening = None;
    // Both NUT paths keep negative DTS and omit the growing seek index.
    match pipe {
        Some(PacketPipe::NutWithOpening { packet_filter }) => {
            // Pulse can stall the muxer before it writes a single byte. Mirror
            // about two seconds of the same packets in short fragments.
            // Prefer a direct file so FFmpeg can drain even if the app exits.
            // Pass an fd so even a path containing tee delimiters is safe.
            let file = std::fs::File::options()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(opening_path(output))
                .map_err(|e| format!("{e}\n{}", output.display()))?;
            let (fd, filter) = if packet_filter {
                let packets = VIDEO_FPS * 2;
                (
                    inherit_file(cmd, file),
                    format!("bsfs/v=noise=drop=floor(n/{packets})+floor(pts*tb/2):"),
                )
            } else {
                let (read, write) = std::io::pipe().map_err(|e| e.to_string())?;
                let (done, finished) = mpsc::sync_channel(1);
                thread::Builder::new()
                    .spawn(move || {
                        let _ = done.send(write_opening(read, file));
                    })
                    .map_err(|e| e.to_string())?;
                opening = Some(finished);
                (
                    inherit_file(cmd, OwnedFd::from(write).into()),
                    String::new(),
                )
            };
            cmd.args(["-flags:v", "+global_header", "-f", "tee"])
                .arg(format!(
                    "[f=mp4:{filter}movflags={MP4_FLAGS}:frag_duration=250000:flush_packets=1:onfail=ignore]pipe:{fd}|\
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
    Ok(opening)
}

fn spawn_encoder(
    mut cmd: Command,
    output: &Path,
    pipe: Option<PacketPipe>,
    mix_ready: Option<mpsc::SyncSender<()>>,
    large_window_video: bool,
) -> Result<Encoder, String> {
    if mix_ready.is_some() {
        // Older Pulse inputs don't request low device latency when given
        // an explicit fragment size. Limit the request to this child.
        cmd.env("PULSE_LATENCY_MSEC", "20");
    }
    cmd.args(["-loglevel", "error", "-nostats", "-flush_packets", "1"])
        .stderr(Stdio::piped());
    let mut opening = None;
    let sink = if let Some(ready) = mix_ready {
        debug_assert!(pipe.is_none());
        cmd.args(["-movflags", MP4_FLAGS, "-f", "mp4", "pipe:1"])
            .stdout(Stdio::piped());
        protect_output(&mut cmd, output);
        Some((
            ready,
            std::fs::File::options()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(output)
                .map_err(|e| format!("{e}\n{}", output.display()))?,
        ))
    } else {
        opening = configure_output(&mut cmd, output, pipe)?;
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
                drop(cmd); // Do not keep a second copy of the opening pipe open.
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
    let mixed = if let Some((tx, file)) = sink {
        let packets = child.stdout.take().expect("piped MP4 output");
        let (done, finished) = mpsc::sync_channel(1);
        let writer = thread::spawn(move || {
            let _ = done.send(mixed_mp4::write(packets, file, tx));
        });
        Some(MixedOutput { finished, writer })
    } else {
        None
    };
    Ok(Encoder {
        child,
        input: Arc::default(),
        opening,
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

type Pacer = Box<dyn FnMut(Duration) + Send>;

const HARDWARE_WRITE_TIMEOUT: Duration = Duration::from_millis(750);

struct FramePipe {
    stdin: std::fs::File,
    progress: Arc<InputProgress>,
    write_deadline: Option<Instant>,
    start: Instant,
    pace: Option<Pacer>,
}

impl Write for FramePipe {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        // Linux may return a partial count on SO_SNDTIMEO. Don't let
        // write_all start a second full timeout for the same stalled frame.
        let result = if self.write_deadline.is_some_and(|t| Instant::now() >= t) {
            Err(std::io::ErrorKind::TimedOut.into())
        } else {
            self.stdin.write(bytes)
        };
        result.inspect_err(|error| {
            if matches!(
                error.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) {
                self.progress.stalled_at.get_or_init(Instant::now);
            }
        })
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stdin.flush()
    }
}

struct StreamConfig {
    input: VideoInput,
    width: u32,
    height: u32,
    devices: AudioDevices,
    variable_rate: Option<&'static str>,
    progress: bool,
    ready: mpsc::SyncSender<()>,
}

impl StreamConfig {
    fn launch(&self, codec: &Codec, output: &Path) -> Result<(Encoders, FramePipe), String> {
        let input = self.input;
        let devices = &self.devices;
        let hardware = *codec != Codec::X264;
        let start = Instant::now();
        let (args, writer_args) = encoder_args(
            codec,
            input,
            self.width,
            self.height,
            devices,
            wallclock_origin_offset().as_deref(),
            self.variable_rate,
        );
        let mut command = Command::new("ffmpeg");
        command.args(args).stdin(Stdio::piped());
        // In this path the video process has no audio streams, so the
        // reported output timestamp always belongs to the video.
        let pace = if self.progress && matches!(input, VideoInput::TimedWindow) {
            video_pacer(&mut command).map(|pace| Box::new(pace) as Pacer)
        } else {
            None
        };
        // Bound writes to a stalled driver. Large window frames also
        // benefit from the socket buffer on rawvideo-only FFmpeg builds,
        // where finishing a read late pushes video behind live audio.
        let pair = if hardware {
            Some(UnixStream::pair().map_err(|e| e.to_string())?)
        } else if self.variable_rate.is_some() {
            UnixStream::pair().ok()
        } else {
            None
        };
        let stream = if let Some((read, write)) = pair {
            if hardware {
                write
                    .set_write_timeout(Some(HARDWARE_WRITE_TIMEOUT))
                    .map_err(|e| e.to_string())?;
                if writer_args.is_none() {
                    command.args(["-frag_duration", "500000"]);
                }
            } else if writer_args.is_some() {
                // This process only encodes video. Allow slow x264 frames
                // to make progress, but don't block forever if the consumer
                // stops reading. SO_SNDTIMEO returns a partial count on
                // progress, and WouldBlock only when no byte was accepted.
                write
                    .set_write_timeout(Some(Duration::from_secs(2)))
                    .map_err(|e| e.to_string())?;
            }
            command.stdin(Stdio::from(OwnedFd::from(read)));
            Some(OwnedFd::from(write))
        } else {
            None
        };
        let ready = devices.dual().then(|| self.ready.clone());
        let mut video = spawn_encoder(
            command,
            output,
            writer_args.as_ref().and(devices.packet_pipe),
            ready.clone().filter(|_| writer_args.is_none()),
            pace.is_some(),
        )?;
        let mux = if let Some(args) = writer_args {
            let packets = video.child.stdout.take().ok_or_else(|| {
                crate::ui_text("无法读取编码画面", "Couldn’t read the encoded video.").to_string()
            })?;
            let mut writer = Command::new("ffmpeg");
            writer.args(args).stdin(packets);
            Some(spawn_encoder(writer, output, None, ready, false)?)
        } else {
            None
        };
        let stdin = std::fs::File::from(
            stream
                .or_else(|| video.child.stdin.take().map(OwnedFd::from))
                .ok_or_else(|| {
                    crate::ui_text("ffmpeg stdin 不可用", "Couldn’t send frames to ffmpeg.")
                        .to_string()
                })?,
        );
        let progress = Arc::clone(&video.input);
        Ok((
            Encoders {
                video,
                mux,
                hardware,
            },
            FramePipe {
                stdin,
                progress,
                write_deadline: hardware.then_some(start),
                start,
                pace,
            },
        ))
    }

    fn write(
        &self,
        pipe: &mut FramePipe,
        frame: &[u8],
        timestamp: Option<Instant>,
    ) -> Result<(), String> {
        if let Some(deadline) = &mut pipe.write_deadline {
            *deadline = Instant::now() + HARDWARE_WRITE_TIMEOUT;
        }
        let time = timestamp.map_or(Duration::ZERO, |t| t.saturating_duration_since(pipe.start));
        let result = if timestamp.is_none() && matches!(self.input, VideoInput::TimedWindow) {
            pipe.write_all(&capture_time::header(self.width, self.height))
        } else {
            Ok(())
        };
        let raw_audio = matches!(self.input, VideoInput::Raw(_))
            && (self.devices.system.is_some() || self.devices.microphone.is_some());
        if raw_audio {
            pipe.progress.writing_raw.store(true, Ordering::Release);
        }
        let result = result.and_then(|()| self.input.write(pipe, frame, time));
        if raw_audio {
            pipe.progress.writing_raw.store(false, Ordering::Release);
        }
        result.map_err(|error| {
            if timestamp.is_none() {
                write_first_frame_error(&error, crate::interface_is_english())
            } else {
                write_screen_frame_error(&error, crate::interface_is_english())
            }
        })?;
        if let Some(pace) = pipe.pace.as_mut().filter(|_| timestamp.is_some()) {
            pace(time);
        }
        Ok(())
    }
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
    let pixel_format = match input {
        VideoInput::TimedWindow => "bgr0",
        VideoInput::Raw(format) => format,
    };
    let codec = Codec::preferred(latest.width, latest.height, pixel_format);
    let (ready, started) = mpsc::sync_channel(1);
    let config = StreamConfig {
        input,
        width: latest.width,
        height: latest.height,
        variable_rate,
        progress,
        devices: devices.clone(),
        ready: ready.clone(),
    };
    let (processes, pipe) = config.launch(&codec, output)?;
    let hardware = processes.hardware;
    let mut retry = Some(crate::recording::software_output(output));
    let encoders = Arc::new(Mutex::new(Some(processes)));
    let stopped_at = Arc::new(OnceLock::new());
    let closed = portal.as_ref().map(PortalRecorder::session_closed_flag);
    let writers = Arc::clone(&encoders);
    let stopping = Arc::clone(&stopped_at);
    let mut feed = Some(pipe);
    let mut write = move |frame: &[u8], time: Option<Instant>, live: bool| {
        let pipe = feed.as_mut().unwrap();
        let Err(error) = config.write(pipe, frame, time) else {
            return Ok(());
        };
        if !hardware && pipe.progress.stalled_at.get().is_none() {
            return Err(error);
        }
        let cancelled = || {
            stopping.get().is_some()
                || closed
                    .as_ref()
                    .is_some_and(|flag| flag.load(Ordering::SeqCst))
        };
        let Some(next) = retry.take().filter(|_| live && !cancelled()) else {
            return Err(error);
        };
        // Release stdin before competing with stop(), which can be waiting
        // for EOF. Do not let the watchdog finalize files during this swap.
        drop(feed.take());
        let mut guard = writers.lock();
        let Some(previous) = guard.take() else {
            return Err(error);
        };
        previous.finish(true, crate::interface_is_english())?;
        if cancelled() {
            return Err(error);
        }
        // Keep the original XComposite/PipeWire source, device selection,
        // dimensions and frame. Both A/V clocks restart together in part 2.
        let (software, mut pipe) = config.launch(&Codec::X264, &next)?;
        *guard = Some(software);
        drop(guard);
        config.write(&mut pipe, frame, None)?;
        feed = Some(pipe);
        Ok(())
    };
    write(&latest.bytes, None, true)?;
    // The first queued frame can fill the OS pipe while FFmpeg initializes.
    // Confirm one more completed write before the caller starts timed actions.
    let mut video_ready = (portal.is_none() && !devices.dual()).then_some(ready);
    let stop = Arc::clone(&stopped_at);
    let pump = thread::spawn(move || {
        let mut written = Instant::now();
        let mut next = written;
        let mut outcome = Ok(());
        while stop.get().is_none() {
            // 静止窗口在下一帧间隔就可复用首帧确认启动，之后再恢复低频保活。
            let repeat_after = if video_ready.is_some() {
                FRAME_PERIOD
            } else {
                Duration::from_millis(500)
            };
            let frame = source.next_frame(&mut next, &mut latest.bytes);
            let captured = match frame {
                Ok(Some((frame, captured))) => {
                    latest.set(frame)?;
                    captured
                }
                _ if stop.get().is_some() => break,
                // Keep timestamps and MP4 fragments advancing without sampling
                // elsewhere when the source is static, hidden or being remapped.
                Ok(None) if written.elapsed() < repeat_after => continue,
                Ok(None) => Instant::now(),
                Err(error) => {
                    outcome = Err(error);
                    break;
                }
            };
            if stop.get().is_some() {
                break;
            }
            write(&latest.bytes, Some(captured), true)?;
            written = match input {
                VideoInput::TimedWindow => captured,
                VideoInput::Raw(_) => Instant::now(),
            };
            if let Some(ready) = video_ready.take() {
                let _ = ready.send(());
            }
        }
        // A blocked write can finish long after Stop. Don't include that
        // wait in the last frame, or append an empty block after a failed read.
        let end = stop.get().copied().unwrap_or_else(Instant::now);
        if !latest.bytes.is_empty()
            && end.saturating_duration_since(written) > FRAME_PERIOD
            && (matches!(input, VideoInput::TimedWindow) || end.elapsed() < FRAME_PERIOD)
        {
            write(&latest.bytes, Some(end), false)?;
        }
        outcome // dropping stdin flushes the encoder, including on source loss
    });
    Ok(ActiveRecording {
        encoders,
        started,
        portal,
        stopped_at,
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

    #[test]
    fn hardware_timeout_covers_all_writes_of_a_frame() {
        let (_read, write) = UnixStream::pair().unwrap();
        let now = Instant::now();
        let mut pipe = FramePipe {
            stdin: std::fs::File::from(OwnedFd::from(write)),
            progress: Arc::default(),
            write_deadline: Some(now),
            start: now,
            pace: None,
        };
        let error = pipe.write_all(b"delayed").unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
        assert!(pipe.progress.stalled_at.get().is_some());
        pipe.write_deadline = None;
        pipe.write_all(b"software").unwrap();
    }

    #[test]
    fn stalled_input_unblocks_stop_but_a_closed_pipe_is_not_a_stall() {
        let (read, write) = UnixStream::pair().unwrap();
        write
            .set_write_timeout(Some(Duration::from_millis(30)))
            .unwrap();
        let mut pipe = FramePipe {
            stdin: std::fs::File::from(OwnedFd::from(write)),
            progress: Arc::default(),
            write_deadline: None,
            start: Instant::now(),
            pace: None,
        };
        pipe.write_all(b"first frame").unwrap();
        assert!(pipe.progress.stalled_at.get().is_none());
        let mut encoder = Encoder {
            child: Command::new("sleep").arg("5").spawn().unwrap(),
            input: Arc::clone(&pipe.progress),
            opening: None,
            diagnostic: mpsc::channel().1,
            mixed: None,
        };
        let pump = thread::spawn(move || {
            let data = vec![0; 1024 * 1024];
            while pipe.write_all(&data).is_ok() {}
            pipe
        });
        let start = Instant::now();
        let error = encoder.finish(Duration::from_secs(4), true).unwrap_err();
        assert_eq!(
            error,
            wait_ffmpeg_error(&"ffmpeg took too long to finish.", true)
        );
        assert!(encoder.child.try_wait().unwrap().is_some());
        assert!(start.elapsed() < Duration::from_secs(3));
        let mut pipe = pump.join().unwrap();
        assert!(pipe.progress.stalled_at.get().is_some());
        drop(read);
        pipe.progress = Arc::default();
        assert!(pipe.write_all(b"closed").is_err());
        assert!(pipe.progress.stalled_at.get().is_none());
    }

    #[test]
    fn stopping_interrupts_a_blocked_raw_reader_but_allows_the_muxer_to_drain() {
        use std::os::unix::process::ExitStatusExt;

        let fixture = |delay: &str| {
            let mut child = Command::new("sleep");
            child.arg(delay);
            // Test runners can inherit an ignored SIGINT from a background
            // shell. FFmpeg normally installs a handler for this signal.
            unsafe {
                child.pre_exec(|| {
                    libc::signal(libc::SIGINT, libc::SIG_DFL);
                    Ok(())
                });
            }
            Encoder {
                child: child.spawn().unwrap(),
                input: Arc::default(),
                opening: None,
                diagnostic: mpsc::channel().1,
                mixed: None,
            }
        };
        let mut encoder = fixture("5");
        encoder.input.writing_raw.store(true, Ordering::Release);
        assert!(encoder.finish(Duration::from_secs(4), true).is_err());
        assert_eq!(encoder.child.wait().unwrap().signal(), Some(libc::SIGINT));

        let mut mux = fixture("0.25");
        mux.finish(Duration::from_secs(4), true).unwrap();
    }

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
    fn opening_copy_is_bounded_and_keeps_the_incomplete_media_tail() {
        let header = b"\x00\x00\x00\x08ftyp\x00\x00\x00\x08moov";
        let fragment = b"\x00\x00\x00\x08moof\x00\x00\x00\x0cmdatdata";
        let mut source = header.to_vec();
        source.extend(fragment.repeat(9));
        let mut result = Vec::new();
        write_opening(source.as_slice(), &mut result).unwrap();
        assert_eq!(result, source[..header.len() + fragment.len() * 8]);

        source.truncate(header.len() + fragment.len() * 2 - 1);
        result.clear();
        write_opening(source.as_slice(), &mut result).unwrap();
        assert_eq!(result, source);
    }

    #[test]
    #[ignore = "requires FFmpeg with libx264, tee, nut and the noise drop expression"]
    fn bounded_opening_matches_the_full_video_frame_for_frame() {
        let features = ffmpeg_features(true).unwrap();
        if !matches!(
            features.packet_pipe,
            Some(PacketPipe::NutWithOpening {
                packet_filter: true
            })
        ) {
            eprintln!("skipping: FFmpeg noise has no drop expression");
            return;
        }
        check_opening(true);
    }

    #[test]
    #[ignore = "requires FFmpeg with libx264, tee and nut"]
    fn opening_without_a_packet_filter_preserves_the_same_frames() {
        check_opening(false);
    }

    fn check_opening(packet_filter: bool) {
        let dir = std::env::temp_dir().join(format!(
            "snapshot-tee-{packet_filter}-|:{}",
            std::process::id()
        ));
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
        let copy = configure_output(
            &mut cmd,
            &output,
            Some(PacketPipe::NutWithOpening { packet_filter }),
        )
        .unwrap();
        let packets = cmd.output().unwrap();
        drop(cmd);
        if let Some(copy) = copy {
            copy.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        }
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
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
                    &Codec::X264,
                    VideoInput::Raw(pixel_format),
                    1920,
                    1080,
                    &devices,
                    Some(origin),
                    None,
                );
                assert_eq!(mux.is_some(), offset.is_some());
                let (large, _) = encoder_args(
                    &Codec::X264,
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
            &Codec::X264,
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
            &Codec::X264,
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
    fn delayed_video_header_does_not_move_or_trim_the_first_words() {
        // Replay two device clocks without a real microphone or sleeps.
        // The first has 440 ms of queued audio. The second wakes late and
        // its initial latency estimate takes one second to settle.
        for (first, settled, arrival) in [(0.30, 0.30, 0.76), (0.86, 1.19, 1.21)] {
            let tone = format!(
                "sine=r=48000:f=431:d=4,asetnsamples=n=960:p=0,\
                 asetpts='PTS+({first}+({settled}-{first})*min(N/48000,1))/TB'"
            );
            let mut args = Vec::new();
            add_audio_output(&mut args, 2, Some("-0.0"));
            args.truncate(args.iter().position(|s| s == "-c:a").unwrap());
            let graph = args.iter_mut().find(|a| a.contains("amix=")).unwrap();
            *graph = graph.replace("time(0)", &arrival.to_string());
            let pcm = Command::new("ffmpeg")
                .args(["-v", "error", "-copyts", "-f", "lavfi", "-i", &tone])
                .args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=mono:d=3"])
                .args(&args)
                .args(["-ar", "8000", "-ac", "1", "-f", "s16le", "-"])
                .output()
                .unwrap();
            assert!(
                pcm.status.success(),
                "{}",
                String::from_utf8_lossy(&pcm.stderr)
            );
            let samples = pcm.stdout.as_chunks::<2>().0;
            let first_tone = samples
                .iter()
                .position(|s| i16::from_le_bytes(*s).unsigned_abs() > 100)
                .unwrap();
            assert!((first_tone as f64 / 8000.0 - settled).abs() < 0.01);
            assert!(((samples.len() - first_tone) as f64 / 8000.0 - 4.0).abs() < 0.01);
            assert!(samples[first_tone..]
                .as_chunks::<160>()
                .0
                .iter()
                .all(|block| {
                    block
                        .iter()
                        .any(|s| i16::from_le_bytes(*s).unsigned_abs() > 100)
                }));
        }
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
            &Codec::X264,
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
                &Codec::X264,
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
                &Codec::X264,
                VideoInput::Raw("bgr0"),
                1920,
                1080,
                &devices,
                Some(origin),
                None,
            );
            let (small, helper) = encoder_args(
                &Codec::X264,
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
                &Codec::X264,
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
                &Codec::X264,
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
            encoders: Arc::new(Mutex::new(Some(Encoders {
                video: Encoder {
                    child: killed_child,
                    input: Arc::default(),
                    opening: None,
                    diagnostic: diag_rx,
                    mixed: None,
                },
                mux: None,
                hardware: false,
            }))),
            started: mpsc::sync_channel(1).1,
            stopped_at: Arc::new(OnceLock::new()),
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
        let deadline = Instant::now() + Duration::from_millis(25);
        let timeout_err =
            wait_for_child(&mut hung, || Instant::now() >= deadline, true).unwrap_err();
        assert_eq!(timeout_err, "ffmpeg took too long to finish.");
        assert!(!has_han(&timeout_err));
    }
}
