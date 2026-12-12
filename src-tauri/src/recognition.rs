//! The on-demand copy action never enables indexing. Only committed images from
//! the active History directory enter the serial, opt-in recognition queue.
use super::*;
use crate::snapshots::SnapshotRecord;
use std::collections::VecDeque;

#[derive(Default)]
pub(crate) struct Index {
    directory: Option<PathBuf>,
    queue: VecDeque<Job>,
    running: bool,
    active: Option<String>,
    words: HashMap<String, String>,
}

struct Job {
    id: String,
    source: PathBuf,
    cache: PathBuf,
}

fn cache_path(state: &AppState, dir: &Path, id: &str) -> PathBuf {
    let key = dir.join(id);
    let hash = clipboard_history::hash_bytes(key.as_os_str().as_encoded_bytes());
    state.text_dir.join(format!("{hash}.txt"))
}

fn job(state: &AppState, dir: &Path, record: &SnapshotRecord) -> Option<Job> {
    Some(Job {
        id: record.id.clone(),
        source: trash::checked_file(dir, &record.file_name).ok()?,
        cache: cache_path(state, dir, &record.id),
    })
}

fn signature(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let nanos = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!("{}-{nanos}", meta.len()))
}

fn read_cache(path: &Path, stamp: &str) -> Option<String> {
    let data = fs::read_to_string(path).ok()?;
    let (saved, text) = data.split_once('\n')?;
    (saved == stamp).then(|| text.to_owned())
}

static ENGINE: Mutex<()> = Mutex::new(());

fn worker(app: AppHandle) {
    let state = app.state::<AppState>();
    let mut last_event = std::time::Instant::now();
    loop {
        let job = {
            let mut index = state.text_index.lock();
            let Some(job) = index.queue.pop_front() else {
                index.running = false;
                index.active = None;
                drop(index);
                let _ = app.emit("text-index-changed", ());
                return;
            };
            index.active = Some(job.id.clone());
            job
        };
        let Some(stamp) = signature(&job.source) else {
            continue;
        };
        let cached = read_cache(&job.cache, &stamp);
        let fresh = cached.is_none();
        let text = match cached {
            Some(text) => text,
            None => {
                let _engine = ENGINE.lock();
                let Ok(text) = os::recognize_text(&job.source) else {
                    continue;
                };
                text
            }
        };
        {
            let mut index = state.text_index.lock();
            // Deletion, replacement, disabling indexing or changing directories
            // invalidates in-flight work even after the OS has begun recognition.
            if index.active.as_ref() != Some(&job.id)
                || signature(&job.source).as_ref() != Some(&stamp)
            {
                continue;
            }
            if fresh {
                let payload = format!("{stamp}\n{text}");
                if let Err(error) = write_cache_atomic(&job.cache, payload.as_bytes()) {
                    eprintln!("snapshot: text cache: {error}");
                }
            }
            index.words.insert(job.id, text.to_lowercase());
        }
        if last_event.elapsed() > Duration::from_secs(2) {
            let _ = app.emit("text-index-changed", ());
            last_event = std::time::Instant::now();
        }
        if fresh {
            thread::sleep(Duration::from_millis(160));
        }
    }
}

fn start(app: &AppHandle, index: &mut Index) {
    if index.running || index.queue.is_empty() {
        return;
    }
    index.running = true;
    let handle = app.clone();
    thread::spawn(move || worker(handle));
}

pub(crate) fn reset(app: &AppHandle, state: &AppState) -> Result<(), String> {
    let enabled = state.settings.lock().index_text;
    let dir = snapshots::history_dir(state);
    let _guard = state.snapshot_index_lock.lock();
    let mut index = state.text_index.lock();
    index.active = None;
    index.queue.clear();
    index.words.clear();
    index.directory = None;
    if !enabled {
        drop(_guard);
        library::cache_files(&state.text_dir, "txt", true)?;
    } else if os::text_recognition_available() {
        index.directory = Some(dir.clone());
        index.queue.extend(
            snapshots::read_snapshot_index(&dir.join("index.json"))
                .iter()
                .filter_map(|record| job(state, &dir, record)),
        );
        start(app, &mut index);
    }
    drop(index);
    let _ = app.emit("text-index-changed", ());
    Ok(())
}

pub(crate) fn add(app: &AppHandle, state: &AppState, dir: &Path, record: &SnapshotRecord) {
    let mut index = state.text_index.lock();
    if index.directory.as_deref() != Some(dir) {
        return;
    }
    if let Some(job) = job(state, dir, record) {
        index.queue.push_front(job);
        start(app, &mut index);
    }
}

pub(crate) fn forget(state: &AppState, dir: &Path, id: &str) {
    let mut index = state.text_index.lock();
    if index.directory.as_deref() == Some(dir) {
        if index.active.as_deref() == Some(id) {
            index.active = None;
        }
        index.words.remove(id);
        index.queue.retain(|job| job.id != id);
    }
    let path = cache_path(state, dir, id);
    if let Err(error) = fs::remove_file(path) {
        if error.kind() != std::io::ErrorKind::NotFound {
            eprintln!("snapshot: text cache: {error}");
        }
    }
}

fn text_matches_query(text: &str, query: &str) -> bool {
    let mut parts = query.split_whitespace();
    let Some(first) = parts.next() else {
        return false;
    };
    text.contains(first) && parts.all(|part| text.contains(part))
}

#[tauri::command]
pub(crate) async fn search_image_text(
    app: AppHandle,
    query: String,
) -> Result<Vec<String>, String> {
    on_worker(app, move |_, state| {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let matches = state
            .text_index
            .lock()
            .words
            .iter()
            .filter(|(_, text)| text_matches_query(text, &query))
            .map(|(id, _)| id.clone())
            .collect();
        Ok(matches)
    })
    .await
}

#[tauri::command]
pub(crate) async fn copy_image_text(app: AppHandle, id: String) -> Result<(), String> {
    on_worker(app, move |_, state| {
        let dir = snapshots::history_dir(state);
        let record = snapshots::find_record(state, &id)?;
        let job = job(state, &dir, &record).ok_or("找不到这条快照")?;
        let stamp = signature(&job.source).ok_or("快照文件已被移动或删除")?;
        let text = if let Some(text) = read_cache(&job.cache, &stamp) {
            text
        } else {
            let _engine = ENGINE.lock();
            os::recognize_text(&job.source)?
        };
        if text.trim().is_empty() {
            return Err("未识别到文字".into());
        }
        if signature(&job.source).as_ref() != Some(&stamp) {
            return Err("快照文件已被移动或删除".into());
        }
        clipboard::copy_text(text.trim().to_owned())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_text_requires_matching_source_version() {
        let path = std::env::temp_dir().join(format!(
            "snapshot-ocr-{}-{}.txt",
            std::process::id(),
            now_millis()
        ));
        write_cache_atomic(&path, "1-2\n你好\nworld".as_bytes()).unwrap();
        assert_eq!(read_cache(&path, "1-2").as_deref(), Some("你好\nworld"));
        assert_eq!(read_cache(&path, "1-3"), None);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn multiline_ocr_text_matches_whitespace_separated_tokens() {
        let indexed = "报错原因\nconnection refused\nport 5432";
        assert!(text_matches_query(indexed, "connection refused"));
        assert!(text_matches_query(indexed, "报错 refused"));
        assert!(text_matches_query(indexed, "5432   报错"));
        assert!(!text_matches_query(indexed, "报错 timeout"));
        assert!(!text_matches_query(indexed, ""));
        assert!(!text_matches_query(indexed, "   "));
    }
}
