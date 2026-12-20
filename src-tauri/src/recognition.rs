//! Committed images from the active History directory enter the serial local
//! recognition queue automatically whenever OS text recognition is available.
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
    let hash = storage::hash_bytes(key.as_os_str().as_encoded_bytes());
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
            // Deletion, replacement or changing directories invalidates
            // in-flight work even after the OS has begun recognition.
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

pub(crate) fn reset(app: &AppHandle, state: &AppState) {
    if cfg!(feature = "lite") {
        return;
    }
    let dir = snapshots::history_dir(state);
    let _guard = state.snapshot_index_lock.lock();
    let records = os::text_recognition_available()
        .then(|| snapshots::read_snapshot_index(&dir.join("index.json")));
    let mut index = state.text_index.lock();
    index.active = None;
    index.queue.clear();
    index.words.clear();
    index.directory = None;
    if let Some(records) = records {
        index.directory = Some(dir.clone());
        match records {
            Ok(records) => {
                index
                    .queue
                    .extend(records.iter().filter_map(|record| job(state, &dir, record)));
                start(app, &mut index);
            }
            // History reports the read error to the user. A committed folder preference
            // must not appear to have failed just because background OCR could not start.
            Err(error) => eprintln!("snapshot: could not queue OCR: {error}"),
        }
    }
    drop(index);
    let _ = app.emit("text-index-changed", ());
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

// Return IDs only. Short queries also have per-term matches for searches
// spanning OCR, app name and date. Longer queries keep the all-terms rule.
fn search_index(words: &HashMap<String, String>, query: &str) -> HashMap<String, Vec<String>> {
    let query = query.trim();
    if query.is_empty() {
        return HashMap::new();
    }
    let mut terms: Vec<_> = query.split_whitespace().collect();
    terms.sort_unstable();
    terms.dedup();
    let mut full = Vec::new();
    let mut matches = HashMap::new();
    if terms.len() > 8 {
        for (id, text) in words {
            if terms.iter().all(|term| text.contains(term)) {
                full.push(id.clone());
            }
        }
    } else {
        let mut groups: Vec<_> = terms
            .iter()
            .map(|term| (memchr::memmem::Finder::new(term.as_bytes()), Vec::new()))
            .collect();
        let include_terms = terms.len() > 1;
        for (id, text) in words {
            let mut all = true;
            for (finder, ids) in &mut groups {
                if finder.find(text.as_bytes()).is_none() {
                    all = false;
                } else if include_terms {
                    ids.push(id.clone());
                }
            }
            if all {
                full.push(id.clone());
            }
        }
        if include_terms {
            for (term, (_, ids)) in terms.into_iter().zip(groups) {
                matches.insert(term.to_owned(), ids);
            }
        }
    }
    matches.insert(query.to_owned(), full);
    matches
}

#[tauri::command]
pub(crate) async fn search_image_text(
    app: AppHandle,
    query: String,
) -> Result<HashMap<String, Vec<String>>, String> {
    on_worker(app, move |_, state| {
        let query = query.to_lowercase();
        Ok(search_index(&state.text_index.lock().words, &query))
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
        let words = HashMap::from([
            (
                "a".to_owned(),
                "报错原因\nconnection refused\nport 5432".to_owned(),
            ),
            ("b".to_owned(), "connection established".to_owned()),
        ]);
        let found = search_index(&words, "connection refused");
        assert_eq!(found["connection refused"], ["a"]);
        assert_eq!(found["refused"], ["a"]);
        assert_eq!(found["connection"].len(), 2);
        assert_eq!(search_index(&words, "报错 refused")["报错 refused"], ["a"]);
        assert_eq!(search_index(&words, "5432   报错")["5432   报错"], ["a"]);
        assert!(search_index(&words, "报错 timeout")["报错 timeout"].is_empty());
        assert!(search_index(&words, "   ").is_empty());
    }

    #[test]
    fn overlapping_terms_match_once_and_long_queries_bound_the_response() {
        let words = HashMap::from([("a".to_owned(), "abcdefghi".to_owned())]);
        let repeated = search_index(&words, "ab bc ab");
        assert_eq!(repeated.len(), 3);
        assert_eq!(repeated["ab"], ["a"]);
        assert_eq!(repeated["ab bc ab"], ["a"]);
        let long = "a b c d e f g h i";
        let matches = search_index(&words, long);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[long], ["a"]);
    }
}
