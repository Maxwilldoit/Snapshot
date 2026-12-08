//! 窗口录制的共享部分：选目标、定落盘位置、记录状态。
//! 怎么录由各平台自己决定（WGC / ScreenCaptureKit / ffmpeg+portal），见 `os::start_recording`。

use super::*;
use chrono::Local;
use serde::Deserialize;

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

struct Finished {
    target: String,
    app_id: Option<String>,
    output: PathBuf,
}

#[derive(Default)]
pub(crate) struct Recorder {
    active: Option<Active>,
    /// 正在停止并落盘收尾的文件路径：停止期间释放 recorder 锁，但列表与媒体协议仍需避开该半成品文件
    stopping_output: Option<PathBuf>,
    /// 上一次录制异常结束的原因，在下一次状态查询里带给界面
    last_message: Option<String>,
    /// 应用已进入退出流程：拒绝在退出后登记新启动的录制会话
    quitting: bool,
}

static RECORDING_OP_LOCK: Mutex<()> = Mutex::new(());
static RECORDING_FINALIZE_LOCK: Mutex<()> = Mutex::new(());
static RECORDING_META_LOCK: Mutex<()> = Mutex::new(());

impl Recorder {
    pub(crate) fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// 正在写或正在收尾的那个文件：列表和媒体协议都要避开它，免得把半截录像当成品
    pub(crate) fn active_output(&self) -> Option<PathBuf> {
        self.active
            .as_ref()
            .map(|active| active.output.clone())
            .or_else(|| self.stopping_output.clone())
    }

    fn status(&self, message: Option<String>) -> RecordingStatus {
        RecordingStatus {
            active: self.active.is_some(),
            target: self.active.as_ref().map(|active| active.target.clone()),
            started_at: self.active.as_ref().map(|active| active.started_at),
            message: message.or_else(|| self.last_message.clone()),
        }
    }

    /// 录制可能自己结束了（macOS 的录制组件崩溃等）：发现了就收尾并记下原因。
    fn refresh(&mut self) -> Option<String> {
        if let Some(reason) = self
            .active
            .as_mut()
            .and_then(|active| active.session.exit_reason())
        {
            self.active = None;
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
        recorder.active.take()
    };
    if let Some(active) = active {
        if active
            .session
            .stop()
            .and_then(|()| validate_recording_output(&active.output))
            .is_ok()
        {
            if let Some(stem) = active
                .output
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(recording_stem)
            {
                write_recording_meta_entry(
                    &state.recording_meta_path,
                    stem,
                    &active.target,
                    active.app_id,
                );
            }
        }
    }
}

fn validate_recording_output(path: &Path) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|error| format!("录制文件不可用：{error}"))?;
    if !metadata.is_file() || metadata.len() == 0 {
        let _ = fs::remove_file(path);
        return Err("录制没有生成有效文件".into());
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecordingStatus {
    pub(crate) active: bool,
    pub(crate) target: Option<String>,
    pub(crate) started_at: Option<u64>,
    /// 启动时的 UI 提示（如 Linux portal 需重新选窗）；停止时为 None。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) message: Option<String>,
}

#[tauri::command]
pub(crate) fn get_recording_status(app: AppHandle, state: State<'_, AppState>) -> RecordingStatus {
    let mut recorder = state.recorder.lock();
    let failure = recorder.refresh();
    let status = recorder.status(None);
    drop(recorder);
    if let Some(reason) = failure {
        eprintln!("snapshot: recording stopped unexpectedly: {reason}");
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

/// 录制产物目录：优先 recording_dir，其次沿用截图的 save_dir，都没填就落到默认录制目录
/// （正式版为「下载」，开发态隔离到应用开发数据目录，避免测试录屏混入正式版历史）。
fn resolve_recording_dir(
    state: &AppState,
    settings: &settings::Settings,
) -> Result<PathBuf, String> {
    for candidate in [settings.recording_dir.trim(), settings.save_dir.trim()] {
        if !candidate.is_empty() {
            return Ok(PathBuf::from(snapshots::expand_user_path(candidate)));
        }
    }
    state
        .recordings_dir
        .clone()
        .ok_or_else(|| "无法确定录制保存目录".to_string())
}

/// 正式版默认录制目录（「下载」；Linux 无 XDG 配置时退回 ~/Downloads）；开发态隔离在应用开发数据目录。
pub(crate) fn default_recording_dir_for_mode(
    app_data_recordings: &Path,
    dev_isolated: bool,
) -> Option<PathBuf> {
    if dev_isolated {
        return Some(app_data_recordings.to_path_buf());
    }
    default_recording_dir()
}

pub(crate) fn default_recording_dir() -> Option<PathBuf> {
    dirs::download_dir().or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
}

/// 在系统文件管理器里打开录制目录。目录可能还没建过，先建出来再打开。
#[tauri::command]
pub(crate) fn open_recordings_dir(state: State<'_, AppState>) -> Result<String, String> {
    let path = resolve_recording_dir(&state, &state.settings.lock())?;
    fs::create_dir_all(&path).map_err(|error| format!("无法创建录制目录：{error}"))?;
    os::open_folder(&path)?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
pub(crate) fn get_recording_dir(state: State<'_, AppState>) -> Result<String, String> {
    Ok(resolve_recording_dir(&state, &state.settings.lock())?
        .to_string_lossy()
        .to_string())
}

#[tauri::command]
pub(crate) async fn toggle_recording(
    app: AppHandle,
    target_id: Option<u32>,
) -> Result<RecordingStatus, String> {
    on_worker(app, move |app, state| {
        toggle_recording_now(app, state, target_id)
    })
    .await
}

fn toggle_recording_now(
    app: &AppHandle,
    state: &AppState,
    target_id: Option<u32>,
) -> Result<RecordingStatus, String> {
    let _op_guard = RECORDING_OP_LOCK.lock();
    let finalize_guard = RECORDING_FINALIZE_LOCK.lock();
    let active_to_stop = {
        let mut recorder = state.recorder.lock();
        if recorder.quitting {
            return Ok(recorder.status(None));
        }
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
        let active = recorder.active.take();
        recorder.stopping_output = active.as_ref().map(|item| item.output.clone());
        active
    };

    if let Some(active) = active_to_stop {
        let candidate = Finished {
            target: active.target,
            app_id: active.app_id,
            output: active.output,
        };
        let stop_result = active
            .session
            .stop()
            .and_then(|()| validate_recording_output(&candidate.output));
        let (finished, status) = {
            let mut recorder = state.recorder.lock();
            recorder.stopping_output = None;
            let finished = match stop_result {
                Ok(()) => Some(candidate),
                Err(error) => {
                    recorder.last_message = Some(error);
                    None
                }
            };
            (finished, recorder.status(None))
        };
        return match finished {
            Some(finished) => {
                // 来源应用名与稳定标识持久化在 recording-meta.json，不受数量上限截断
                if let Some(stem) = finished
                    .output
                    .file_name()
                    .and_then(|name| name.to_str())
                    .and_then(recording_stem)
                {
                    write_recording_meta_entry(
                        &state.recording_meta_path,
                        stem,
                        &finished.target,
                        finished.app_id,
                    );
                }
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
    let output_dir = resolve_recording_dir(state, &settings)?;
    fs::create_dir_all(&output_dir).map_err(|error| error.to_string())?;
    let timestamp = Local::now().format("%Y-%m-%d_%H-%M-%S");
    let output = output_dir.join(if interface_is_english() {
        format!("Snapshot-{timestamp}.mp4")
    } else {
        format!("应用快照-{timestamp}.mp4")
    });

    let used_previous = target_id.is_none() && !os::recording_uses_system_picker();
    let options = RecordOptions::supported(&settings, &os::capabilities());
    let (session, message) =
        os::start_recording(target.id, &options, &output).inspect_err(|error| {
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
    let _finalize_guard = RECORDING_FINALIZE_LOCK.lock();
    let mut orphaned_session = None;
    let status = {
        let mut recorder = state.recorder.lock();
        if recorder.quitting {
            orphaned_session = Some(session);
            recorder.status(None)
        } else {
            recorder.last_message = None;
            recorder.active = Some(Active {
                session,
                target: target.app_name,
                app_id,
                started_at: now_millis(),
                output: output.clone(),
            });
            recorder.status(message)
        }
    };
    if let Some(session) = orphaned_session {
        let _ = session.stop();
        let _ = fs::remove_file(&output);
        return Ok(status);
    }
    let _ = app.emit("recording-changed", &status);
    let _ = app.emit("pet-event", "recording.started");
    Ok(status)
}

/// 历史页里的一段录像。不另建索引：目录就是事实来源，文件名里带着录制时间。
/// 时长和画面尺寸由前端用 video 元素量（preload=metadata），后端不引入解码依赖。
#[derive(Clone, Debug, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecordingRecord {
    /// 文件名去掉 .mp4，媒体协议按它取文件
    pub(crate) id: String,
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
    RECORDING_PREFIXES
        .iter()
        .any(|prefix| stem.starts_with(prefix))
        .then_some(stem)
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

/// 扫目录列出录像，新的在前；exclude 是正在录的那个文件。
/// 先按文件名（前缀 + `.mp4`）过滤再查 metadata，避免在文件众多的「下载」目录中对无关文件逐一 stat。
fn scan_recordings(dir: &Path, exclude: Option<&Path>) -> Vec<RecordingRecord> {
    let mut records = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return records;
    };
    for entry in entries.flatten() {
        let raw_name = entry.file_name();
        let Some(file_name) = raw_name.to_str() else {
            continue;
        };
        let Some(stem) = recording_stem(file_name) else {
            continue;
        };
        let path = entry.path();
        if exclude == Some(path.as_path()) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        records.push(RecordingRecord {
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
    let Ok(dir) = resolve_recording_dir(state, &state.settings.lock()) else {
        return Vec::new();
    };
    list_recordings_in(state, &dir)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum StoredRecordingMeta {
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
        }
    }
}

fn list_recordings_in(state: &AppState, dir: &Path) -> Vec<RecordingRecord> {
    let active = state.recorder.lock().active_output();
    let mut records = scan_recordings(dir, active.as_deref());
    if !records.is_empty() {
        let meta = read_recording_meta(&state.recording_meta_path);
        for record in &mut records {
            let entry = meta.get(&record.id);
            record.app_name = entry
                .and_then(StoredRecordingMeta::app_name)
                .map(str::to_string)
                .unwrap_or_else(|| ui_text("录屏", "Recording").to_string());
            record.app_id = os::reconcile_app_id(
                &record.app_name,
                entry.and_then(StoredRecordingMeta::app_id),
            );
        }
    }
    records
}

#[tauri::command]
pub(crate) async fn list_recordings(app: AppHandle) -> Result<Vec<RecordingRecord>, String> {
    on_worker(app, |_app, state| Ok(list_recordings_now(state))).await
}

/// 录屏元数据索引：`{ 录像 id: { appName, appId } }`（兼容读取早期纯字符串 `appId`）。
fn read_recording_meta(path: &Path) -> HashMap<String, StoredRecordingMeta> {
    let _guard = RECORDING_META_LOCK.lock();
    read_json_with_backup(path).unwrap_or_default()
}

/// 停止录制时持久化目标应用名称与稳定标识；均为空时不写冗余条目。
fn write_recording_meta_entry(path: &Path, id: &str, app_name: &str, app_id: Option<String>) {
    let trimmed_name = app_name.trim();
    if trimmed_name.is_empty() && app_id.is_none() {
        return;
    }
    let _guard = RECORDING_META_LOCK.lock();
    let mut meta: HashMap<String, StoredRecordingMeta> =
        read_json_with_backup(path).unwrap_or_default();
    let preserved_id = app_id.or_else(|| {
        meta.get(id)
            .and_then(StoredRecordingMeta::app_id)
            .map(str::to_string)
    });
    meta.insert(
        id.to_string(),
        StoredRecordingMeta::Detailed {
            app_name: trimmed_name.to_string(),
            app_id: preserved_id,
        },
    );
    let _ = write_json_atomic(path, &meta);
}

/// 删掉选中的几段，返回删完后的列表。正在录的那段不删。
#[tauri::command]
pub(crate) async fn delete_recordings(
    app: AppHandle,
    ids: Vec<String>,
) -> Result<Vec<RecordingRecord>, String> {
    on_worker(app, move |app, state| {
        let dir = resolve_recording_dir(state, &state.settings.lock())?;
        let _guard = state.trash_lock.lock();
        let records = list_recordings_in(state, &dir);
        let result = records
            .into_iter()
            .filter(|record| ids.contains(&record.id))
            .try_for_each(|record| {
                let path = trash::checked_file(&dir, &record.file_name)?;
                let recorder = state.recorder.lock();
                if recorder.active_output().as_deref() == Some(path.as_path()) {
                    return Err("这段录像还在录制中".into());
                }
                trash::archive(
                    &state.trash_dir,
                    &path,
                    trash::TrashMedia::Recording(record),
                )
                .map(|_| ())
            });
        let _ = app.emit("recordings-changed", ());
        result?;
        Ok(list_recordings_now(state))
    })
    .await
}

pub(crate) fn restore_recording(
    state: &AppState,
    entry: &trash::TrashEntry,
    record: &RecordingRecord,
) -> Result<(), String> {
    if recording_stem(&record.file_name) != Some(record.id.as_str()) {
        return Err("录像路径无效".into());
    }
    let dir = resolve_recording_dir(state, &state.settings.lock())?;
    let destination = trash::checked_file(&dir, &record.file_name)?;
    let recorder = state.recorder.lock();
    if recorder.active_output().as_deref() == Some(destination.as_path()) {
        return Err("这段录像还在录制中".into());
    }
    trash::copy_out(&state.trash_dir, entry, &destination)?;
    if let Err(error) = trash::discard(&state.trash_dir, entry) {
        let _ = fs::remove_file(destination);
        return Err(error);
    }
    Ok(())
}

/// 按 id 校验出录像的真实路径：只放行本应用命名、不带路径分隔符的 id
fn recording_path(state: &AppState, id: &str) -> Result<PathBuf, String> {
    if id.contains('/') || id.contains('\\') || id.contains("..") {
        return Err("录像路径无效".into());
    }
    let file_name = format!("{id}.mp4");
    if recording_stem(&file_name).is_none() {
        return Err("只能读取本应用录制的视频".into());
    }
    let dir = resolve_recording_dir(state, &state.settings.lock())?;
    let path = dir.join(&file_name);
    if state.recorder.lock().active_output().as_deref() == Some(path.as_path()) {
        return Err("这段录像还在录制中".into());
    }
    Ok(path)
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
        super::write_recording_meta_entry(
            &path,
            "应用快照-2026-11-12_10-00-00",
            "OBS Studio",
            Some("/usr/bin/obs".into()),
        );
        let meta = super::read_recording_meta(&path);
        let stored = meta.get("应用快照-2026-11-12_10-00-00").unwrap();
        assert_eq!(stored.app_name(), Some("OBS Studio"));
        assert_eq!(stored.app_id(), Some("/usr/bin/obs"));
        assert_eq!(meta.get("没有标识的旧录像"), None);
        // 后续更新名称时若 app_id 为空，保留已有 app_id；两者均空时不写入
        super::write_recording_meta_entry(&path, "应用快照-2026-11-12_10-00-00", "OBS", None);
        let updated = super::read_recording_meta(&path);
        let stored = updated.get("应用快照-2026-11-12_10-00-00").unwrap();
        assert_eq!(stored.app_name(), Some("OBS"));
        assert_eq!(stored.app_id(), Some("/usr/bin/obs"));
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
        assert_eq!(
            super::recording_stem("应用快照-x/../../etc.mp4"),
            Some("应用快照-x/../../etc")
        );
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

        let records = super::scan_recordings(&dir, Some(&active));
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].id, "Snapshot-2026-11-12_10-30-00");
        assert_eq!(records[0].size_bytes, 12);
        assert_eq!(records[1].id, "应用快照-2026-11-11_09-00-00");
        assert!(records[0].created_at > records[1].created_at);

        let all = super::scan_recordings(&dir, None);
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
