//! Persistent flags follow the media record into the Trash. Space accounting
//! only visits the cache and Trash when explicitly requested.
use super::*;

#[tauri::command]
pub(crate) async fn set_media_flags(
    app: AppHandle,
    kind: String,
    id: String,
    favorite: bool,
    pinned: bool,
) -> Result<(), String> {
    on_worker(app, move |app, state| {
        match kind.as_str() {
            "snapshot" => {
                let index = snapshots::snapshot_index_path(state);
                let _guard = state.snapshot_index_lock.lock();
                let mut records = snapshots::read_snapshot_index(&index)?;
                let record = records
                    .iter_mut()
                    .find(|r| r.id == id)
                    .ok_or("找不到这条快照")?;
                record.favorite = favorite;
                record.pinned = pinned;
                snapshots::write_snapshot_index(&index, &records)?;
                let _ = app.emit("snapshots-changed", ());
            }
            "recording" => {
                recording::set_flags(state, &id, favorite, pinned)?;
                let _ = app.emit("recordings-changed", ());
            }
            _ => return Err("记录不存在".into()),
        }
        Ok(())
    })
    .await
}

pub(crate) fn cache_files(path: &Path, extension: &str, remove: bool) -> Result<u64, String> {
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e.to_string()),
    };
    let mut bytes = 0;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().is_ok_and(|t| t.is_file())
            || entry.path().extension() != Some(OsStr::new(extension))
        {
            continue;
        }
        if remove {
            match fs::remove_file(entry.path()) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        } else {
            match entry.metadata() {
                Ok(meta) => bytes += meta.len(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        }
    }
    Ok(bytes)
}

#[tauri::command]
pub(crate) async fn history_storage(app: AppHandle) -> Result<Value, String> {
    on_worker(app, |_, state| {
        let trash_bytes: u64 = trash::list(&state.trash_dir)?
            .iter()
            .map(|e| match &e.media {
                trash::TrashMedia::Recording(r) => r.size_bytes,
                trash::TrashMedia::Snapshot(r) => r.size_bytes,
            })
            .sum();
        Ok(
            json!({"trash":trash_bytes,"thumbnails":cache_files(&state.thumbs_dir,"jpg",false)?,
                 "ocr":cache_files(&state.text_dir,"txt",false)?}),
        )
    })
    .await
}

#[tauri::command]
pub(crate) async fn clear_thumbnails(app: AppHandle) -> Result<(), String> {
    on_worker(app, |_, state| {
        cache_files(&state.thumbs_dir, "jpg", true).map(drop)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clearing_thumbnails_leaves_other_files_untouched() {
        let dir = std::env::temp_dir().join(format!(
            "snapshot-thumbs-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.jpg"), b"123").unwrap();
        fs::write(dir.join("user.png"), b"12345").unwrap();
        assert_eq!(cache_files(&dir, "jpg", false).unwrap(), 3);
        cache_files(&dir, "jpg", true).unwrap();
        assert_eq!(fs::read(dir.join("user.png")).unwrap(), b"12345");
        assert_eq!(cache_files(&dir, "jpg", false).unwrap(), 0);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(cache_files(&dir, "jpg", false).unwrap(), 0);
        assert_eq!(cache_files(&dir, "jpg", true).unwrap(), 0);
    }
}
