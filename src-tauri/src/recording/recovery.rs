//! Keep a receipt in the app profile before an encoder starts. Only these
//! sessions are candidates for recovery; never import arbitrary user videos.
use super::*;
use std::io::{self, Read};

#[derive(Serialize, Deserialize)]
pub(super) struct Clip {
    pub target: String,
    pub app_id: Option<String>,
    pub started_at: u64,
    pub output: PathBuf,
}

fn receipts(index: &Path) -> PathBuf {
    index.with_file_name("recording-recovery")
}

impl Clip {
    fn id(&self) -> String {
        self.output
            .parent()
            .and_then(Path::file_name)
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    fn receipt(&self, index: &Path) -> PathBuf {
        receipts(index).join(format!("{}.json", self.id()))
    }

    pub fn track(&self, index: &Path) -> Result<(), String> {
        write_json_atomic(&self.receipt(index), self).inspect_err(|_| {
            if let Some(parent) = self.output.parent() {
                let _ = fs::remove_dir(parent);
            }
        })
    }

    // Success means a normal recording. A recovered clip still reports the
    // original problem and the path; the UI must never promise a complete take.
    pub fn finish(&self, index: &Path, mut problem: Option<String>) -> Result<(), String> {
        // Keep the receipt on transient failures (full disk, offline drive, read
        // error). Restart can retry without the user locating the source file.
        let resolved = || {
            let _ = fs::remove_file(self.receipt(index));
        };
        let output = &self.output;
        let stage = output.parent().ok_or("录像路径无效")?;
        let raw = || {
            format!(
                "{}\n{}",
                ui_text("保留的录制原件", "Recording source retained at"),
                output.display()
            )
        };
        let meta = match fs::symlink_metadata(output) {
            Ok(meta) if meta.is_file() => meta,
            Ok(_) => return Err("录像路径无效".into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if stage.is_dir() {
                    resolved();
                    let _ = fs::remove_dir(stage);
                }
                return Err(problem
                    .unwrap_or_else(|| format!("录制文件不可用：{} ({e})", output.display())));
            }
            Err(e) => return Err(format!("{e}\n{}", output.display())),
        };
        if meta.len() == 0 {
            resolved();
            let _ = fs::remove_file(output);
            let _ = fs::remove_dir(stage);
            return Err(problem.unwrap_or_else(|| {
                ui_text("没有收到可保存的视频帧", "No video frames were saved").into()
            }));
        }
        let end = mp4::valid_prefix(output).map_err(|e| {
            if e.kind() == io::ErrorKind::InvalidData {
                resolved();
            }
            format!(
                "{} ({e})\n{}",
                problem
                    .as_deref()
                    .unwrap_or(ui_text("录制文件不完整", "Incomplete recording")),
                raw()
            )
        })?;
        let current = fs::symlink_metadata(output).map_err(|e| format!("{e}\n{}", raw()))?;
        if current.len() != meta.len() || current.modified().ok() != meta.modified().ok() {
            return Err(format!("录像仍在写入，将在下次启动时重试\n{}", raw()));
        }
        let trimmed = end < meta.len();
        let recovered;
        let source = if trimmed {
            // Never truncate in place. A damaged last fragment may contain more
            // data than we can currently recover, and copying can hit ENOSPC.
            recovered = copy_prefix(output, end).map_err(|e| format!("{e}\n{}", raw()))?;
            problem.get_or_insert_with(|| {
                ui_text("录像末尾不完整", "Incomplete final fragment").into()
            });
            &recovered
        } else {
            output
        };
        let time = chrono::DateTime::from_timestamp_millis(self.started_at as i64)
            .ok_or("录像路径无效")?
            .with_timezone(&Local);
        let stem = format!(
            "{}-{}",
            ui_text("应用快照", "Snapshot"),
            time.format("%Y-%m-%d_%H-%M-%S")
        );
        let path = publish(source, &stem).map_err(|e| {
            if trimmed {
                let _ = fs::remove_file(source);
            }
            format!("{e}\n{}", raw())
        })?;
        let record = RecordingRecord {
            id: self.id(),
            file_name: path.file_name().unwrap().to_string_lossy().into_owned(),
            app_name: if problem.is_some() {
                format!("{} · {}", self.target, ui_text("已恢复", "Recovered"))
            } else {
                self.target.clone()
            },
            app_id: self.app_id.clone(),
            created_at: self.started_at,
            size_bytes: end,
            favorite: false,
            pinned: false,
            managed: true,
        };
        let indexed = register(index, &path, record);
        // The file now exists in the user's recording directory even if the
        // history index could not be updated. Don't duplicate it next launch.
        resolved();
        indexed.map_err(|e| {
            format!(
                "{}\n{}\n{e}",
                ui_text(
                    "录像已保存，未能加入历史",
                    "Recording saved but not added to History"
                ),
                path.display()
            )
        })?;
        let _ = fs::remove_file(source);
        let _ = fs::remove_dir(stage);
        if let Some(reason) = problem {
            let mut message = format!(
                "{}\n{}\n{}",
                reason,
                ui_text(
                    "已将可恢复的录像加入历史，请检查完整性",
                    "Recovered to History. Check the recording for missing content."
                ),
                path.display()
            );
            if trimmed {
                message.push_str(&format!("\n{}", raw()));
            }
            return Err(message);
        }
        Ok(())
    }
}

fn copy_prefix(source: &Path, len: u64) -> io::Result<PathBuf> {
    let input = fs::File::open(source)?;
    if input.metadata()?.len() < len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let target = source.with_file_name(format!("recovered-{}.mp4", now_millis()));
    // A multi-hour recording may already occupy the last free space on the drive.
    // On APFS clone the open file, then trim only the independent copy.
    #[cfg(target_os = "macos")]
    {
        use std::{
            ffi::CString,
            os::unix::{ffi::OsStrExt, io::AsRawFd},
        };
        let name = CString::new(target.as_os_str().as_bytes())?;
        // SAFETY: input and the NUL-terminated name live through the call.
        // fclonefileat fails if the destination exists or cloning is unsupported.
        if unsafe { libc::fclonefileat(input.as_raw_fd(), libc::AT_FDCWD, name.as_ptr(), 0) } == 0 {
            let result = fs::File::options()
                .write(true)
                .open(&target)
                .and_then(|file| {
                    file.set_len(len)?;
                    file.sync_all()
                });
            result.inspect_err(|_| {
                let _ = fs::remove_file(&target);
            })?;
            return Ok(target);
        }
    }
    let mut input = input.take(len);
    let mut file = fs::File::create_new(&target)?;
    let result = io::copy(&mut input, &mut file).and_then(|n| {
        if n != len {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        file.sync_all()
    });
    drop(file);
    result.inspect_err(|_| {
        let _ = fs::remove_file(&target);
    })?;
    Ok(target)
}

fn recover(index: &Path, receipt: &Path) -> Result<(), String> {
    let clip: Clip = serde_json::from_reader(fs::File::open(receipt).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let stage = clip.output.parent().ok_or("录像路径无效")?;
    if clip.receipt(index) != receipt
        || !clip.id().starts_with("snapshot-")
        || clip.output.file_name() != Some(OsStr::new("recording.mp4"))
        || !clip.output.is_absolute()
    {
        return Err(format!("录制目录不可用：{}", stage.display()));
    }
    if read_recording_meta(index).contains_key(&clip.id()) {
        let _ = fs::remove_file(receipt);
        return Ok(());
    }
    match fs::symlink_metadata(stage) {
        Ok(meta) if meta.is_dir() => {}
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                && stage.parent().is_some_and(Path::is_dir) =>
        {
            let _ = fs::remove_file(receipt);
            return Ok(());
        }
        _ => return Err(format!("录制目录不可用：{}", stage.display())),
    }
    #[cfg(unix)]
    if let Ok(dir) = fs::File::open(stage) {
        // The helper inherits a shared lock. Do not inspect or remove its
        // file until it has exited, even on a very fast restart.
        let deadline = std::time::Instant::now() + Duration::from_secs(90);
        while let Err(fs::TryLockError::WouldBlock) = dir.try_lock() {
            if std::time::Instant::now() >= deadline {
                return Err(format!(
                    "录像仍在写入，将在下次启动时重试\n{}",
                    clip.output.display()
                ));
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
    clip.finish(
        index,
        Some(ui_text("上次录制意外中断", "The previous recording was interrupted").into()),
    )
}

pub(crate) fn recover_interrupted(app: &AppHandle, index: &Path) {
    // Snapshot the list before accepting new sessions. Large file work stays
    // off the event loop and does not enumerate the user's recording directory.
    let pending: Vec<_> = match fs::read_dir(receipts(index)) {
        Ok(entries) => entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|kind| kind.is_file()))
            .map(|e| e.path())
            .filter(|p| p.extension() == Some(OsStr::new("json")))
            .collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(e) => {
            report_failure(app, e.to_string());
            return;
        }
    };
    if pending.is_empty() {
        return;
    }
    let app = app.clone();
    let index = index.to_owned();
    thread::spawn(move || {
        for path in pending {
            if let Err(error) = recover(&index, &path) {
                report_failure(&app, error);
            }
        }
        let _ = app.emit("recordings-changed", ());
    });
}

#[cfg(test)]
mod tests;
