use serde::{de::DeserializeOwned, de::IgnoredAny, Serialize};
use std::{
    fs,
    io::{self, BufReader, BufWriter, Seek, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub(crate) fn hash_bytes(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) enum Durability {
    Persistent,
    Cache,
}

pub(crate) fn replace_file(
    path: &Path,
    durability: Durability,
    write: impl FnOnce(&mut BufWriter<fs::File>) -> io::Result<()>,
) -> io::Result<()> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "数据文件路径缺少文件名"))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let (temporary, file) = loop {
        let mut name = file_name.to_os_string();
        name.push(format!(
            ".{}.{}.tmp",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let candidate = path.with_file_name(name);
        match fs::File::create_new(&candidate) {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        let mut writer = BufWriter::new(file);
        write(&mut writer)?;
        writer.flush()?;
        if matches!(durability, Durability::Persistent) {
            writer.get_ref().sync_all()?;
        }
        drop(writer);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

pub(crate) fn write_cache_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    replace_file(path, Durability::Cache, |out| out.write_all(bytes)).map_err(|e| e.to_string())
}

pub(crate) fn json_backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bak");
    path.with_file_name(name)
}

fn preserve_valid_backup(path: &Path) {
    let Ok(mut previous) = fs::File::open(path) else {
        return;
    };
    if serde_json::from_reader::<_, IgnoredAny>(BufReader::new(&previous)).is_err() {
        return;
    }
    // Keeping the same open file ties the backup bytes to the version we validated.
    let result = replace_file(&json_backup_path(path), Durability::Persistent, |out| {
        previous.rewind()?;
        io::copy(&mut previous, out)?;
        Ok(())
    });
    if let Err(error) = result {
        eprintln!(
            "snapshot: could not preserve backup for {}: {error}",
            path.display()
        );
    }
}

pub(crate) fn write_json_atomic<T: Serialize + ?Sized>(
    path: &Path,
    value: &T,
) -> Result<(), String> {
    replace_file(path, Durability::Persistent, |out| {
        serde_json::to_writer_pretty(out, value)?;
        preserve_valid_backup(path);
        Ok(())
    })
    .map_err(|e| e.to_string())
}

#[cfg(not(feature = "lite"))]
fn replace_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    replace_file(path, Durability::Persistent, |out| {
        serde_json::to_writer_pretty(out, value)?;
        Ok(())
    })
    .map_err(|e| e.to_string())
}

/// The clipboard backup must include newly indexed images. Commit the primary
/// first so a failed append never leaves a backup pointing to rolled-back files.
#[cfg(not(feature = "lite"))]
pub(crate) fn write_appended_json<T: Serialize + ?Sized>(
    path: &Path,
    value: &T,
) -> Result<(), String> {
    replace_json(path, value)?;
    preserve_valid_backup(path);
    Ok(())
}

/// A delete must not succeed while a recoverable copy still contains the deleted records.
/// Write the reduced backup first. A failed primary write leaves the active file untouched.
#[cfg(not(feature = "lite"))]
pub(crate) fn write_pruned_json<T: Serialize + ?Sized>(
    path: &Path,
    value: &T,
) -> Result<(), String> {
    replace_json(&json_backup_path(path), value)?;
    replace_json(path, value)
}

pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_reader(BufReader::new(fs::File::open(path).ok()?)).ok()
}

pub(crate) fn read_json_backup<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let backup = json_backup_path(path);
    let value = read_json(&backup)?;
    eprintln!(
        "snapshot: recovered {} from {}",
        path.display(),
        backup.display()
    );
    Some(value)
}

pub(crate) fn read_json_with_backup<T: DeserializeOwned>(path: &Path) -> Option<T> {
    read_json(path).or_else(|| read_json_backup(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let root = std::env::temp_dir().join(format!(
                "snapshot-storage-{}-{}-{}",
                std::process::id(),
                crate::now_millis(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn failed_partial_write_keeps_destination_and_leaves_no_temporary_file() {
        let dir = TestDir::new();
        let path = dir.0.join("data");
        fs::write(&path, b"original").unwrap();
        for durability in [Durability::Cache, Durability::Persistent] {
            let error = replace_file(&path, durability, |out| {
                out.write_all(&[42; 32 * 1024])?;
                Err(io::Error::other("injected write failure"))
            });
            assert!(error.is_err());
            assert_eq!(fs::read(&path).unwrap(), b"original");
            assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
        }
    }

    #[test]
    fn backup_keeps_exact_valid_bytes_and_skips_invalid_trailing_input() {
        let dir = TestDir::new();
        let path = dir.0.join("index.json");
        let old = b" [ 1, 2, 3 ] \n";
        fs::write(&path, old).unwrap();
        write_json_atomic(&path, &[4]).unwrap();
        fs::write(&path, b"[9] trailing").unwrap();
        write_json_atomic(&path, &[5]).unwrap();
        assert_eq!(fs::read(json_backup_path(&path)).unwrap(), old);
        assert_eq!(read_json_with_backup::<Vec<u32>>(&path).unwrap(), [5]);
        fs::remove_file(&path).unwrap();
        assert_eq!(read_json_with_backup::<Vec<u32>>(&path).unwrap(), [1, 2, 3]);
    }
}
