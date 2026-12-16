//! 窗口录制的共享部分：选目标、定落盘位置、记录状态。
//! 怎么录由各平台自己决定（WGC / ScreenCaptureKit / ffmpeg+portal），见 `os::start_recording`。

use super::*;
use chrono::Local;
use serde::Deserialize;
use std::collections::HashSet;

/// 录制选项，来自设置里的偏好
pub(crate) struct RecordOptions {
    pub(crate) include_cursor: bool,
    pub(crate) system_audio: bool,
    pub(crate) microphone: bool,
}

impl RecordOptions {
    /// A preference from another OS stays saved, but hidden, unsupported inputs
    /// must not be sent to this recorder (for example a macOS 15 microphone
    /// preference opened on macOS 14).
    fn supported(settings: &settings::Settings, caps: &capabilities::PlatformCapabilities) -> Self {
        Self {
            include_cursor: settings.include_cursor && caps.include_cursor.available,
            system_audio: settings.record_system_audio && caps.recording_system_audio.available,
            microphone: settings.record_microphone && caps.recording_microphone.available,
        }
    }
}

struct Active {
    session: os::Recording,
    target: String,
    /// 来源应用稳定标识，开录时取一次，停止时写进 recording-meta.json
    app_id: Option<String>,
    started_at: u64,
    output: PathBuf,
}

#[derive(Default)]
enum Session {
    #[default]
    Idle,
    Starting,
    Recording(Box<Active>),
    Saving,
}

#[derive(Default)]
pub(crate) struct Recorder {
    session: Session,
    /// 上一次录制异常结束的原因，在下一次状态查询里带给界面
    last_message: Option<String>,
    /// 应用已进入退出流程：拒绝在退出后登记新启动的录制会话
    quitting: bool,
}

static RECORDING_OP_LOCK: Mutex<()> = Mutex::new(());
static RECORDING_FINALIZE_LOCK: Mutex<()> = Mutex::new(());
static RECORDING_META_LOCK: Mutex<()> = Mutex::new(());

impl Recorder {
    fn is_busy(&self) -> bool {
        !matches!(self.session, Session::Idle)
    }

    pub(crate) fn can_pick_window(&self) -> bool {
        self.shortcut_intent() == Some(None)
    }

    /// 选窗、启动和落盘期间不接收反向操作。
    fn shortcut_intent(&self) -> Option<Option<u64>> {
        if self.quitting {
            return None;
        }
        match &self.session {
            Session::Idle => Some(None),
            Session::Recording(active) => Some(Some(active.started_at)),
            Session::Starting | Session::Saving => None,
        }
    }

    pub(crate) fn validate_directory_change(
        &self,
        current: &settings::Settings,
        next: &settings::Settings,
        defaults: Option<&ActiveRecordingDirs>,
    ) -> Result<(), String> {
        if (self.is_busy() || self.quitting)
            && ActiveRecordingDirs::for_settings(current, defaults).map(|dirs| dirs.dir)
                != ActiveRecordingDirs::for_settings(next, defaults).map(|dirs| dirs.dir)
        {
            return Err("请等本次录像保存完毕后再更改保存位置".into());
        }
        Ok(())
    }

    fn status(&self, message: Option<String>) -> RecordingStatus {
        let (phase, target, started_at) = match &self.session {
            Session::Idle => (RecordingPhase::Idle, None, None),
            Session::Starting => (RecordingPhase::Starting, None, None),
            Session::Recording(active) => (
                RecordingPhase::Recording,
                Some(active.target.clone()),
                Some(active.started_at),
            ),
            Session::Saving => (RecordingPhase::Saving, None, None),
        };
        RecordingStatus {
            phase,
            target,
            started_at,
            message: message.or_else(|| self.last_message.clone()),
        }
    }

    /// 录制可能自己结束了（macOS 的录制组件崩溃等）：发现了就收尾并记下原因。
    fn refresh(&mut self) -> Option<String> {
        let Session::Recording(active) = &mut self.session else {
            return None;
        };
        if let Some(reason) = active.session.exit_reason() {
            self.session = Session::Idle;
            self.last_message = Some(reason.clone());
            return Some(reason);
        }
        None
    }
}

/// 退出应用前同步收尾录制：仅拿 `RECORDING_FINALIZE_LOCK` 等待正在收尾落盘的录制完成
/// （不与可能阻塞在 Linux portal 选窗对话框的 `start_recording` 互斥），避免写到一半的 MP4 在 `app.exit(0)` 时被截断。
pub(crate) fn stop_for_quit(state: &AppState) {
    let _finalize_guard = RECORDING_FINALIZE_LOCK.lock();
    let active = {
        let mut recorder = state.recorder.lock();
        recorder.quitting = true;
        std::mem::take(&mut recorder.session)
    };
    if let Session::Recording(active) = active {
        if let Err(error) = finish_recording(state, *active) {
            eprintln!("snapshot: {error}");
        }
    }
}

// A session gets its own directory, so even recorders that truncate their output
// can never touch an existing clip. Failed recordings remain available for recovery.
fn staging_output(dir: &Path) -> Result<PathBuf, String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let name = format!(
            ".snapshot-{}-{}-{}",
            now_millis(),
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let folder = dir.join(name);
        match fs::create_dir(&folder) {
            Ok(()) => return Ok(folder.join("recording.mp4")),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err.to_string()),
        }
    }
}

fn publish(output: &Path, stem: &str) -> Result<PathBuf, String> {
    let stage = output.parent().ok_or("录像路径无效")?;
    let directory = stage.parent().ok_or("录像路径无效")?;
    for n in 0..10000 {
        let name = if n == 0 {
            format!("{stem}.mp4")
        } else {
            format!("{stem} ({n}).mp4")
        };
        let target = directory.join(name);
        // Creating a link is atomic and never replaces a file. Some external
        // drives cannot link, so use an exclusive copy on those volumes.
        let result = match fs::hard_link(output, &target) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => trash::copy_new(output, &target),
        };
        match result {
            Ok(()) => return Ok(target),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err.to_string()),
        }
    }
    Err("录像路径无效".into())
}

fn finish_recording(state: &AppState, active: Active) -> Result<(), String> {
    active.session.stop()?;
    validate_recording_output(&active.output)?;
    let time = chrono::DateTime::from_timestamp_millis(active.started_at as i64)
        .ok_or("录像路径无效")?
        .with_timezone(&Local);
    let stem = format!(
        "{}-{}",
        ui_text("应用快照", "Snapshot"),
        time.format("%Y-%m-%d_%H-%M-%S")
    );
    let path = publish(&active.output, &stem)?;
    let record = RecordingRecord {
        id: active
            .output
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .trim_start_matches('.')
            .to_owned(),
        file_name: path.file_name().unwrap().to_string_lossy().into_owned(),
        app_name: active.target,
        app_id: active.app_id,
        created_at: active.started_at,
        size_bytes: fs::metadata(&path).map_err(|e| e.to_string())?.len(),
        favorite: false,
        pinned: false,
        managed: true,
    };
    register(&state.recording_meta_path, &path, record)?;
    let _ = fs::remove_file(&active.output);
    let _ = fs::remove_dir(active.output.parent().unwrap());
    Ok(())
}

fn validate_recording_output(path: &Path) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|error| format!("录制文件不可用：{error}"))?;
    if !metadata.is_file() || metadata.len() == 0 {
        let _ = fs::remove_file(path);
        return Err("录制没有生成有效文件".into());
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum RecordingPhase {
    Idle,
    Starting,
    Recording,
    Saving,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecordingStatus {
    pub(crate) phase: RecordingPhase,
    pub(crate) target: Option<String>,
    pub(crate) started_at: Option<u64>,
    /// 启动时的 UI 提示（如 Linux portal 需重新选窗）；停止时为 None。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) message: Option<String>,
}

#[tauri::command]
pub(crate) fn get_recording_status(app: AppHandle, state: State<'_, AppState>) -> RecordingStatus {
    refresh_unexpected_exit(&app, &state)
}

pub(crate) fn refresh_unexpected_exit(app: &AppHandle, state: &AppState) -> RecordingStatus {
    let mut recorder = state.recorder.lock();
    let failure = recorder.refresh();
    let status = recorder.status(None);
    drop(recorder);
    if let Some(reason) = failure {
        eprintln!("snapshot: recording stopped unexpectedly: {reason}");
        use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
        app.dialog()
            .message(reason)
            .title(ui_text("录制意外结束", "Recording stopped unexpectedly"))
            .kind(MessageDialogKind::Error)
            .show(|_| {});
        let _ = app.emit("recording-changed", &status);
        let _ = app.emit("pet-event", "recording.failure");
    }
    status
}

/// 按窗口 id 取一份录制目标。窗口在点选之后、开录之前被关掉是常事，
/// 所以这里要报「已关闭」而不是沉默地退回「上一个应用」。
fn list_tracked_window(app: &AppHandle, id: u32) -> Result<tracker::TrackedWindow, String> {
    #[cfg(target_os = "windows")]
    if let Some(main) = tracker::own_main_window(app, id) {
        return Ok(tracker::TrackedWindow {
            id,
            pid: std::process::id(),
            app_name: "snapshot".into(),
            title: main.title().map_err(|error| error.to_string())?,
        });
    }
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        let window = os::list_windows()?
            .into_iter()
            .find(|window| window.id == id)
            .ok_or_else(|| "目标窗口已关闭".to_string())?;
        Ok(tracker::TrackedWindow {
            id: window.id,
            pid: window.pid,
            app_name: window.app_name,
            title: window.title,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        #[cfg(not(target_os = "windows"))]
        let _ = app;
        let window = Window::all()
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|window| window.id().ok() == Some(id))
            .ok_or_else(|| "目标窗口已关闭".to_string())?;
        Ok(tracker::TrackedWindow {
            id,
            pid: window.pid().unwrap_or_default(),
            app_name: window
                .app_name()
                .unwrap_or_else(|_| crate::ui_text("应用", "App").into()),
            title: window.title().unwrap_or_default(),
        })
    }
}

/// 当前目录与可读取旧录像的目录来自同一份设置。默认目录只在启动时查询系统。
#[derive(Clone)]
pub(crate) struct ActiveRecordingDirs {
    dir: PathBuf,
    legacy: PathBuf,
}

impl ActiveRecordingDirs {
    fn new(dir: PathBuf, legacy: PathBuf) -> Self {
        Self { dir, legacy }
    }

    fn single(dir: PathBuf) -> Self {
        Self::new(dir.clone(), dir)
    }

    fn for_settings(
        settings: &settings::Settings,
        defaults: Option<&Self>,
    ) -> Result<Self, String> {
        if !settings.recording_dir.trim().is_empty() {
            return Ok(Self::single(
                snapshots::expand_user_path(&settings.recording_dir).into(),
            ));
        }
        if !settings.save_dir.trim().is_empty() {
            let legacy = PathBuf::from(snapshots::expand_user_path(&settings.save_dir));
            return Ok(Self::new(legacy.join("Recordings"), legacy));
        }
        defaults
            .cloned()
            .ok_or_else(|| "无法确定录制保存目录".to_string())
    }

    fn resolve(state: &AppState) -> Result<Self, String> {
        Self::for_settings(
            &state.settings.lock(),
            state.default_recording_dirs.as_ref(),
        )
    }

    fn contains(&self, file: &Path, cache: &mut DirectoryCache) -> bool {
        let Some(parent) = file.parent() else {
            return false;
        };
        // 常规播放的每个 Range 请求都走这里。先比较原路径，避免每次都访问文件系统。
        parent == self.dir
            || parent == self.legacy
            || cache.same(parent, &self.dir)
            || (self.legacy != self.dir && cache.same(parent, &self.legacy))
    }
}

/// 只在本次列表读取或批量操作内复用结果，包括不存在的目录。下次重新检查软链接。
#[derive(Default)]
struct DirectoryCache {
    resolved: HashMap<PathBuf, Option<PathBuf>>,
}

impl DirectoryCache {
    fn same(&mut self, left: &Path, right: &Path) -> bool {
        if left == right {
            return true;
        }
        for dir in [left, right] {
            if !self.resolved.contains_key(dir) {
                self.resolved
                    .insert(dir.to_owned(), fs::canonicalize(dir).ok());
            }
        }
        matches!((&self.resolved[left], &self.resolved[right]), (Some(a), Some(b)) if a == b)
    }
}

pub(crate) fn default_recording_dirs_for_mode(
    app_data_recordings: &Path,
    dev_isolated: bool,
) -> Option<ActiveRecordingDirs> {
    if dev_isolated {
        return Some(ActiveRecordingDirs::single(app_data_recordings.to_owned()));
    }
    default_recording_dir().map(|dir| {
        let recordings = dir.join(crate::MEDIA_FOLDER).join("Recordings");
        if cfg!(feature = "lite") {
            ActiveRecordingDirs::single(recordings)
        } else {
            ActiveRecordingDirs::new(recordings, dir)
        }
    })
}

pub(crate) fn default_recording_dir() -> Option<PathBuf> {
    dirs::download_dir().or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
}

/// 在系统文件管理器里打开录制目录。目录可能还没建过，先建出来再打开。
#[tauri::command]
pub(crate) fn open_recordings_dir(state: State<'_, AppState>) -> Result<String, String> {
    let path = ActiveRecordingDirs::resolve(&state)?.dir;
    fs::create_dir_all(&path).map_err(|error| format!("无法创建录制目录：{error}"))?;
    os::open_folder(&path)?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
pub(crate) fn get_recording_dir(state: State<'_, AppState>) -> Result<String, String> {
    Ok(ActiveRecordingDirs::resolve(&state)?
        .dir
        .to_string_lossy()
        .to_string())
}

#[tauri::command]
pub(crate) async fn start_recording(
    app: AppHandle,
    target_id: Option<u32>,
) -> Result<RecordingStatus, String> {
    on_worker(app, move |app, state| {
        change_recording(app, state, target_id, None)
    })
    .await
}

#[tauri::command]
pub(crate) async fn stop_recording(
    app: AppHandle,
    started_at: u64,
) -> Result<RecordingStatus, String> {
    on_worker(app, move |app, state| {
        change_recording(app, state, None, Some(started_at))
    })
    .await
}

pub(crate) async fn recording_shortcut(app: AppHandle) -> Result<RecordingStatus, String> {
    let (intent, status) = {
        let state = app.state::<AppState>();
        let recorder = state.recorder.lock();
        (recorder.shortcut_intent(), recorder.status(None))
    };
    match intent {
        Some(Some(id)) => stop_recording(app, id).await,
        Some(None) => start_recording(app, None).await,
        None => Ok(status),
    }
}

fn change_recording(
    app: &AppHandle,
    state: &AppState,
    target_id: Option<u32>,
    expected: Option<u64>,
) -> Result<RecordingStatus, String> {
    let _op_guard = match expected {
        Some(_) => RECORDING_OP_LOCK.lock(),
        None => match RECORDING_OP_LOCK.try_lock() {
            Some(guard) => guard,
            None => return Ok(state.recorder.lock().status(None)),
        },
    };
    let finalize_guard = RECORDING_FINALIZE_LOCK.lock();
    let (previous, transition) = {
        let mut recorder = state.recorder.lock();
        if let Some(reason) = recorder.refresh() {
            let status = recorder.status(None);
            drop(recorder);
            drop(finalize_guard);
            let _ = app.emit("recording-changed", &status);
            let _ = app.emit("pet-event", "recording.failure");
            return Err(format!(
                "{}：{reason}",
                ui_text("录制意外结束", "Recording stopped unexpectedly")
            ));
        }
        if recorder.shortcut_intent() != Some(expected) {
            return Ok(recorder.status(None));
        }
        let transition = if expected.is_some() {
            Session::Saving
        } else {
            Session::Starting
        };
        let previous = std::mem::replace(&mut recorder.session, transition);
        (previous, recorder.status(None))
    };
    let _ = app.emit("recording-changed", &transition);

    if let Session::Recording(active) = previous {
        let stop_result = finish_recording(state, *active);
        let (finished, status) = {
            let mut recorder = state.recorder.lock();

            recorder.session = Session::Idle;
            let finished = match stop_result {
                Ok(()) => Some(()),
                Err(error) => {
                    recorder.last_message = Some(error);
                    None
                }
            };
            (finished, recorder.status(None))
        };
        return match finished {
            Some(()) => {
                drop(finalize_guard);
                let _ = app.emit("recording-changed", &status);
                // 录像在历史页有了固定的家：列表据此刷新，不再靠完成提示指路
                let _ = app.emit("recordings-changed", ());
                let _ = app.emit("pet-event", "recording.stopped");
                Ok(status)
            }
            None => {
                drop(finalize_guard);
                let reason = status
                    .message
                    .as_deref()
                    .unwrap_or("录制组件没有正常结束")
                    .to_string();
                let _ = app.emit("recording-changed", &status);
                let _ = app.emit("pet-event", "recording.failure");
                Err(format!(
                    "{}：{reason}",
                    ui_text("录制没能保存", "The recording wasn’t saved")
                ))
            }
        };
    }
    drop(finalize_guard);

    let (active, message) = match prepare_recording(app, state, target_id) {
        Ok(prepared) => prepared,
        Err(error) => {
            let status = {
                let mut recorder = state.recorder.lock();
                recorder.session = Session::Idle;
                recorder.status(None)
            };
            let _ = app.emit("recording-changed", &status);
            return Err(error);
        }
    };
    let _finalize_guard = RECORDING_FINALIZE_LOCK.lock();
    let mut recorder = state.recorder.lock();
    if recorder.quitting {
        recorder.session = Session::Idle;
        let status = recorder.status(None);
        drop(recorder);
        let _ = active.session.stop();
        let _ = fs::remove_file(&active.output);
        let _ = fs::remove_dir(active.output.parent().unwrap());
        return Ok(status);
    }
    recorder.last_message = None;
    let started_at = active.started_at;
    recorder.session = Session::Recording(Box::new(active));
    let status = recorder.status(message);
    drop(recorder);
    let _ = app.emit("recording-changed", &status);
    let _ = app.emit("pet-event", "recording.started");
    // Check only active sessions. WebKit throttles hidden windows, and Lite has no pet.
    let handle = app.clone();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(1));
        let Some(state) = handle.try_state::<AppState>() else {
            break;
        };
        if refresh_unexpected_exit(&handle, &state).started_at != Some(started_at) {
            break;
        }
    });
    Ok(status)
}

fn prepare_recording(
    app: &AppHandle,
    state: &AppState,
    target_id: Option<u32>,
) -> Result<(Active, Option<String>), String> {
    // Wayland 门户录制由系统弹窗挑选窗口或屏幕，不强依赖 X11 的窗口列表或「上一个应用」；
    // 其余后端指定了窗口就录它，没指定回到「上一个应用」。
    let target = if os::recording_uses_system_picker() {
        target_id
            .filter(|_| os::can_enumerate_windows())
            .and_then(|id| list_tracked_window(app, id).ok())
            .or_else(|| state.tracker.lock().previous.clone())
            .unwrap_or_else(|| tracker::TrackedWindow {
                id: 0,
                pid: 0,
                app_name: ui_text("屏幕录制", "Screen Recording").into(),
                title: String::new(),
            })
    } else {
        match target_id {
            Some(id) => list_tracked_window(app, id)?,
            None => state
                .tracker
                .lock()
                .previous
                .clone()
                .ok_or_else(|| "还没有上一个应用可录制".to_string())?,
        }
    };
    let settings = state.settings.lock().clone();
    let output_dir =
        ActiveRecordingDirs::for_settings(&settings, state.default_recording_dirs.as_ref())?.dir;
    fs::create_dir_all(&output_dir).map_err(|error| error.to_string())?;
    let output = staging_output(&output_dir)?;

    let used_previous = target_id.is_none() && !os::recording_uses_system_picker();
    let options = RecordOptions::supported(&settings, &os::capabilities());
    let (session, message) =
        os::start_recording(target.id, &options, &output).inspect_err(|error| {
            let _ = fs::remove_dir(output.parent().unwrap());
            if used_previous
                && (error.contains("目标窗口已关闭") || error.contains("目标窗口已经关闭"))
            {
                tracker::evict_closed_window(app, &state.tracker, target.id);
            }
        })?;
    // 录的是哪个窗口就记哪个应用的稳定标识（开录时取一次）；门户选源无特定 pid 时不显示角标
    let app_id = (target.pid != 0)
        .then(|| os::app_stable_id(target.pid))
        .flatten();
    Ok((
        Active {
            session,
            target: target.app_name,
            app_id,
            started_at: now_millis(),
            output,
        },
        message,
    ))
}

/// Managed recordings have a stable ID. Unregistered old timestamp files are read-only.
/// 时长和画面尺寸由前端用 video 元素量（preload=metadata），后端不引入解码依赖。
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecordingRecord {
    #[serde(default)]
    pub(crate) managed: bool,
    pub(crate) id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) favorite: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) pinned: bool,
    pub(crate) file_name: String,
    pub(crate) app_name: String,
    pub(crate) size_bytes: u64,
    pub(crate) created_at: u64,
    /// 来源应用稳定标识，来自 recording-meta.json。旧录像没有条目就是 None，不显示角标。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) app_id: Option<String>,
}

/// 只认本应用写出的录像：保存目录可能就是「下载」，不能把别人的视频列进来，更不能删。
const RECORDING_PREFIXES: [&str; 2] = ["应用快照-", "Snapshot-"];

fn recording_stem(file_name: &str) -> Option<&str> {
    let stem = file_name.strip_suffix(".mp4")?;
    let base = stem.split_once(" (").map_or(stem, |(name, suffix)| {
        if suffix
            .strip_suffix(')')
            .is_some_and(|n| n.parse::<u32>().is_ok())
        {
            name
        } else {
            stem
        }
    });
    parse_recording_time(base).map(|_| stem)
}

/// 文件名里的本地时间（应用快照-2026-11-12_10-30-00.mp4）；解析不了就用文件修改时间
fn parse_recording_time(stem: &str) -> Option<u64> {
    use chrono::TimeZone;
    let stamp = RECORDING_PREFIXES
        .iter()
        .find_map(|prefix| stem.strip_prefix(prefix))?;
    let naive = chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d_%H-%M-%S").ok()?;
    let local = chrono::Local.from_local_datetime(&naive).earliest()?;
    Some(local.timestamp_millis().max(0) as u64)
}

fn mtime_millis(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|since| since.as_millis() as u64)
        .unwrap_or(0)
}

/// 已登记的文件由登记表校验、排序，扫描旧录像时跳过它们。
/// 先按文件名（前缀 + `.mp4`）过滤再查 metadata，避免在文件众多的「下载」目录中对无关文件逐一 stat。
fn scan_recordings(dir: &Path, exclude: &HashSet<&OsStr>) -> Vec<RecordingRecord> {
    let mut records = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return records;
    };
    for entry in entries.flatten() {
        let raw_name = entry.file_name();
        let Some(file_name) = raw_name.to_str() else {
            continue;
        };
        if exclude.contains(raw_name.as_os_str()) {
            continue;
        }
        let Some(stem) = recording_stem(file_name) else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        records.push(RecordingRecord {
            favorite: false,
            pinned: false,
            managed: false,
            id: stem.to_string(),
            file_name: file_name.to_string(),
            app_name: String::new(),
            size_bytes: meta.len(),
            created_at: parse_recording_time(stem).unwrap_or_else(|| mtime_millis(&meta)),
            app_id: None,
        });
    }
    records.sort_by_key(|record| std::cmp::Reverse(record.created_at));
    records
}

/// 目录解析不了（极端环境没有下载目录）时给空列表，与 list_snapshots 的口径一致
pub(crate) fn list_recordings_now(state: &AppState) -> Vec<RecordingRecord> {
    let Ok(dirs) = ActiveRecordingDirs::resolve(state) else {
        return Vec::new();
    };
    let meta = read_recording_meta(&state.recording_meta_path);
    collect_recordings_in(&meta, &dirs)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum StoredRecordingMeta {
    Managed {
        path: PathBuf,
        record: RecordingRecord,
        modified: u64,
    },
    Detailed {
        #[serde(rename = "appName", default, skip_serializing_if = "String::is_empty")]
        app_name: String,
        #[serde(rename = "appId", default, skip_serializing_if = "Option::is_none")]
        app_id: Option<String>,
    },
    AppIdOnly(String),
}

impl StoredRecordingMeta {
    fn app_name(&self) -> Option<&str> {
        match self {
            Self::Detailed { app_name, .. } if !app_name.trim().is_empty() => {
                Some(app_name.as_str())
            }
            _ => None,
        }
    }

    fn app_id(&self) -> Option<&str> {
        match self {
            Self::Detailed { app_id, .. } => app_id.as_deref(),
            Self::AppIdOnly(app_id) => Some(app_id.as_str()),
            Self::Managed { record, .. } => record.app_id.as_deref(),
        }
    }
}

fn matches_file(path: &Path, record: &RecordingRecord, modified: u64) -> bool {
    path.file_name() == Some(OsStr::new(&record.file_name))
        && fs::symlink_metadata(path).is_ok_and(|m| {
            m.is_file() && m.len() == record.size_bytes && mtime_millis(&m) == modified
        })
}

fn collect_recordings_in(
    meta: &HashMap<String, StoredRecordingMeta>,
    dirs: &ActiveRecordingDirs,
) -> Vec<RecordingRecord> {
    let mut records = Vec::new();
    let mut registered = HashSet::new();
    let mut cache = DirectoryCache::default();
    for entry in meta.values() {
        if let StoredRecordingMeta::Managed {
            path,
            record,
            modified,
        } = entry
        {
            if !dirs.contains(path, &mut cache) {
                continue;
            }
            // 只排除旧目录内已登记的文件。目录别名不应产生只读副本，异目录同名文件仍保留。
            if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
                if cache.same(parent, &dirs.legacy) {
                    registered.insert(name);
                }
            }
            if matches_file(path, record, *modified) {
                records.push(record.clone());
            }
        }
    }
    for mut record in scan_recordings(&dirs.legacy, &registered) {
        if matches!(
            meta.get(&record.id),
            Some(StoredRecordingMeta::Managed { path, .. }) if dirs.contains(path, &mut cache)
        ) {
            continue;
        }
        let entry = meta.get(&record.id);
        record.app_name = entry
            .and_then(StoredRecordingMeta::app_name)
            .map(str::to_string)
            .unwrap_or_else(|| ui_text("窗口录屏", "Window Recording").into());
        record.app_id = os::reconcile_app_id(
            &record.app_name,
            entry.and_then(StoredRecordingMeta::app_id),
        );
        records.push(record);
    }
    records.sort_by_key(|r| std::cmp::Reverse(r.created_at));
    records
}

#[tauri::command]
pub(crate) async fn list_recordings(app: AppHandle) -> Result<Vec<RecordingRecord>, String> {
    on_worker(app, |_app, state| Ok(list_recordings_now(state))).await
}

// A media element can request many byte ranges. Parse the registry once per
// file revision, then revalidate the requested clip before every read.
struct MetaCache {
    path: PathBuf,
    stamp: (SystemTime, u64),
    entries: Arc<HashMap<String, StoredRecordingMeta>>,
}
static META_CACHE: Mutex<Option<MetaCache>> = Mutex::new(None);

fn read_recording_meta(path: &Path) -> Arc<HashMap<String, StoredRecordingMeta>> {
    let _guard = RECORDING_META_LOCK.lock();
    let stamp = fs::metadata(path)
        .ok()
        .and_then(|m| Some((m.modified().ok()?, m.len())));
    let mut cache = META_CACHE.lock();
    if let Some(item) = cache
        .as_ref()
        .filter(|item| item.path == path && Some(item.stamp) == stamp)
    {
        return item.entries.clone();
    }
    let entries: Arc<HashMap<String, StoredRecordingMeta>> =
        Arc::new(read_json_with_backup(path).unwrap_or_default());
    *cache = stamp.map(|stamp| MetaCache {
        path: path.to_owned(),
        stamp,
        entries: Arc::clone(&entries),
    });
    entries
}

pub(crate) fn set_flags(
    state: &AppState,
    id: &str,
    favorite: bool,
    pinned: bool,
) -> Result<(), String> {
    let dirs = ActiveRecordingDirs::resolve(state)?;
    let _guard = RECORDING_META_LOCK.lock();
    let index = &state.recording_meta_path;
    let mut meta: HashMap<String, StoredRecordingMeta> =
        read_json_with_backup(index).unwrap_or_default();
    let Some(StoredRecordingMeta::Managed {
        path,
        record,
        modified,
    }) = meta.get_mut(id)
    else {
        return Err("录像路径无效".into());
    };
    if !dirs.contains(path, &mut DirectoryCache::default()) {
        return Err("录像路径无效".into());
    }
    if !matches_file(path, record, *modified) {
        return Err("录像文件已被移动或删除".into());
    }
    record.favorite = favorite;
    record.pinned = pinned;
    *META_CACHE.lock() = None;
    write_json_atomic(index, &meta)
}

fn register(index: &Path, path: &Path, record: RecordingRecord) -> Result<(), String> {
    register_then(index, path, record, || Ok(()))
}

fn register_then(
    index: &Path,
    path: &Path,
    mut record: RecordingRecord,
    finish: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let stat = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !stat.is_file() || stat.len() != record.size_bytes {
        return Err("录像路径无效".into());
    }
    record.managed = true;
    let _guard = RECORDING_META_LOCK.lock();
    let mut meta: HashMap<String, StoredRecordingMeta> =
        read_json_with_backup(index).unwrap_or_default();
    if let Some(StoredRecordingMeta::Managed {
        path: existing,
        record: prior,
        modified,
    }) = meta.get(&record.id)
    {
        if matches_file(existing, prior, *modified) {
            return Err("目标文件已存在，无法恢复".into());
        }
    }
    let id = record.id.clone();
    let previous = meta.insert(
        id.clone(),
        StoredRecordingMeta::Managed {
            path: path.into(),
            record,
            modified: mtime_millis(&stat),
        },
    );
    *META_CACHE.lock() = None;
    write_json_atomic(index, &meta)?;
    if let Err(error) = finish() {
        // Keep the previous registry if removing the Trash payload fails.
        meta.remove(&id);
        if let Some(previous) = previous {
            meta.insert(id, previous);
        }
        write_json_atomic(index, &meta)?;
        return Err(error);
    }
    Ok(())
}

/// 删除已登记的录像。列表由 recordings-changed 触发刷新。
#[tauri::command]
pub(crate) async fn delete_recordings(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    on_worker(app, move |app, state| {
        let dirs = ActiveRecordingDirs::resolve(state)?;
        let changed = {
            let _guard = state.trash_lock.lock();
            let _meta_guard = RECORDING_META_LOCK.lock();
            let changed =
                delete_recordings_in(&state.trash_dir, &state.recording_meta_path, &dirs, &ids)?;
            if changed {
                *META_CACHE.lock() = None;
            }
            changed
        };
        if changed {
            let _ = app.emit("trash-added", ());
            let _ = app.emit("recordings-changed", ());
        }
        Ok(())
    })
    .await
}

fn delete_recordings_in(
    trash_dir: &Path,
    index: &Path,
    dirs: &ActiveRecordingDirs,
    ids: &[String],
) -> Result<bool, String> {
    let mut seen = HashSet::new();
    let unique: Vec<&str> = ids
        .iter()
        .map(String::as_str)
        .filter(|id| seen.insert(*id))
        .collect();
    if unique.is_empty() {
        return Ok(false);
    }
    let mut meta: HashMap<String, StoredRecordingMeta> =
        read_json_with_backup(index).unwrap_or_default();
    let mut cache = DirectoryCache::default();
    let mut targets = Vec::with_capacity(unique.len());
    for id in unique {
        let Some(StoredRecordingMeta::Managed {
            path,
            record,
            modified,
        }) = meta.get(id)
        else {
            return Err("录像路径无效".to_string());
        };
        if !dirs.contains(path, &mut cache) {
            return Err("录像路径无效".to_string());
        }
        if !matches_file(path, record, *modified) {
            return Err("录像文件已被移动或删除".to_string());
        }
        targets.push((id.to_owned(), path.clone(), record.clone()));
    }
    let mut archived = Vec::with_capacity(targets.len());
    let result = (|| {
        for (id, path, record) in targets {
            let entry = trash::archive(trash_dir, &path, trash::TrashMedia::Recording(record))?;
            archived.push((path, entry));
            meta.remove(&id);
        }
        write_json_atomic(index, &meta)
    })();
    result
        .map(|()| true)
        .map_err(|error| trash::rollback_archive(trash_dir, archived, error))
}

pub(crate) fn restore_recording(
    state: &AppState,
    entry: &trash::TrashEntry,
    record: &RecordingRecord,
) -> Result<(), String> {
    if recording_stem(&record.file_name).is_none() {
        return Err("录像路径无效".into());
    }
    let dir = ActiveRecordingDirs::resolve(state)?.dir;
    let destination = trash::checked_file(&dir, &record.file_name)?;
    trash::copy_out(&state.trash_dir, entry, &destination)?;
    if let Err(error) = register_then(
        &state.recording_meta_path,
        &destination,
        record.clone(),
        || trash::discard(&state.trash_dir, entry),
    ) {
        let _ = fs::remove_file(&destination);
        return Err(error);
    }
    Ok(())
}

fn recording_path(state: &AppState, id: &str) -> Result<PathBuf, String> {
    let dirs = ActiveRecordingDirs::resolve(state)?;
    let meta = read_recording_meta(&state.recording_meta_path);
    recording_path_in(&meta, &dirs, id)
}

fn recording_path_in(
    meta: &HashMap<String, StoredRecordingMeta>,
    dirs: &ActiveRecordingDirs,
    id: &str,
) -> Result<PathBuf, String> {
    let mut cache = DirectoryCache::default();
    if let Some(StoredRecordingMeta::Managed {
        path,
        record,
        modified,
    }) = meta.get(id)
    {
        if dirs.contains(path, &mut cache) {
            return matches_file(path, record, *modified)
                .then(|| path.clone())
                .ok_or_else(|| "录像文件已被移动或删除".to_string());
        }
        if recording_stem(&format!("{id}.mp4")).is_none() {
            return Err("录像路径无效".into());
        }
    }
    let file_name = format!("{id}.mp4");
    if recording_stem(&file_name).is_none() {
        return Err("只能读取本应用录制的视频".into());
    }
    let managed_in_legacy = meta.values().any(|entry| {
        matches!(
            entry,
            StoredRecordingMeta::Managed { path, .. }
                if path.file_name() == Some(OsStr::new(&file_name))
                    && path.parent().is_some_and(|parent| cache.same(parent, &dirs.legacy))
        )
    });
    if managed_in_legacy {
        return Err("录像路径无效".into());
    }
    let path = trash::checked_file(&dirs.legacy, &file_name)?;
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        return Err("录像路径无效".into());
    }
    Ok(path)
}

#[tauri::command]
pub(crate) fn open_recording_location(
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let path = recording_path(&state, &id)?;
    os::open_folder(path.parent().ok_or("录像路径无效")?)
}

const OPEN_RANGE_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecordingRange {
    Full,
    Partial(u64, u64), // inclusive
    Unsatisfiable,
}

fn parse_range(header: &str, len: u64) -> Option<RecordingRange> {
    let (unit, spec) = header.trim().split_once('=')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (start, end) = spec.split_once('-')?;
    if start.is_empty() {
        let suffix: u64 = end.parse().ok()?;
        if suffix == 0 || len == 0 {
            return Some(RecordingRange::Unsatisfiable);
        }
        Some(RecordingRange::Partial(len.saturating_sub(suffix), len - 1))
    } else {
        let start: u64 = start.parse().ok()?;
        let end: u64 = if end.is_empty() {
            // 仅开放区间分块。WebKit 拖动时会要求明确的结束位置，截短会被当成提前 EOF。
            start.saturating_add(OPEN_RANGE_BYTES - 1)
        } else {
            end.parse().ok()?
        };
        if end < start {
            return None;
        }
        if start >= len {
            return Some(RecordingRange::Unsatisfiable);
        }
        Some(RecordingRange::Partial(start, end.min(len - 1)))
    }
}

type RecordingBytes = (u64, RecordingRange, Vec<u8>);

fn read_file_range(path: &Path, range: Option<&str>) -> Result<RecordingBytes, String> {
    use std::io::{Seek, SeekFrom};
    let mut file = fs::File::open(path).map_err(|_| "录像文件已被移动或删除".to_string())?;
    let len = file
        .metadata()
        .map_err(|error| format!("读取录像信息失败：{error}"))?
        .len();
    let range = range
        .and_then(|header| parse_range(header, len))
        .unwrap_or(RecordingRange::Full);
    let read_error = |error| format!("读取录像失败：{error}");
    let bytes = match range {
        RecordingRange::Partial(start, end) => {
            file.seek(SeekFrom::Start(start)).map_err(read_error)?;
            let mut bytes = vec![0; (end - start + 1) as usize];
            file.read_exact(&mut bytes).map_err(read_error)?;
            bytes
        }
        RecordingRange::Full => {
            let mut bytes = Vec::with_capacity(len as usize);
            file.read_to_end(&mut bytes).map_err(read_error)?;
            bytes
        }
        RecordingRange::Unsatisfiable => Vec::new(),
    };
    Ok((len, range, bytes))
}

/// 媒体协议用：按 id 取录像字节，支持 Range，播放器才能拖动进度条
pub(crate) fn read_range(
    state: &AppState,
    id: &str,
    range: Option<&str>,
) -> Result<RecordingBytes, String> {
    let path = recording_path(state, id)?;
    read_file_range(&path, range)
}

#[cfg(test)]
mod tests {
    use super::now_millis;

    #[test]
    fn hidden_recording_inputs_do_not_leak_preferences_from_another_platform() {
        use crate::capabilities::{CapabilityStatus, PlatformCapabilities};

        let settings = crate::settings::Settings {
            include_cursor: true,
            record_system_audio: true,
            record_microphone: true,
            ..Default::default()
        };
        let mut caps = PlatformCapabilities {
            os: "test".into(),
            display_server: "test".into(),
            recording: CapabilityStatus::yes(),
            recording_system_audio: CapabilityStatus::yes(),
            recording_microphone: CapabilityStatus::no(),
            autostart: CapabilityStatus::yes(),
            scrolling: None,
            include_cursor: CapabilityStatus::no(),
            text_recognition: CapabilityStatus::no(),
            region: CapabilityStatus::yes(),
            clipboard_history: CapabilityStatus::no(),
        };
        let options = super::RecordOptions::supported(&settings, &caps);
        assert!(options.system_audio);
        assert!(!options.microphone);
        assert!(!options.include_cursor);
        // Restoring support reuses the preference; no hidden settings reset.
        caps.recording_microphone = CapabilityStatus::yes();
        caps.include_cursor = CapabilityStatus::yes();
        caps.recording_system_audio = CapabilityStatus::no();
        let options = super::RecordOptions::supported(&settings, &caps);
        assert!(options.microphone);
        assert!(options.include_cursor);
        assert!(!options.system_audio);
        assert!(
            settings.record_microphone && settings.record_system_audio && settings.include_cursor
        );
    }

    #[test]
    fn recording_meta_round_trips_and_skips_missing_identity() {
        let path = std::env::temp_dir().join(format!(
            "snapshot-recording-meta-{}-{}.json",
            std::process::id(),
            now_millis()
        ));
        let root = path.with_extension("clips");
        std::fs::create_dir_all(&root).unwrap();
        let stem = "应用快照-2026-11-12_10-00-00";
        let stage = super::staging_output(&root).unwrap();
        std::fs::write(&stage, b"video").unwrap();
        let prior = root.join(format!("{stem}.mp4"));
        std::fs::write(&prior, b"user video").unwrap();
        let file = super::publish(&stage, stem).unwrap();
        assert_eq!(std::fs::read(&prior).unwrap(), b"user video");
        assert_eq!(file, root.join(format!("{stem} (1).mp4")));
        let record = super::RecordingRecord {
            id: "abc".into(),
            app_name: "OBS".into(),
            app_id: None,
            created_at: 0,
            favorite: false,
            pinned: false,
            managed: true,
            size_bytes: 5,
            file_name: file.file_name().unwrap().to_string_lossy().into_owned(),
        };
        let failed = super::register_then(&path, &file, record.clone(), || Err("trash".into()));
        assert!(failed.is_err());
        assert!(super::read_recording_meta(&path).is_empty());
        super::register(&path, &file, record.clone()).unwrap();
        assert!(super::register(&path, &file, record).is_err());
        let meta = super::read_recording_meta(&path);
        let super::StoredRecordingMeta::Managed {
            path: clip,
            record,
            modified,
        } = &meta["abc"]
        else {
            panic!()
        };
        assert!(super::matches_file(clip, record, *modified));
        std::fs::write(&file, b"other bytes").unwrap();
        assert!(!super::matches_file(clip, record, *modified));
        let _ = std::fs::remove_dir_all(root);
        // 早期纯字符串格式仍可正常反序列化出 app_id
        std::fs::write(&path, r#"{"legacy-rec":"/usr/bin/vlc"}"#).unwrap();
        let legacy = super::read_recording_meta(&path);
        assert_eq!(legacy["legacy-rec"].app_name(), None);
        assert_eq!(legacy["legacy-rec"].app_id(), Some("/usr/bin/vlc"));
        // 文件不存在按空索引处理，不报错
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(crate::json_backup_path(&path));
        assert!(super::read_recording_meta(&path).is_empty());
    }

    #[test]
    fn starting_and_saving_lock_only_the_effective_recording_directory() {
        use super::{settings::Settings, Path, Recorder, RecordingPhase, Session};
        let defaults = super::ActiveRecordingDirs::single(Path::new("default").to_owned());
        let default = Some(&defaults);
        let inherited = Settings {
            save_dir: "shots".into(),
            ..Default::default()
        };
        let explicit = Settings {
            recording_dir: "clips".into(),
            ..inherited.clone()
        };
        let mut recorder = Recorder {
            session: Session::Starting,
            ..Default::default()
        };
        assert!(recorder.is_busy());
        assert_eq!(recorder.shortcut_intent(), None);
        let status = recorder.status(None);
        assert_eq!(status.phase, RecordingPhase::Starting);
        assert_eq!(serde_json::to_value(&status).unwrap()["phase"], "starting");
        recorder.session = Session::Saving;
        assert_eq!(recorder.shortcut_intent(), None);
        assert!(recorder.is_busy());
        assert_eq!(
            serde_json::to_value(recorder.status(None)).unwrap()["phase"],
            "saving"
        );
        let check =
            |from: &Settings, to: &Settings| recorder.validate_directory_change(from, to, default);
        assert!(check(&inherited, &explicit).is_err());
        assert!(check(&explicit, &inherited).is_err());
        assert!(check(&inherited, &Settings::default()).is_err());
        assert!(check(&Settings::default(), &inherited).is_err());
        let mut changed = explicit.clone();
        changed.save_dir.clear();
        assert!(check(&explicit, &changed).is_ok());
        changed.recording_dir = "other".into();
        assert!(check(&explicit, &changed).is_err());
        changed.recording_dir = "shots/Recordings".into();
        assert!(check(&inherited, &changed).is_ok());
        recorder.session = Session::Idle;
        assert!(!recorder.is_busy());
        assert_eq!(recorder.status(None).phase, RecordingPhase::Idle);
        assert_eq!(recorder.shortcut_intent(), Some(None));
        assert!(recorder
            .validate_directory_change(&inherited, &explicit, default)
            .is_ok());
        recorder.quitting = true;
        assert_eq!(recorder.shortcut_intent(), None);
        assert!(recorder
            .validate_directory_change(&inherited, &explicit, default)
            .is_err());
    }

    #[test]
    fn batch_deletion_validates_upfront_and_rolls_back_on_index_failure() {
        let base = std::env::temp_dir().join(format!(
            "snapshot-recording-delete-atomic-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let clips = base.join("clips");
        let trash_dir = base.join("trash");
        let index = base.join("recording-meta.json");
        std::fs::create_dir_all(&clips).unwrap();

        let file_a = clips.join("Snapshot-2026-11-12_10-00-00.mp4");
        let file_b = clips.join("Snapshot-2026-11-12_11-00-00.mp4");
        std::fs::write(&file_a, b"clip-a").unwrap();
        std::fs::write(&file_b, b"clip-b").unwrap();

        let make_rec = |id: &str, name: &str, created_at: u64| super::RecordingRecord {
            id: id.into(),
            file_name: name.into(),
            app_name: "Code".into(),
            app_id: None,
            created_at,
            size_bytes: 6,
            favorite: true,
            pinned: false,
            managed: true,
        };
        let rec_a = make_rec("rec-a", "Snapshot-2026-11-12_10-00-00.mp4", 100);
        let rec_b = make_rec("rec-b", "Snapshot-2026-11-12_11-00-00.mp4", 200);
        super::register(&index, &file_a, rec_a.clone()).unwrap();
        super::register(&index, &file_b, rec_b.clone()).unwrap();

        let dirs = super::ActiveRecordingDirs::single(clips.clone());

        // 批量删除中混入无效 ID：全部预检拦截，前面的合法文件不得被提前挪入回收站。
        let mixed = vec!["rec-a".to_string(), "missing-id".to_string()];
        assert!(super::delete_recordings_in(&trash_dir, &index, &dirs, &mixed).is_err());
        assert_eq!(std::fs::read(&file_a).unwrap(), b"clip-a");
        assert!(crate::trash::list(&trash_dir).unwrap().is_empty());

        // 索引写盘失败时必须把已归档录像滚回原目录，保持磁盘与登记表一致。
        let unwritable_index = base.join("dir-as-index");
        std::fs::create_dir_all(&unwritable_index).unwrap();
        std::fs::copy(&index, crate::json_backup_path(&unwritable_index)).unwrap();
        assert!(super::delete_recordings_in(
            &trash_dir,
            &unwritable_index,
            &dirs,
            &["rec-a".to_string()]
        )
        .is_err());
        assert_eq!(std::fs::read(&file_a).unwrap(), b"clip-a");
        assert!(crate::trash::list(&trash_dir).unwrap().is_empty());
        assert_eq!(
            super::collect_recordings_in(&super::read_recording_meta(&index), &dirs),
            vec![rec_b.clone(), rec_a.clone()]
        );

        // 跨分区回滚走 copy_new 写出新文件时，也必须保留原修改时间，不能使已登记录像在历史中隐身。
        let cross_device_copy = base.join("copied.mp4");
        std::thread::sleep(std::time::Duration::from_millis(15));
        crate::trash::copy_new(&file_a, &cross_device_copy).unwrap();
        std::fs::remove_file(&file_a).unwrap();
        crate::trash::copy_new(&cross_device_copy, &file_a).unwrap();
        std::fs::remove_file(&cross_device_copy).unwrap();
        let meta_after_copy = super::read_recording_meta(&index);
        assert_eq!(
            super::collect_recordings_in(&meta_after_copy, &dirs),
            vec![rec_b.clone(), rec_a.clone()]
        );
        assert_eq!(
            super::recording_path_in(&meta_after_copy, &dirs, "rec-a").unwrap(),
            file_a
        );

        // 重复 ID 去重且正常批量删除成功。
        assert!(super::delete_recordings_in(
            &trash_dir,
            &index,
            &dirs,
            &[
                "rec-a".to_string(),
                "rec-a".to_string(),
                "rec-b".to_string()
            ]
        )
        .unwrap());
        assert!(!file_a.exists() && !file_b.exists());
        assert_eq!(crate::trash::list(&trash_dir).unwrap().len(), 2);
        assert!(super::read_recording_meta(&index).is_empty());

        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn recording_path_matches_collection_scope_across_workspaces_and_legacy_stems() {
        let base = std::env::temp_dir().join(format!(
            "snapshot-recording-path-scope-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let index = base.join("recording-meta.json");
        let dir_a = base.join("workspace-a");
        let dir_b = base.join("workspace-b");
        let legacy_b = base.join("legacy-b");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();
        std::fs::create_dir_all(&legacy_b).unwrap();

        let stem = "Snapshot-2026-11-12_10-00-00";
        let file_name = format!("{stem}.mp4");
        let managed_a = dir_a.join(&file_name);
        let legacy_file_b = legacy_b.join(&file_name);
        std::fs::write(&managed_a, b"workspace-a").unwrap();
        std::fs::write(&legacy_file_b, b"legacy-b").unwrap();

        // 若旧登记表曾用时间戳 stem 在目录 A 登记，切换到目录 B + legacy-b 时，
        // 列表和播放/定位路径必须一致解析到 legacy-b 中的同名旧录像。
        let rec_same_id = super::RecordingRecord {
            id: stem.into(),
            file_name: file_name.clone(),
            app_name: "Code".into(),
            app_id: None,
            created_at: 100,
            size_bytes: 11,
            favorite: false,
            pinned: false,
            managed: true,
        };
        let rec_only_a = super::RecordingRecord {
            id: "snapshot-100-1-0".into(),
            file_name,
            app_name: "Code".into(),
            app_id: None,
            created_at: 100,
            size_bytes: 11,
            favorite: false,
            pinned: false,
            managed: true,
        };
        super::register(&index, &managed_a, rec_same_id).unwrap();
        super::register(&index, &managed_a, rec_only_a).unwrap();
        let meta = super::read_recording_meta(&index);

        let active_b = super::ActiveRecordingDirs::new(dir_b, legacy_b);
        let listed = super::collect_recordings_in(&meta, &active_b);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, stem);
        assert!(!listed[0].managed);
        assert_eq!(
            super::recording_path_in(&meta, &active_b, stem).unwrap(),
            legacy_file_b
        );
        assert!(super::recording_path_in(&meta, &active_b, "snapshot-100-1-0").is_err());

        // 托管目录与 legacy 相同时，文件被同名替换后不可通过原始时间戳 stem 绕过校验读取。
        let dir_c = base.join("workspace-c");
        std::fs::create_dir_all(&dir_c).unwrap();
        let managed_c = dir_c.join(format!("{stem}.mp4"));
        std::fs::write(&managed_c, b"authentic").unwrap();
        let rec_c = super::RecordingRecord {
            id: "snapshot-200-1-0".into(),
            file_name: format!("{stem}.mp4"),
            app_name: "Code".into(),
            app_id: None,
            created_at: 200,
            size_bytes: 9,
            favorite: false,
            pinned: false,
            managed: true,
        };
        super::register(&index, &managed_c, rec_c).unwrap();
        std::fs::write(&managed_c, b"tampered-content").unwrap();
        let meta_c = super::read_recording_meta(&index);
        let single_c = super::ActiveRecordingDirs::single(dir_c);
        assert!(super::collect_recordings_in(&meta_c, &single_c).is_empty());
        assert!(super::recording_path_in(&meta_c, &single_c, "snapshot-200-1-0").is_err());
        assert!(super::recording_path_in(&meta_c, &single_c, stem).is_err());

        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn recording_paths_skip_lookups_for_direct_reads_and_cache_unknown_parents_per_batch() {
        use super::{ActiveRecordingDirs, DirectoryCache};
        let base = std::env::temp_dir().join(format!(
            "snapshot-dir-lookup-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let current = base.join("selected");
        let old = base.join("old");
        let dirs = ActiveRecordingDirs::single(current.clone());
        let mut cache = DirectoryCache::default();
        for i in 0..1000 {
            assert!(dirs.contains(&current.join(format!("{i}.mp4")), &mut cache));
        }
        assert!(cache.resolved.is_empty());
        for i in 0..1000 {
            assert!(!dirs.contains(&old.join(format!("{i}.mp4")), &mut cache));
        }
        // 两个都不存在的目录不能被当成同一目录。
        assert_eq!(cache.resolved.len(), 2);
        assert!(cache.resolved.values().all(Option::is_none));
    }

    #[test]
    fn current_and_legacy_directories_follow_the_same_settings_snapshot() {
        use super::{settings::Settings, ActiveRecordingDirs, Path};
        let defaults = super::default_recording_dirs_for_mode(Path::new("isolated"), true).unwrap();
        let mut settings = Settings::default();
        let select = |s: &Settings| ActiveRecordingDirs::for_settings(s, Some(&defaults)).unwrap();
        let dirs = select(&settings);
        assert_eq!(dirs.dir, Path::new("isolated"));
        assert_eq!(dirs.legacy, dirs.dir);
        settings.save_dir = "shots".into();
        let dirs = select(&settings);
        assert_eq!(dirs.dir, Path::new("shots/Recordings"));
        assert_eq!(dirs.legacy, Path::new("shots"));
        settings.recording_dir = "clips".into();
        let dirs = select(&settings);
        assert_eq!(dirs.dir, Path::new("clips"));
        assert_eq!(dirs.legacy, dirs.dir);
        assert!(ActiveRecordingDirs::for_settings(&Settings::default(), None).is_err());
    }

    #[test]
    fn managed_recordings_follow_the_active_recording_directory() {
        let base = std::env::temp_dir().join(format!(
            "snapshot-recording-dirs-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let index = base.join("recording-meta.json");
        let dir_a = base.join("workspace-a");
        let dir_b = base.join("workspace-b");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let file_a = dir_a.join("Snapshot-2026-11-12_10-00-00.mp4");
        let file_b = dir_b.join("Snapshot-2026-11-12_11-00-00.mp4");
        std::fs::write(&file_a, b"clip-a").unwrap();
        std::fs::write(&file_b, b"clip-b-data").unwrap();

        let rec_a = super::RecordingRecord {
            id: "rec-a".into(),
            file_name: "Snapshot-2026-11-12_10-00-00.mp4".into(),
            app_name: "Code".into(),
            app_id: None,
            created_at: 100,
            size_bytes: 6,
            favorite: true,
            pinned: false,
            managed: true,
        };
        let rec_b = super::RecordingRecord {
            id: "rec-b".into(),
            file_name: "Snapshot-2026-11-12_11-00-00.mp4".into(),
            app_name: "Browser".into(),
            app_id: None,
            created_at: 200,
            size_bytes: 11,
            favorite: false,
            pinned: true,
            managed: true,
        };
        super::register(&index, &file_a, rec_a.clone()).unwrap();
        super::register(&index, &file_b, rec_b.clone()).unwrap();

        let meta = super::read_recording_meta(&index);
        let active_a = super::ActiveRecordingDirs::single(dir_a.clone());
        let active_b = super::ActiveRecordingDirs::single(dir_b.clone());

        // 换到同一个目录的另一条路径，仍应只显示原来的托管录像和收藏标记。
        let nested = dir_a.join("nested");
        std::fs::create_dir(&nested).unwrap();
        let alias = nested.join("..");
        let via_parent = super::ActiveRecordingDirs::single(alias);
        assert_eq!(
            super::collect_recordings_in(&meta, &via_parent),
            vec![rec_a.clone()]
        );
        #[cfg(unix)]
        {
            let alias = base.join("alias");
            std::os::unix::fs::symlink(&dir_a, &alias).unwrap();
            let linked = super::ActiveRecordingDirs::single(alias.clone());
            assert_eq!(
                super::collect_recordings_in(&meta, &linked),
                vec![rec_a.clone()]
            );
            // 软链接被重新指向后，下一次读取必须使用新目录。
            std::fs::remove_file(&alias).unwrap();
            std::os::unix::fs::symlink(&dir_b, &alias).unwrap();
            assert_eq!(
                super::collect_recordings_in(&meta, &linked),
                vec![rec_b.clone()]
            );
        }

        // 新目录和旧目录里同名的两个文件必须都能访问。旧文件仍是只读。
        let legacy = base.join("legacy");
        std::fs::create_dir(&legacy).unwrap();
        std::fs::write(legacy.join(&rec_a.file_name), b"legacy").unwrap();
        let split = super::ActiveRecordingDirs::new(dir_a.clone(), legacy);
        let both = super::collect_recordings_in(&meta, &split);
        assert_eq!(both.len(), 2);
        assert!(both.contains(&rec_a));
        assert!(both.iter().any(|r| !r.managed && r.size_bytes == 6));

        assert_eq!(
            super::collect_recordings_in(&meta, &active_a),
            vec![rec_a.clone()]
        );
        assert_eq!(super::collect_recordings_in(&meta, &active_b), vec![rec_b]);
        // 切回原目录时原有托管录像及收藏标记保持完整
        assert_eq!(super::collect_recordings_in(&meta, &active_a), vec![rec_a]);
        // 文件被同名替换后不可绕过校验，别名下也不能作为旧录像重新出现。
        std::fs::write(&file_a, b"replaced").unwrap();
        assert!(super::collect_recordings_in(&meta, &via_parent).is_empty());

        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn empty_or_missing_recording_files_are_rejected() {
        let path = std::env::temp_dir().join(format!(
            "snapshot-recording-validation-{}-{}",
            std::process::id(),
            now_millis()
        ));
        assert!(super::validate_recording_output(&path).is_err());
        std::fs::write(&path, []).unwrap();
        assert!(super::validate_recording_output(&path).is_err());
        assert!(!path.exists());
        std::fs::write(&path, b"mp4").unwrap();
        assert!(super::validate_recording_output(&path).is_ok());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn only_own_recordings_are_listed_and_deletable() {
        assert_eq!(
            super::recording_stem("应用快照-2026-11-12_10-30-00.mp4"),
            Some("应用快照-2026-11-12_10-30-00")
        );
        assert_eq!(
            super::recording_stem("Snapshot-2026-11-12_10-30-00.mp4"),
            Some("Snapshot-2026-11-12_10-30-00")
        );
        // 下载目录里别人的视频、改过扩展名的、带路径的都不认
        assert_eq!(super::recording_stem("movie.mp4"), None);
        assert_eq!(
            super::recording_stem("应用快照-2026-11-12_10-30-00.mkv"),
            None
        );
        assert_eq!(super::recording_stem("应用快照-x/../../etc.mp4"), None);
    }

    #[test]
    fn recording_time_comes_from_the_file_name() {
        use chrono::TimeZone;
        let local = chrono::Local
            .with_ymd_and_hms(2026, 11, 12, 10, 30, 0)
            .unwrap();
        let stem = format!("应用快照-{}", local.format("%Y-%m-%d_%H-%M-%S"));
        assert_eq!(
            super::parse_recording_time(&stem),
            Some(local.timestamp_millis() as u64)
        );
        assert_eq!(super::parse_recording_time("应用快照-不是时间"), None);
    }

    #[test]
    fn scan_skips_unrelated_files_and_the_active_recording() {
        let dir = std::env::temp_dir().join(format!(
            "snapshot-recording-scan-{}-{}",
            std::process::id(),
            now_millis()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let older = dir.join("应用快照-2026-11-11_09-00-00.mp4");
        let newer = dir.join("Snapshot-2026-11-12_10-30-00.mp4");
        let active = dir.join("应用快照-2026-11-12_11-00-00.mp4");
        std::fs::write(&older, b"old").unwrap();
        std::fs::write(&newer, b"newer-longer").unwrap();
        std::fs::write(&active, b"still-writing").unwrap();
        std::fs::write(dir.join("别人的视频.mp4"), b"not ours").unwrap();
        std::fs::write(dir.join("notes.txt"), b"text").unwrap();

        std::fs::write(dir.join("Snapshot-family.mp4"), b"unrelated").unwrap();
        let records =
            super::scan_recordings(&dir, &super::HashSet::from([active.file_name().unwrap()]));
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].id, "Snapshot-2026-11-12_10-30-00");
        assert_eq!(records[0].size_bytes, 12);
        assert_eq!(records[1].id, "应用快照-2026-11-11_09-00-00");
        assert!(records[0].created_at > records[1].created_at);

        let all = super::scan_recordings(&dir, &super::HashSet::new());
        assert_eq!(all.len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn range_headers_cover_the_shapes_players_send() {
        use super::RecordingRange::{Partial, Unsatisfiable};
        use super::{parse_range, OPEN_RANGE_BYTES};

        assert_eq!(parse_range("bytes=0-1", 100), Some(Partial(0, 1)));
        assert_eq!(parse_range("bytes=0-", 100), Some(Partial(0, 99)));
        assert_eq!(parse_range("bytes=10-19", 100), Some(Partial(10, 19)));
        assert_eq!(parse_range("bytes=-10", 100), Some(Partial(90, 99)));
        assert_eq!(parse_range("bytes=95-500", 100), Some(Partial(95, 99)));
        assert_eq!(parse_range("bytes=100-", 100), Some(Unsatisfiable));
        assert_eq!(parse_range("bytes=-0", 100), Some(Unsatisfiable));
        assert_eq!(parse_range("bytes=0-", 0), Some(Unsatisfiable));
        assert_eq!(parse_range("bytes=-10", 0), Some(Unsatisfiable));
        assert_eq!(parse_range("bytes=0-1,5-6", 100), None);
        assert_eq!(parse_range("items=0-1", 100), None);
        let len = 64 * 1024 * 1024;
        assert_eq!(
            parse_range("Bytes=0-", len),
            Some(Partial(0, OPEN_RANGE_BYTES - 1))
        );
        assert_eq!(
            parse_range("bytes=0-8388607", len),
            Some(Partial(0, 8388607))
        );
        assert_eq!(
            parse_range("bytes=-8388608", len),
            Some(Partial(len - 8388608, len - 1))
        );
        assert_eq!(
            parse_range("bytes=18446744073709551613-", u64::MAX),
            Some(Partial(u64::MAX - 2, u64::MAX - 1))
        );
    }

    #[test]
    fn file_reads_return_the_requested_slice() {
        use super::RecordingRange::{Full, Partial, Unsatisfiable};

        let path = std::env::temp_dir().join(format!(
            "snapshot-recording-range-{}-{}",
            std::process::id(),
            now_millis()
        ));
        std::fs::write(&path, b"0123456789").unwrap();
        let (len, span, bytes) = super::read_file_range(&path, Some("bytes=2-5")).unwrap();
        assert_eq!(len, 10);
        assert_eq!(span, Partial(2, 5));
        assert_eq!(bytes, b"2345");
        let (len, span, bytes) = super::read_file_range(&path, Some("bytes=-3")).unwrap();
        assert_eq!(len, 10);
        assert_eq!(span, Partial(7, 9));
        assert_eq!(bytes, b"789");
        let (len, span, bytes) = super::read_file_range(&path, None).unwrap();
        assert_eq!(len, 10);
        assert_eq!(span, Full);
        assert_eq!(bytes, b"0123456789");
        let (len, span, bytes) = super::read_file_range(&path, Some("bytes=10-")).unwrap();
        assert_eq!((len, span), (10, Unsatisfiable));
        assert!(bytes.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn open_ranges_resume_at_the_next_byte_through_the_last_short_chunk() {
        use super::{read_file_range, RecordingRange::Partial, OPEN_RANGE_BYTES};

        let len = 2 * OPEN_RANGE_BYTES + 37;
        let original: Vec<_> = (0..len).map(|i| (i % 251) as u8).collect();
        let path = std::env::temp_dir().join(format!(
            "snapshot-recording-continuation-{}-{}",
            std::process::id(),
            now_millis()
        ));
        std::fs::write(&path, &original).unwrap();
        let mut offset = 0;
        for expected_len in [OPEN_RANGE_BYTES, OPEN_RANGE_BYTES, 37] {
            let range = format!("bytes={offset}-");
            let (total, span, bytes) = read_file_range(&path, Some(&range)).unwrap();
            let next = offset + expected_len;
            assert_eq!(total, len);
            assert_eq!(span, Partial(offset, next - 1));
            assert_eq!(bytes, original[offset as usize..next as usize]);
            offset = next;
        }
        assert_eq!(offset, len);
        // WebKit 可以用固定区间或后缀一次索取超过一块的数据。
        for range in [format!("bytes=0-{}", len - 1), format!("bytes=-{len}")] {
            let (total, span, bytes) = read_file_range(&path, Some(&range)).unwrap();
            assert_eq!((total, span), (len, Partial(0, len - 1)));
            assert_eq!(bytes, original);
        }
        std::fs::remove_file(path).unwrap();
    }

    /// Linux 测试报告里的环境：没有 ~/.config/user-dirs.dirs，dirs 拿不到下载目录。
    /// 这时要退回 ~/Downloads，而不是报「无法确定录制保存目录」。
    #[cfg(target_os = "linux")]
    #[test]
    fn falls_back_to_home_downloads_without_xdg_user_dirs() {
        let config =
            std::env::temp_dir().join(format!("snapshot-no-user-dirs-{}", std::process::id()));
        std::fs::create_dir_all(&config).expect("建临时配置目录失败");
        let old = std::env::var_os("XDG_CONFIG_HOME");
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &config) };
        let xdg_download = dirs::download_dir();
        let resolved = super::default_recording_dir();
        unsafe {
            match old {
                Some(value) => std::env::set_var("XDG_CONFIG_HOME", value),
                None => std::env::remove_var("XDG_CONFIG_HOME"),
            }
        }
        let _ = std::fs::remove_dir_all(&config);

        assert_eq!(xdg_download, None, "临时配置目录里不该有 user-dirs.dirs");
        assert_eq!(
            resolved,
            dirs::home_dir().map(|home| home.join("Downloads"))
        );
    }
}
