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
            Err(detail) => Err(format!(
                "当前是 {} 会话且没有 X11 DISPLAY。门户录制不可用：{detail}",
                display_server_label()
            )),
        };
    }
    if x11_display().is_some() {
        return Ok(RecordingBackend::X11Grab {
            xwayland_only: false,
        });
    }
    Err(format!(
        "当前是 {} 会话且没有 X11 DISPLAY，窗口录制需要 X11/XWayland 或可用的 xdg-desktop-portal ScreenCast",
        display_server_label()
    ))
}

fn ensure_ffmpeg() -> Result<(), String> {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return Err("未找到 ffmpeg，请安装后将它加入 PATH（如 apt install ffmpeg）".into());
    }
    Ok(())
}

/// 探测 session bus 上 ScreenCast portal 是否存在（不弹授权框）。
pub fn portal_screencast_available() -> Result<(), String> {
    let conn = zbus::blocking::Connection::session()
        .map_err(|error| format!("无法连接 session D-Bus（ScreenCast 需要）：{error}"))?;
    let proxy = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.DBus.Introspectable",
    )
    .map_err(|error| format!("xdg-desktop-portal 不可用：{error}"))?;
    let xml: String = proxy
        .call("Introspect", &())
        .map_err(|error| format!("无法探测 portal：{error}"))?;
    if !xml.contains("org.freedesktop.portal.ScreenCast") {
        return Err(
            "桌面未提供 org.freedesktop.portal.ScreenCast（请安装 xdg-desktop-portal 及对应后端，如 portal-gtk / portal-gnome / portal-kde）"
                .into(),
        );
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
        .map_err(|_| "未找到 pactl；Linux 音频录制需要 PulseAudio 或 PipeWire-Pulse".to_string())?;
    if !output.status.success() {
        return Err("无法读取 PulseAudio/PipeWire 音频输入设备".into());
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
        .map_err(|_| "无法检查 ffmpeg 的 PulseAudio 支持".to_string())?;
    let listing = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if listing.contains("pulse") {
        Ok(())
    } else {
        Err("当前 ffmpeg 未编译 PulseAudio 输入支持".into())
    }
}

fn system_audio_source() -> Result<String, String> {
    pulse_ffmpeg_available()?;
    let sink = Command::new("pactl")
        .args(["get-default-sink"])
        .output()
        .map_err(|_| "未找到 pactl；无法定位系统播放设备".to_string())?;
    if !sink.status.success() {
        return Err("没有可用的默认系统播放设备".into());
    }
    let sink = String::from_utf8_lossy(&sink.stdout).trim().to_string();
    if sink.is_empty() {
        return Err("没有可用的默认系统播放设备".into());
    }
    let monitor = format!("{sink}.monitor");
    if pulse_sources()?.iter().any(|source| source == &monitor) {
        Ok(monitor)
    } else {
        Err("默认播放设备没有可录制的 monitor 输入".into())
    }
}

fn microphone_source() -> Result<String, String> {
    pulse_ffmpeg_available()?;
    let source = Command::new("pactl")
        .args(["get-default-source"])
        .output()
        .map_err(|_| "未找到 pactl；无法定位默认麦克风".to_string())?;
    if !source.status.success() {
        return Err("没有可用的默认麦克风输入".into());
    }
    let source = String::from_utf8_lossy(&source.stdout).trim().to_string();
    if source.is_empty() || source.ends_with(".monitor") {
        return Err("没有可用的默认麦克风输入".into());
    }
    if pulse_sources()?.iter().any(|item| item == &source) {
        Ok(source)
    } else {
        Err("默认麦克风没有可录制的 PulseAudio/PipeWire 输入".into())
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

fn append_audio_inputs(command: &mut Command, inputs: &[AudioInput]) {
    for input in inputs {
        command.args(["-thread_queue_size", "512", "-f", "pulse", "-i"]);
        command.arg(&input.source);
    }
}

fn append_mux_args(command: &mut Command, audio_inputs: &[AudioInput]) {
    command.args(["-map", "0:v:0"]);
    match audio_inputs.len() {
        0 => {}
        1 => {
            command.args(["-map", "1:a:0", "-c:a", "aac", "-b:a", "160k"]);
        }
        count => {
            let filter = audio_inputs
                .iter()
                .enumerate()
                .map(|(index, _)| format!("[{}:a:0]", index + 1))
                .collect::<String>()
                + &format!("amix=inputs={count}:duration=longest:dropout_transition=0[mixed]");
            command.args([
                "-filter_complex",
                &filter,
                "-map",
                "[mixed]",
                "-c:a",
                "aac",
                "-b:a",
                "160k",
            ]);
        }
    }
}

/// 组装 x11grab 输入参数：`-f x11grab … -i :N.N+x,y`
///
/// 旧实现写死 `:0.0`，远程桌面 / 多显示 / `DISPLAY=:3` 会录错屏。
pub fn build_ffmpeg_grab_args(target_id: u32, include_cursor: bool) -> Result<Vec<String>, String> {
    ensure_ffmpeg()?;
    let display = x11_display().ok_or("x11grab 需要 $DISPLAY")?;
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
    diagnostic: std::sync::mpsc::Receiver<String>,
}

impl ActiveRecording {
    pub fn exit_reason(&mut self) -> Option<String> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(format!("录制进程意外退出（{status}）")),
            Ok(None) if self.portal.as_ref().is_some_and(|p| p.pump.is_finished()) => {
                Some("屏幕共享数据流意外中断".into())
            }
            Ok(None) => None,
            Err(error) => Some(format!("录制进程意外退出：{error}")),
        }
    }

    /// 优雅停止：portal 先停 PipeWire 泵，再 EOF/quit ffmpeg。
    pub fn stop(mut self) -> Result<(), String> {
        let mut stop_error = None;
        let mut pump = None;
        if let Some(portal) = self.portal.take() {
            portal.stop_flag.store(true, Ordering::SeqCst);
            if let Err(error) = portal.video_recorder.stop() {
                stop_error = Some(format!("停止 ScreenCast 失败：{error}"));
            }
            pump = Some(portal.pump);
        }
        match self.stop_kind {
            StopKind::FfmpegQuit => {
                if let Some(stdin) = self.child.stdin.as_mut() {
                    if let Err(error) = stdin.write_all(b"q\n") {
                        stop_error.get_or_insert_with(|| format!("通知 ffmpeg 停止失败：{error}"));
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
        let status = wait_for_child(&mut self.child, Duration::from_secs(45))
            .map_err(|e| format!("等待 ffmpeg 收尾失败：{e}"))?;
        if let Some(pump) = pump {
            if let Err(error) = pump
                .join()
                .unwrap_or_else(|_| Err("写帧线程异常退出".into()))
            {
                stop_error.get_or_insert(error);
            }
        }
        if !status.success() {
            let detail = exit_diagnostic(&self.diagnostic);
            return Err(format!("ffmpeg 收尾失败（{status}） {detail}"));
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
) -> Result<std::process::ExitStatus, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("ffmpeg 收尾超时".into());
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
            let _ = ready.send(Err(format!("启动 ffmpeg 失败：{error}")));
        }
    });
    let child = receiver.recv().map_err(|_| "ffmpeg 启动线程意外退出")??;
    Ok((child, diagnostic))
}

fn start_x11_recording(
    target_id: u32,
    include_cursor: bool,
    audio_inputs: &[AudioInput],
    output: &Path,
) -> Result<ActiveRecording, String> {
    let mut command = Command::new("ffmpeg");
    command.arg("-n");
    for arg in build_ffmpeg_grab_args(target_id, include_cursor)? {
        command.arg(arg);
    }
    append_audio_inputs(&mut command, audio_inputs);
    command.args([
        "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-crf", "23",
    ]);
    append_mux_args(&mut command, audio_inputs);
    let (child, diagnostic) = spawn_encoder(command, output)?;
    Ok(ActiveRecording {
        child,
        stop_kind: StopKind::FfmpegQuit,
        portal: None,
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
        .map_err(|_| {
            let _ = video_recorder.stop();
            "等待 ScreenCast 画面超时（请在弹窗中选择屏幕/窗口并允许共享）".to_string()
        })?;

    let width = first.width & !1;
    let height = first.height & !1;
    if width < 2 || height < 2 {
        let _ = video_recorder.stop();
        return Err("ScreenCast 画面尺寸无效".into());
    }

    let mut command = Command::new("ffmpeg");
    command.args([
        "-n",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-video_size",
        &format!("{width}x{height}"),
        "-framerate",
        "30",
        // The portal may deliver 60 fps, 5 fps or only changed frames. Treating
        // every arrival as exactly 1/30 s silently changes video speed vs audio.
        "-use_wallclock_as_timestamps",
        "1",
        "-i",
        "pipe:0",
    ]);
    append_audio_inputs(&mut command, audio_inputs);
    command.args([
        "-r", "30", "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-crf", "23",
    ]);
    append_mux_args(&mut command, audio_inputs);
    // 门户的视频通过 stdin 输入。停止时关闭该管道，但 PulseAudio 输入仍是实时流；
    // shortest 让 FFmpeg 在视频 EOF 后结束并封装 MP4，而不是继续等待音频设备。
    if !audio_inputs.is_empty() {
        command.arg("-shortest");
    }
    let (mut child, diagnostic) = spawn_encoder(command, output).inspect_err(|_| {
        let _ = video_recorder.stop();
    })?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "ffmpeg stdin 不可用".to_string())?;

    let stop_flag = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop_flag);

    let mut latest = fit_frame(first, width, height)
        .and_then(|frame| {
            stdin.write_all(&frame)?;
            Ok(frame)
        })
        .map_err(|error| {
            let _ = video_recorder.stop();
            let _ = child.kill();
            let _ = child.wait();
            format!("写入首帧失败：{error}")
        })?;

    let pump = thread::spawn(move || {
        let mut written = Instant::now();
        let write = |input: &mut std::process::ChildStdin, frame: &[u8]| {
            input
                .write_all(frame)
                .map_err(|e| format!("写入屏幕画面失败：{e}"))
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
                    return Err("屏幕共享数据流意外中断".into());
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
    let invalid = || std::io::Error::new(std::io::ErrorKind::InvalidData, "画面数据不完整");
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
}
