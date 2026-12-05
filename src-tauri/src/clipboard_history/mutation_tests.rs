use super::*;
use std::sync::atomic::AtomicUsize;

struct Fixture {
    root: PathBuf,
    history: ClipboardHistory,
}

impl Fixture {
    fn new(count: usize, text_bytes: usize) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "snapshot-clipboard-mutations-{}-{}-{}",
            std::process::id(),
            now_millis(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let mut history = ClipboardHistory::load(root.join("index.json"), root.join("images"));
        history.entries = (0..count)
            .map(|id| ClipboardHistoryEntry {
                id: id.to_string(),
                created_at: id as u64,
                kind: "text".into(),
                text: "x".repeat(text_bytes),
                width: 0,
                height: 0,
                hash: format!("hash-{id}"),
            })
            .collect();
        Self { root, history }
    }

    fn image(&mut self, index: usize) {
        let entry = &mut self.history.entries[index];
        entry.kind = "image".into();
        entry.text.clear();
        fs::create_dir_all(&self.history.dir).unwrap();
        fs::write(self.history.dir.join(format!("{}.png", entry.id)), b"png").unwrap();
        fs::write(thumb_path(&self.history.dir, &entry.id), b"thumb").unwrap();
    }

    fn images(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&self.history.dir)
            .unwrap()
            .map(|item| item.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn assert_disk_matches(&self) {
        let loaded = ClipboardHistory::load(self.history.path.clone(), self.history.dir.clone());
        assert_eq!(
            serde_json::to_value(&loaded.entries).unwrap(),
            serde_json::to_value(&self.history.entries).unwrap()
        );
    }

    fn block_write(&mut self) {
        self.history.path = self.root.join("index-is-a-directory");
        fs::create_dir(&self.history.path).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn push_over_cap() {
    let mut f = Fixture::new(MAX_ENTRIES + 3, 5);
    f.image(4);
    f.image(MAX_ENTRIES - 1);
    f.image(MAX_ENTRIES + 2);
    write_json_atomic(&f.history.path, &f.history.entries).unwrap();
    f.history = ClipboardHistory::load(f.history.path.clone(), f.history.dir.clone());
    let added = f
        .history
        .push("text", "new".into(), 0, 0, "new".into(), None)
        .unwrap();
    assert_eq!(f.history.entries[0].id, added.id);
    assert_eq!(f.history.entries.len(), MAX_ENTRIES);
    for (index, entry) in f.history.entries[1..].iter().enumerate() {
        assert_eq!(entry.id, index.to_string());
    }
    assert_eq!(f.images(), ["4.png", "4.thumb.jpg"]);
    f.assert_disk_matches();
}

#[test]
fn remove_mixed() {
    let mut f = Fixture::new(6, 3);
    f.image(1);
    f.image(2);
    f.image(5);
    f.history
        .remove(&[
            "1".into(),
            "3".into(),
            "1".into(),
            "missing".into(),
            "5".into(),
        ])
        .unwrap();
    assert!(f
        .history
        .entries
        .iter()
        .map(|entry| entry.id.as_str())
        .eq(["0", "2", "4"]));
    assert_eq!(f.images(), ["2.png", "2.thumb.jpg"]);
    f.assert_disk_matches();
}

#[test]
fn push_io_failure() {
    let mut f = Fixture::new(MAX_ENTRIES + 2, 4);
    f.image(0);
    f.image(MAX_ENTRIES);
    let before = serde_json::to_value(&f.history.entries).unwrap();
    let files = f.images();
    f.block_write();
    assert!(f
        .history
        .push(
            "image",
            String::new(),
            1,
            1,
            "new".into(),
            Some((b"new png", Some(b"new thumb")))
        )
        .is_err());
    assert_eq!(serde_json::to_value(&f.history.entries).unwrap(), before);
    assert_eq!(f.images(), files);
}

#[test]
fn remove_io_failure() {
    let mut f = Fixture::new(6, 3);
    f.image(1);
    f.image(4);
    let before = serde_json::to_value(&f.history.entries).unwrap();
    let files = f.images();
    f.block_write();
    assert!(f.history.remove(&["4".into(), "1".into()]).is_err());
    assert_eq!(serde_json::to_value(&f.history.entries).unwrap(), before);
    assert_eq!(f.images(), files);
}

#[test]
fn noop() {
    let mut f = Fixture::new(4, 4);
    f.block_write();
    let before = serde_json::to_value(&f.history.entries).unwrap();
    f.history.remove(&[]).unwrap();
    f.history
        .remove(&["absent".into(), "also absent".into()])
        .unwrap();
    assert_eq!(serde_json::to_value(&f.history.entries).unwrap(), before);
}

#[test]
fn push_allocations() {
    let mut f = Fixture::new(MAX_ENTRIES, 64 * 1024);
    let addresses: Vec<_> = f.history.entries.iter().map(|e| e.text.as_ptr()).collect();
    f.history
        .push("text", "new".into(), 0, 0, "new".into(), None)
        .unwrap();
    assert_eq!(f.history.entries.len(), MAX_ENTRIES);
    assert!(f.history.entries[1..]
        .iter()
        .map(|e| e.text.as_ptr())
        .eq(addresses[..MAX_ENTRIES - 1].iter().copied()));
}

#[test]
fn remove_allocations() {
    let mut f = Fixture::new(MAX_ENTRIES, 64 * 1024);
    let kept: Vec<_> = f
        .history
        .entries
        .iter()
        .step_by(2)
        .map(|e| e.text.as_ptr())
        .collect();
    let ids: Vec<_> = f
        .history
        .entries
        .iter()
        .skip(1)
        .step_by(2)
        .map(|e| e.id.clone())
        .collect();
    f.history.remove(&ids).unwrap();
    assert!(f.history.entries.iter().map(|e| e.text.as_ptr()).eq(kept));
}
