//! Keep a receipt in the app profile before an encoder starts. Only these
//! sessions are candidates for recovery; never import arbitrary user videos.
use super::*;
use std::io::{self, Read};

#[derive(Clone, Serialize, Deserialize)]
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
    pub fn finish(&self, index: &Path, problem: Option<String>) -> Result<Option<String>, String> {
        self.finish_with_locale(index, problem, interface_is_english())
    }

    // The receipt predates both files. Resolve it only when *both* writers'
    // results have been handled, even across a crash between index updates.
    fn finish_with_locale(
        &self,
        index: &Path,
        problem: Option<String>,
        english: bool,
    ) -> Result<Option<String>, String> {
        let id = self.id();
        let next_id = format!("{id}-software");
        let next = software_output(&self.output);
        let saved = read_recording_meta(index);
        let continued = saved.contains_key(&next_id) || part_exists(&next);
        let split = continued && (saved.contains_key(&id) || part_exists(&self.output));
        let mut pending = false;
        let mut errors = Vec::new();
        let mut notices = Vec::new();
        let mut playable = None;
        let mut save = |part: &Self, key: String| {
            if saved.contains_key(&key) {
                return;
            }
            let mut resolved = false;
            match part.finish_part(index, key, problem.clone(), english, &mut resolved) {
                Ok(notice) => {
                    playable = Some(part.target.clone());
                    notices.extend(notice);
                }
                Err(error) => errors.push(error),
            }
            pending |= !resolved;
        };
        if !continued {
            remove_empty_part(&next);
            save(self, id);
        } else {
            let mut part = self.clone();
            if split {
                part.target = format!(
                    "{} · {}",
                    self.target,
                    if english { "Part 1" } else { "第 1 段" }
                );
                save(&part, id);
                part.target = format!(
                    "{} · {}",
                    self.target,
                    if english { "Part 2" } else { "第 2 段" }
                );
                part.started_at = fs::symlink_metadata(&next)
                    .ok()
                    .and_then(|m| m.created().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as u64)
                    .max(self.started_at.saturating_add(1));
            } else {
                // A rejected first frame may leave two empty files, including
                // the opening copy from the Linux dual-audio capture.
                remove_empty_part(&self.output);
            }
            part.output = next;
            save(&part, next_id);
        }
        if !pending {
            let _ = fs::remove_file(self.receipt(index));
            if let Some(stage) = self.output.parent() {
                let _ = fs::remove_dir(stage);
            }
        }
        if !errors.is_empty() {
            if let Some(name) = playable {
                errors.insert(
                    0,
                    if english {
                        format!("One part needs attention. Saved to History: {name}")
                    } else {
                        format!("部分片段需要检查。已保存到历史：{name}")
                    },
                );
            }
            errors.extend(notices);
            return Err(errors.join("\n"));
        }
        if split {
            let message = if english {
                "Recording resumed with software encoding. Both parts are in History. Check the transition for gaps."
            } else {
                "录制中断后已用软件编码续录。两段均已保存到历史，请检查衔接处。"
            };
            notices.insert(0, message.into());
        }
        Ok((!notices.is_empty()).then(|| notices.join("\n")))
    }

    fn finish_part(
        &self,
        index: &Path,
        id: String,
        problem: Option<String>,
        english: bool,
        resolved: &mut bool,
    ) -> Result<Option<String>, String> {
        let mut problem = problem.map(|p| translate_core_recording_error(&p, english));
        let pick = |zh: &'static str, en: &'static str| if english { en } else { zh };
        let stage = self
            .output
            .parent()
            .ok_or_else(|| invalid_recording_path_error(english))?;
        #[cfg(any(target_os = "linux", all(test, unix)))]
        let opening = Some(child::opening_path(&self.output));
        #[cfg(not(any(target_os = "linux", all(test, unix))))]
        let opening: Option<PathBuf> = None;
        let (output, selected) = select_video(&self.output, opening.as_deref());
        if output != self.output && selected.is_ok() {
            let note = pick(
                "仅恢复了开头的画面，没有声音",
                "Only the opening video was recovered, without audio.",
            );
            problem = Some(match problem {
                Some(reason) => format!("{reason}\n{note}"),
                None => note.into(),
            });
        }
        let raw = || retained_source_note(output, english);
        let Video { meta, prefix } = match selected {
            Ok(Some(video)) => video,
            Ok(None) => {
                *resolved = true;
                let _ = fs::remove_file(output);
                return Err(problem.unwrap_or_else(|| {
                    pick("没有收到可保存的视频帧", "No video frames were saved").into()
                }));
            }
            Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
                return Err(invalid_recording_path_error(english).into())
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if stage.is_dir() {
                    *resolved = true;
                }
                return Err(problem
                    .unwrap_or_else(|| unavailable_recording_file_error(output, &e, english)));
            }
            Err(e) => {
                if e.kind() == io::ErrorKind::InvalidData {
                    *resolved = true;
                }
                let reason = problem
                    .as_deref()
                    .unwrap_or(pick("录制文件不完整", "Incomplete recording"));
                return Err(format!(
                    "{}\n{}\n{reason} ({e})",
                    pick(
                        "原件已保留，暂未能恢复录像",
                        "The original was retained. Recovery is incomplete."
                    ),
                    raw()
                ));
            }
        };
        let current = fs::symlink_metadata(output)
            .map_err(|e| format_retention_io_error(&e, output, english))?;
        if current.len() != meta.len() || current.modified().ok() != meta.modified().ok() {
            return Err(still_writing_error(&raw(), english));
        }
        let trimmed = prefix.complete < meta.len();
        let main_samples = prefix.video_samples;
        let mut end = prefix.complete;
        let recovered;
        let source = if trimmed {
            // Never truncate in place. A damaged last fragment may contain more
            // data than we can currently recover, and copying can hit ENOSPC.
            (recovered, end) = copy_recording(output, prefix)
                .map_err(|e| format_retention_io_error(&e, output, english))?;
            problem
                .get_or_insert_with(|| pick("录像末尾不完整", "Incomplete final fragment").into());
            &recovered
        } else {
            output
        };
        let time = chrono::DateTime::from_timestamp_millis(self.started_at as i64)
            .ok_or_else(|| invalid_recording_path_error(english))?
            .with_timezone(&Local);
        let stem = format!(
            "{}-{}",
            pick("应用快照", "Snapshot"),
            time.format("%Y-%m-%d_%H-%M-%S")
        );
        let path = publish(source, &stem).map_err(|e| {
            if trimmed {
                let _ = fs::remove_file(source);
            }
            if is_no_space_message(&e) {
                format_no_space_error(&e, output, english)
            } else {
                format!("{}\n{}", translate_core_recording_error(&e, english), raw())
            }
        })?;
        let record = RecordingRecord {
            id,
            file_name: path.file_name().unwrap().to_string_lossy().into_owned(),
            app_name: if problem.is_some() {
                format!("{} · {}", self.target, pick("已恢复", "Recovered"))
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
        *resolved = true;
        indexed.map_err(|e| {
            format!(
                "{}\n{}\n{}",
                pick(
                    "录像已保存，未能加入历史",
                    "Recording saved but not added to History"
                ),
                path.display(),
                translate_core_recording_error(&e, english)
            )
        })?;
        let _ = fs::remove_file(source);
        let mut notice = None;
        if output != self.output {
            remove_empty_part(&self.output);
        } else if let Some(path) = &opening {
            // A GPU can stop between the two tee outputs. Even when the
            // audio muxer finalized cleanly, its file may end earlier.
            notice = match extra_opening(path, main_samples) {
                Ok(Some(extra)) => Some(format!(
                    "{}\n{}",
                    pick(
                        "另有无声开头片段保留在",
                        "Additional silent opening footage retained at"
                    ),
                    extra.display()
                )),
                Ok(None) => None,
                Err(err) => Some(format!(
                    "{} ({err})\n{}",
                    pick("开头片段未能修复", "Couldn’t repair the opening footage."),
                    retained_source_note(path, english)
                )),
            };
        }
        if let Some(reason) = problem {
            // Keep the recovery result ahead of potentially thousands of bytes of stderr.
            let result = if output != self.output {
                pick(
                    "仅将无声的开头片段恢复到历史，请检查录像",
                    "Only the silent opening was recovered to History. Check the recording.",
                )
            } else {
                pick(
                    "已将可恢复的录像加入历史，请检查完整性",
                    "Recovered to History. Check the recording for missing content.",
                )
            };
            let mut message = format!("{result}\n{}\n{reason}", path.display());
            if let Some(note) = notice {
                message.push('\n');
                message.push_str(&note);
            }
            if trimmed {
                message.push_str(&format!("\n{}", raw()));
            }
            return Err(message);
        }
        Ok(notice)
    }
}

fn remove_empty_part(output: &Path) {
    let empty = |path: &Path| {
        if fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() == 0) {
            let _ = fs::remove_file(path);
        }
    };
    empty(output);
    #[cfg(any(target_os = "linux", all(test, unix)))]
    empty(&child::opening_path(output));
}

// Treat an I/O error as pending work. Only a missing or empty regular file
// can be skipped. In particular a replaced symlink must reach inspect_video.
fn part_exists(output: &Path) -> bool {
    fn present(path: &Path) -> bool {
        match fs::symlink_metadata(path) {
            Ok(meta) => !meta.is_file() || meta.len() > 0,
            Err(e) => e.kind() != io::ErrorKind::NotFound,
        }
    }
    #[cfg(any(target_os = "linux", all(test, unix)))]
    if present(&child::opening_path(output)) {
        return true;
    }
    present(output)
}

struct Video {
    meta: fs::Metadata,
    prefix: mp4::Prefix,
}

// The writer may have saved only half a second with audio. Keep any
// additional frames in a playable file without a duplicate history entry.
fn extra_opening(path: &Path, main_samples: u32) -> io::Result<Option<PathBuf>> {
    match inspect_video(path) {
        Ok(Some(video)) if video.prefix.video_samples > main_samples => {
            if video.prefix.complete < video.meta.len() {
                return copy_recording(path, video.prefix).map(|(copy, _)| Some(copy));
            }
            Ok(Some(path.to_owned()))
        }
        Ok(_) => {
            fs::remove_file(path)?;
            Ok(None)
        }
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::InvalidInput
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

// While Pulse is starting the video encoder can commit fragments before
// the main writer opens its MP4. A complete main fragment always wins.
fn select_video<'a>(
    output: &'a Path,
    opening: Option<&'a Path>,
) -> (&'a Path, io::Result<Option<Video>>) {
    use io::ErrorKind::{InvalidData, InvalidInput, NotFound};
    let main = inspect_video(output);
    let primary_samples = match &main {
        Ok(Some(video)) if video.prefix.complete > 0 => return (output, main),
        Ok(Some(video)) => Some(video.prefix.video_samples),
        Ok(None) => None,
        Err(e) if matches!(e.kind(), NotFound | InvalidData) => None,
        Err(_) => return (output, main),
    };
    if let Some(path) = opening {
        match inspect_video(path) {
            // The main file may already contain more complete frames inside
            // its unfinished first fragment than the entire silent backup.
            Ok(Some(video))
                if primary_samples.is_none_or(|count| {
                    video.prefix.complete > 0 && video.prefix.video_samples >= count
                }) =>
            {
                return (path, Ok(Some(video)));
            }
            Ok(None) => {
                let _ = fs::remove_file(path);
            }
            // A transient error must keep the receipt for a future retry.
            Err(e) if !matches!(e.kind(), NotFound | InvalidData | InvalidInput) => {
                return (path, Err(e));
            }
            _ => {}
        }
    }
    (output, main)
}

fn inspect_video(path: &Path) -> io::Result<Option<Video>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if meta.len() == 0 {
        return Ok(None);
    }
    Ok(Some(Video {
        meta,
        prefix: mp4::valid_prefix(path)?,
    }))
}

fn invalid_recording_path_error(english: bool) -> &'static str {
    if english {
        "That recording path is invalid."
    } else {
        "录像路径无效"
    }
}

fn unavailable_recording_file_error(
    output: &Path,
    err: &dyn std::fmt::Display,
    english: bool,
) -> String {
    if english {
        format!(
            "The recording file can’t be opened. {} ({err})",
            output.display()
        )
    } else {
        format!("录制文件不可用：{} ({err})", output.display())
    }
}

fn unavailable_recording_dir_error(stage: &Path, english: bool) -> String {
    if english {
        format!("The recording folder is unavailable. {}", stage.display())
    } else {
        format!("录制目录不可用：{}", stage.display())
    }
}

fn still_writing_error(target: &dyn std::fmt::Display, english: bool) -> String {
    let prefix = if english {
        "The recording is still being written. Snapshot will retry on the next launch."
    } else {
        "录像仍在写入，将在下次启动时重试"
    };
    format!("{prefix}\n{target}")
}

fn translate_core_recording_error(message: &str, english: bool) -> String {
    if !english {
        return message.to_owned();
    }
    match message {
        "录像路径无效" => "That recording path is invalid.".into(),
        "无法读取录像历史" => "Cannot read recording history".into(),
        "目标窗口已关闭" | "目标窗口已经关闭" => {
            "That window is closed. Choose another one.".into()
        }
        "目标文件已存在，无法恢复" => {
            "A file with this name already exists. Move or rename it before restoring.".into()
        }
        "数据文件路径缺少文件名" => {
            "Couldn’t save Snapshot’s data. The file path is incomplete.".into()
        }
        _ => message.to_owned(),
    }
}

fn retained_source_note(output: &Path, english: bool) -> String {
    let label = if english {
        "Recording source retained at"
    } else {
        "保留的录制原件"
    };
    format!("{label}\n{}", output.display())
}

fn is_no_space(err: &io::Error) -> bool {
    #[cfg(unix)]
    if err.raw_os_error() == Some(libc::ENOSPC) {
        return true;
    }
    err.kind() == io::ErrorKind::StorageFull
}

fn is_no_space_message(err: &str) -> bool {
    #[cfg(unix)]
    if err == io::Error::from_raw_os_error(libc::ENOSPC).to_string() {
        return true;
    }
    err == io::Error::from(io::ErrorKind::StorageFull).to_string()
}

fn format_no_space_error(detail: &dyn std::fmt::Display, output: &Path, english: bool) -> String {
    let guidance = if english {
        "Disk is full. The original recording is preserved intact — free up disk space and reopen Snapshot to recover it automatically."
    } else {
        "磁盘空间不足，录制原件已完整保留，释放磁盘空间后重新打开应用即可自动恢复"
    };
    format!(
        "{guidance} ({detail})\n{}",
        retained_source_note(output, english)
    )
}

fn format_retention_io_error(err: &io::Error, output: &Path, english: bool) -> String {
    if is_no_space(err) {
        format_no_space_error(err, output, english)
    } else {
        format!("{err}\n{}", retained_source_note(output, english))
    }
}

#[cfg(any(target_os = "linux", test))]
fn should_fallback_to_stream_copy(err: &io::Error) -> bool {
    if is_no_space(err) {
        return false;
    }
    #[cfg(unix)]
    if let Some(code) = err.raw_os_error() {
        return matches!(
            code,
            libc::EOPNOTSUPP
                | libc::ENOTTY
                | libc::EINVAL
                | libc::EXDEV
                | libc::ENOSYS
                | libc::EPERM
                | libc::EACCES
        );
    }
    matches!(
        err.kind(),
        io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput | io::ErrorKind::PermissionDenied
    )
}

#[cfg(any(target_os = "linux", test))]
fn clone_prefix_with(
    target: &Path,
    len: u64,
    clone: impl FnOnce(&fs::File) -> io::Result<()>,
) -> Option<io::Result<PathBuf>> {
    clone_and_trim_prefix_with(target, len, clone, |file, len| {
        file.set_len(len)?;
        file.sync_all()
    })
}

#[cfg(any(target_os = "linux", test))]
fn clone_and_trim_prefix_with(
    target: &Path,
    len: u64,
    clone: impl FnOnce(&fs::File) -> io::Result<()>,
    trim: impl FnOnce(&fs::File, u64) -> io::Result<()>,
) -> Option<io::Result<PathBuf>> {
    let file = match fs::File::create_new(target) {
        Ok(file) => file,
        Err(err) => return Some(Err(err)),
    };
    match clone(&file) {
        Ok(()) => {
            let result = trim(&file, len);
            drop(file);
            if let Err(err) = result {
                let _ = fs::remove_file(target);
                return Some(Err(err));
            }
            Some(Ok(target.to_path_buf()))
        }
        Err(err) => {
            drop(file);
            let _ = fs::remove_file(target);
            (!should_fallback_to_stream_copy(&err)).then_some(Err(err))
        }
    }
}

fn copy_recording(source: &Path, prefix: mp4::Prefix) -> io::Result<(PathBuf, u64)> {
    if let Some(tail) = prefix.tail {
        let repaired = copy_prefix(source, tail.end).and_then(|copy| {
            tail.repair_copy(&copy).inspect_err(|_| {
                let _ = fs::remove_file(&copy);
            })?;
            Ok(copy)
        });
        // Even a successful reflink may fail to allocate a block on patch.
        // Fall back to whole fragments, or retain the receipt for a retry.
        if repaired.is_ok() || prefix.complete == 0 {
            return repaired.map(|path| (path, tail.end));
        }
    }
    copy_prefix(source, prefix.complete).map(|path| (path, prefix.complete))
}

fn copy_prefix(source: &Path, len: u64) -> io::Result<PathBuf> {
    let input = fs::File::open(source)?;
    if input.metadata()?.len() < len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let target = source.with_file_name(format!("recovered-{}.mp4", now_millis()));
    // A multi-hour recording may already occupy the last free space on the drive.
    // On APFS / Linux CoW filesystems, clone the open file and trim only the independent copy.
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
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        if let Some(outcome) = clone_prefix_with(&target, len, |file| {
            // SAFETY: `file` and `input` are valid open regular-file descriptors;
            // FICLONE reflinks extents into `file` without modifying `input`.
            if unsafe {
                libc::ioctl(
                    file.as_raw_fd(),
                    libc::FICLONE,
                    input.as_raw_fd() as libc::c_ulong,
                )
            } == 0
            {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        }) {
            return outcome;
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
    recover_with_locale(index, receipt, interface_is_english())
}

fn recover_with_locale(index: &Path, receipt: &Path, english: bool) -> Result<(), String> {
    let clip: Clip = serde_json::from_reader(fs::File::open(receipt).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let stage = clip
        .output
        .parent()
        .ok_or_else(|| invalid_recording_path_error(english))?;
    if clip.receipt(index) != receipt
        || !clip.id().starts_with("snapshot-")
        || clip.output.file_name() != Some(OsStr::new("recording.mp4"))
        || !clip.output.is_absolute()
    {
        return Err(unavailable_recording_dir_error(stage, english));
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
        _ => return Err(unavailable_recording_dir_error(stage, english)),
    }
    #[cfg(unix)]
    if let Ok(dir) = fs::File::open(stage) {
        // The helper inherits a shared lock. Do not inspect or remove its
        // file until it has exited, even on a very fast restart.
        let deadline = std::time::Instant::now() + Duration::from_secs(90);
        while let Err(fs::TryLockError::WouldBlock) = dir.try_lock() {
            if std::time::Instant::now() >= deadline {
                return Err(still_writing_error(&clip.output.display(), english));
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
    let reason = if english {
        "The previous recording was interrupted"
    } else {
        "上次录制意外中断"
    };
    clip.finish_with_locale(index, Some(reason.into()), english)
        .map(|_| ())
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
