//! 窗口录制：ScreenCaptureKit，经 Swift sidecar（snapshot-recorder）调用。
//!
//! sidecar 约定：启动后在 stdout 输出一行 `READY …` 或 `ERROR …`；
//! stdin 收到 `q` 后收尾退出；异常原因写在 stderr。

use crate::recording::{
    child::{exit_diagnostic, protect_output, read_diagnostic_tail},
    RecordOptions,
};
use objc2::rc::autoreleasepool;
use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

const MACOS_RECORDER_HELPER: &str = "snapshot-recorder";

pub(crate) fn recorder_program() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let bundled = exe.with_file_name(MACOS_RECORDER_HELPER);
        if bundled.is_file() {
            return bundled;
        }
    }

    let triple = if cfg!(target_arch = "aarch64") {
        "aarch64-apple-darwin"
    } else {
        "x86_64-apple-darwin"
    };
    let prepared =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("{MACOS_RECORDER_HELPER}-{triple}"));
    if prepared.is_file() {
        return prepared;
    }

    PathBuf::from(MACOS_RECORDER_HELPER)
}

/// 录制组件在不在、能不能跑（给「本机能力」一栏用）
pub(crate) fn probe() -> Result<(), String> {
    let output = Command::new(recorder_program())
        .arg("--probe")
        .output()
        .map_err(|_| "未找到 ScreenCaptureKit 录制组件，请重新安装应用".to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err("ScreenCaptureKit 录制组件不可用，请重新安装应用".into())
    }
}

/// 一次进行中的录制
pub(crate) struct Recording {
    child: Child,
    diagnostic: mpsc::Receiver<String>,
    phase: mpsc::Receiver<Phase>,
}

enum Phase {
    Interrupted,
    Finalizing,
}

impl Recording {
    /// sidecar 自己退出了（崩溃、权限被撤等）就返回原因
    pub(crate) fn exit_reason(&mut self) -> Option<String> {
        if self.phase.try_recv().is_ok() {
            return Some("录制组件意外停止".into());
        }
        let status = match self.child.try_wait() {
            Ok(status) => status?,
            Err(error) => return Some(format!("读取录制组件状态失败：{error}")),
        };
        Some(format!("录制进程意外退出（{status}）"))
    }

    pub(crate) fn stop(mut self) -> Result<(), String> {
        // Closing stdin also requests a graceful stop if the write fails.
        if let Some(mut stdin) = self.child.stdin.take() {
            let _ = stdin.write_all(b"q\n");
        }
        // Stopping the streams and flushing the writer have independent deadlines.
        // The sidecar gives finishWriting 30s. Let it exit and flush diagnostics.
        let mut deadline = std::time::Instant::now() + Duration::from_secs(45);
        let status = loop {
            if matches!(self.phase.try_recv(), Ok(Phase::Finalizing)) {
                deadline = std::time::Instant::now() + Duration::from_secs(45);
            }
            match self.child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if std::time::Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(20));
                }
                Ok(None) => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    return Err("录制组件停止或封装超时".into());
                }
                Err(error) => {
                    return Err(format!("等待录制组件结束失败：{error}"));
                }
            }
        };
        if status.success() {
            return Ok(());
        }
        let detail = exit_diagnostic(&self.diagnostic);
        let message = if detail.is_empty() {
            format!("录制停止异常（{status}）")
        } else {
            format!("录制停止异常：{detail}")
        };
        Err(message)
    }
}

pub(crate) fn start_recording(
    window_id: u32,
    options: &RecordOptions,
    output: &Path,
) -> Result<(Recording, Option<String>), String> {
    let mut command = Command::new(recorder_program());
    command
        .arg("--window-id")
        .arg(window_id.to_string())
        .arg("--output")
        .arg(output);
    if options.include_cursor {
        command.arg("--include-cursor");
    }
    if options.system_audio {
        command.arg("--system-audio");
    }
    if options.microphone {
        command.arg("--microphone");
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    protect_output(&mut command, output);
    let mut child = command
        .spawn()
        .map_err(|error| format!("无法启动 ScreenCaptureKit 录制组件：{error}"))?;
    let (log, diagnostic) = mpsc::sync_channel(1);
    if let Some(stderr) = child.stderr.take() {
        thread::spawn(move || {
            let _ = log.send(read_diagnostic_tail(stderr));
        });
    }
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "录制组件 stdout 不可用".to_string())?;
    let (sender, receiver) = mpsc::sync_channel(1);
    let (phase_tx, phase) = mpsc::sync_channel(2);
    thread::spawn(move || {
        // A hidden app can be suspended while its recorder keeps capturing.
        // Tie the activity to this child's status pipe, including startup and
        // finalization. Idle system sleep stays under the user's control.
        autoreleasepool(|_| {
            let process = NSProcessInfo::processInfo();
            let activity = process.beginActivityWithOptions_reason(
                NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
                &NSString::from_str("Screen recording"),
            );
            let mut reader = BufReader::new(stdout);
            let mut first = String::new();
            let result = reader
                .read_line(&mut first)
                .map(|_| first.trim().to_string())
                .map_err(|error| error.to_string());
            let _ = sender.send(result);

            // 保持 stdout 管道打开并排空 FINISHED，避免 sidecar 收尾时遭遇 SIGPIPE。
            for line in reader.lines().map_while(Result::ok) {
                let state = match line.as_str() {
                    "INTERRUPTED" => Phase::Interrupted,
                    "FINALIZING" => Phase::Finalizing,
                    _ => continue,
                };
                let _ = phase_tx.try_send(state);
            }
            // SAFETY: this is the token returned by the matching begin call.
            unsafe { process.endActivity(&activity) };
        });
    });

    let line = match receiver.recv_timeout(Duration::from_secs(20)) {
        Ok(Ok(line)) => line,
        Ok(Err(error)) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("读取录制组件启动状态失败：{error}"));
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err("等待 ScreenCaptureKit 首帧超时".into());
        }
    };

    if line.starts_with("READY ") {
        return Ok((
            Recording {
                child,
                diagnostic,
                phase,
            },
            None,
        ));
    }

    let _ = child.kill();
    let _ = child.wait();
    if let Some(message) = line.strip_prefix("ERROR ") {
        Err(message.to_string())
    } else if line.is_empty() {
        let detail = exit_diagnostic(&diagnostic);
        Err(if detail.is_empty() {
            "ScreenCaptureKit 录制组件启动后没有返回状态".into()
        } else {
            detail
        })
    } else {
        Err(format!("录制组件返回了未知状态：{line}"))
    }
}
