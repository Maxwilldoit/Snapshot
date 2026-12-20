//! Only rebuild a missing or unreadable index. An intact empty list is authoritative.
use super::*;
use std::io;

enum Index {
    Missing,
    Damaged,
    Valid(Vec<SnapshotRecord>),
}

fn read(path: &Path) -> io::Result<Index> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Index::Missing),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice::<Vec<SnapshotRecord>>(&bytes) {
        Ok(records) => Ok(Index::Valid(records)),
        Err(_) => Ok(Index::Damaged),
    }
}

fn original(file_name: &str) -> Option<(&str, u64, ImageFormat)> {
    let (id, ext) = file_name.rsplit_once('.')?;
    let format = match ext {
        "png" => ImageFormat::Png,
        "jpg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        _ => return None,
    };
    let (time, sequence) = id.strip_prefix("snap-")?.split_once('-')?;
    if time.len() != 13
        || !time
            .bytes()
            .chain(sequence.bytes())
            .all(|c| c.is_ascii_digit())
    {
        return None;
    }
    sequence.parse::<u64>().ok()?;
    Some((id, time.parse().ok()?, format))
}

fn rebuild(
    dir: &Path,
    backup: Vec<SnapshotRecord>,
    pending: Option<&str>,
) -> io::Result<Vec<SnapshotRecord>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut known: HashMap<_, _> = backup
        .into_iter()
        .map(|r| (r.file_name.clone(), r))
        .collect();
    let mut records = HashMap::new();
    for entry in entries {
        let entry = entry?;
        let Ok(file_name) = entry.file_name().into_string() else {
            continue;
        };
        // The capture being committed is added by the caller, with its real app metadata.
        if pending == Some(&file_name) || !entry.file_type()?.is_file() {
            continue;
        }
        if let Some(record) = known.remove(&file_name) {
            records.insert(record.id.clone(), record);
            continue;
        }
        let Some((id, created_at, format)) = original(&file_name) else {
            continue;
        };
        let reader = image::ImageReader::open(entry.path())?.with_guessed_format()?;
        if reader.format() != Some(format) {
            continue;
        }
        let image = match reader.decode() {
            Ok(image) => image,
            Err(image::ImageError::IoError(e)) if e.kind() != io::ErrorKind::UnexpectedEof => {
                return Err(e)
            }
            Err(_) => continue,
        };
        let size_bytes = entry.metadata()?.len();
        records
            .entry(id.to_owned())
            .or_insert_with_key(|key| SnapshotRecord {
                id: key.clone(),
                file_name,
                created_at,
                width: image.width(),
                height: image.height(),
                size_bytes,
                app_name: ui_text("已恢复的截图", "Recovered screenshot").into(),
                favorite: false,
                pinned: false,
                app_id: None,
            });
    }
    let mut records: Vec<_> = records.into_values().collect();
    records.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    Ok(records)
}

fn preserve(path: &Path) -> io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".damaged-{}", now_millis()));
    trash::copy_new(path, &path.with_file_name(name))
}

fn load_or_repair(path: &Path, pending: Option<&str>) -> io::Result<Vec<SnapshotRecord>> {
    let primary = read(path)?;
    if let Index::Valid(records) = primary {
        return Ok(records);
    }
    let backup_path = json_backup_path(path);
    let backup = read(&backup_path)?;
    let fresh = matches!(primary, Index::Missing) && matches!(backup, Index::Missing);
    let replace_backup = !matches!(backup, Index::Valid(_));
    let previous = match backup {
        Index::Valid(records) => records,
        Index::Missing => Vec::new(),
        Index::Damaged => {
            preserve(&backup_path)?;
            Vec::new()
        }
    };
    let records = rebuild(path.parent().unwrap_or(Path::new(".")), previous, pending)?;
    if fresh && records.is_empty() {
        return Ok(records);
    }
    if matches!(primary, Index::Damaged) {
        preserve(path)?;
    }
    // A syntactically valid but wrong-shaped JSON document must never replace a good backup.
    let save = |target: &Path| {
        storage::replace_file(target, storage::Durability::Persistent, |out| {
            serde_json::to_writer_pretty(out, &records)?;
            Ok(())
        })
    };
    if replace_backup {
        save(&backup_path)?;
    }
    save(path)?;
    Ok(records)
}

pub(super) fn load(path: &Path, pending: Option<&str>) -> Result<Vec<SnapshotRecord>, String> {
    load_or_repair(path, pending).map_err(|error| {
        format!(
            "{} ({}) — {error}",
            ui_text(
                "无法读取或恢复截图历史",
                "Could not read or restore screenshot history"
            ),
            path.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "snapshot-repair-{}-{label}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir(&root).unwrap();
        root
    }

    fn capture(dir: &Path, seq: u64, ext: &str) -> SnapshotRecord {
        let created_at = 1_797_000_000_000 + seq;
        let id = format!("snap-{created_at}-{seq}");
        let file_name = format!("{id}.{ext}");
        let path = dir.join(&file_name);
        write_image(&RgbaImage::new(8, 4), &path, snapshot_format_parts(ext).0).unwrap();
        SnapshotRecord {
            id,
            file_name,
            created_at,
            width: 8,
            height: 4,
            size_bytes: path.metadata().unwrap().len(),
            app_name: "Example".into(),
            app_id: Some("app".into()),
            favorite: true,
            pinned: true,
        }
    }

    #[test]
    fn repairs_before_inserting_without_losing_recent_files_or_overwriting_good_backup() {
        for (case, primary, break_backup) in [
            ("truncated", Some("{"), false),
            ("wrong-schema", Some("{}"), false),
            ("both", Some("garbage"), true),
            ("missing", None, false),
            ("no-index", None, true),
        ] {
            let dir = directory(case);
            let index = dir.join("index.json");
            let backup = json_backup_path(&index);
            let first = capture(&dir, 1, "png");
            let second = capture(&dir, 2, "webp");
            write_snapshot_index(&index, std::slice::from_ref(&first)).unwrap();
            write_snapshot_index(&index, &[second.clone(), first.clone()]).unwrap();
            if let Some(bytes) = primary {
                fs::write(&index, bytes).unwrap();
                if break_backup {
                    fs::write(&backup, b"bad backup").unwrap();
                }
            } else {
                fs::remove_file(&index).unwrap();
                if break_backup {
                    fs::remove_file(&backup).unwrap();
                }
            }
            let prior = fs::read(&backup).ok();
            let third = capture(&dir, 3, "jpg");
            let mut records = read_index(&index, Some(&third.file_name)).unwrap();
            assert_eq!(records.len(), 2, "{case}");
            assert_eq!(records[0].id, second.id);
            assert_eq!(
                (records[0].width, records[0].height, records[0].size_bytes),
                (8, 4, second.size_bytes)
            );
            assert_eq!(records[1].id, first.id);
            assert_eq!(records[1].favorite && records[1].pinned, !break_backup);
            assert_eq!(records[1].app_id.is_some(), !break_backup);
            if break_backup {
                let repaired: Vec<SnapshotRecord> =
                    serde_json::from_slice(&fs::read(&backup).unwrap()).unwrap();
                assert_eq!(repaired.len(), 2);
                if let Some(bytes) = prior {
                    assert!(fs::read_dir(&dir).unwrap().flatten().any(|entry| {
                        entry
                            .file_name()
                            .to_string_lossy()
                            .starts_with("index.json.bak.damaged-")
                            && fs::read(entry.path()).unwrap() == bytes
                    }));
                }
            } else {
                assert_eq!(fs::read(&backup).ok(), prior);
            }
            if let Some(bytes) = primary {
                assert!(fs::read_dir(&dir).unwrap().flatten().any(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with("index.json.damaged-")
                        && fs::read(e.path()).unwrap() == bytes.as_bytes()
                }));
            }
            records.insert(0, third.clone());
            write_snapshot_index(&index, &records).unwrap();
            let persisted =
                serde_json::from_slice::<Vec<SnapshotRecord>>(&fs::read(&index).unwrap()).unwrap();
            assert_eq!(
                persisted.iter().map(|r| &r.id).collect::<Vec<_>>(),
                [&third.id, &second.id, &first.id]
            );
            assert_eq!(read_snapshot_index(&index).unwrap().len(), 3);
            assert_eq!(read_snapshot_index(&backup).unwrap().len(), 2);
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn skips_removed_unrelated_invalid_and_linked_images_and_respects_an_empty_index() {
        let dir = directory("eligible");
        let path = dir.join("index.json");
        let removed = capture(&dir, 2, "jpg");
        write_snapshot_index(&path, std::slice::from_ref(&removed)).unwrap();
        fs::remove_file(dir.join(&removed.file_name)).unwrap();
        write_snapshot_index(&path, &[]).unwrap();
        let active = capture(&dir, 3, "jpg");
        assert!(read_snapshot_index(&path).unwrap().is_empty());
        fs::copy(dir.join(&active.file_name), dir.join("photo.jpg")).unwrap();
        fs::copy(
            dir.join(&active.file_name),
            dir.join("snap-1797000000004-4.png"),
        )
        .unwrap();
        fs::copy(
            dir.join(&active.file_name),
            dir.join("snap-1797000000004-other.jpg"),
        )
        .unwrap();
        fs::write(dir.join("snap-1797000000005-5.png"), b"broken").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            dir.join(&active.file_name),
            dir.join("snap-1797000000006-6.jpg"),
        )
        .unwrap();
        fs::write(&path, b"{").unwrap();
        let records = read_snapshot_index(&path).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].id, active.id);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn io_errors_do_not_reset_history_or_modify_the_corrupt_primary() {
        let dir = directory("io");
        let path = dir.join("index.json");
        fs::create_dir(&path).unwrap();
        assert!(read_snapshot_index(&path).is_err());
        fs::remove_dir(&path).unwrap();
        fs::write(&path, b"{").unwrap();
        fs::create_dir(json_backup_path(&path)).unwrap();
        assert!(read_snapshot_index(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn bulk_selection_preserves_history_order_and_ignores_unknown_and_duplicate_ids() {
        let dir = directory("batch");
        let a = capture(&dir, 1, "png");
        let b = capture(&dir, 2, "png");
        let c = capture(&dir, 3, "png");
        let (removed, kept) = partition_snapshots(
            vec![c.clone(), b.clone(), a.clone()],
            &[a.id.clone(), "missing".into(), a.id.clone(), c.id.clone()],
        );
        assert_eq!(
            removed.iter().map(|r| &r.id).collect::<Vec<_>>(),
            [&c.id, &a.id]
        );
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].id, b.id);
        fs::remove_dir_all(&dir).unwrap();
    }
}
