use super::*;

fn atom(kind: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
    let size = (8 + bytes.len() as u32).to_be_bytes();
    [size.as_slice(), kind, bytes].concat()
}

// Exercise the box order and track IDs without requiring a codec or screen access.
fn header(samples: u32) -> Vec<u8> {
    let track = atom(b"tkhd", &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    let handler = atom(b"hdlr", b"\0\0\0\0\0\0\0\0vide");
    let sizes = atom(b"stsz", &[&[0; 8][..], &samples.to_be_bytes()].concat());
    let times = atom(b"stts", &[&[0; 4][..], &samples.to_be_bytes()].concat());
    let table = atom(b"stbl", &[sizes, times].concat());
    let media = atom(b"mdia", &[handler, atom(b"minf", &table)].concat());
    let movie = atom(b"moov", &atom(b"trak", &[track, media].concat()));
    [atom(b"ftyp", b"mp42"), movie].concat()
}

fn fragment(track: u8) -> Vec<u8> {
    let tfhd = atom(b"tfhd", &[0, 0, 0, 0, 0, 0, 0, track]);
    let run = atom(b"trun", &[0, 0, 0, 0, 0, 0, 0, 1]);
    atom(b"moof", &atom(b"traf", &[tfhd, run].concat()))
}

struct SessionFiles {
    root: PathBuf,
    index: PathBuf,
    clip: Clip,
    receipt: PathBuf,
}

impl SessionFiles {
    fn new(bytes: &[u8]) -> Self {
        let root = staging_output(&std::env::temp_dir())
            .unwrap()
            .parent()
            .unwrap()
            .to_owned();
        let index = root.join("history.json");
        let clip = Clip {
            target: "Editor".into(),
            app_id: None,
            started_at: now_millis(),
            output: staging_output(&root).unwrap(),
        };
        clip.track(&index).unwrap();
        let receipt = clip.receipt(&index);
        fs::write(&clip.output, bytes).unwrap();
        Self {
            root,
            index,
            clip,
            receipt,
        }
    }

    fn saved(&self) -> (PathBuf, RecordingRecord) {
        let meta = read_recording_meta(&self.index);
        assert_eq!(meta.len(), 1);
        let StoredRecordingMeta::Managed { path, record, .. } = &meta[&self.clip.id()] else {
            panic!("Missing managed recording")
        };
        assert_eq!(record.size_bytes, fs::metadata(path).unwrap().len());
        (path.clone(), record.clone())
    }
}

impl Drop for SessionFiles {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn complete_recordings_publish_once_and_clean_up() {
    for video in [
        [header(1), atom(b"mdat", b"frame")].concat(),
        [header(0), fragment(1), atom(b"mdat", b"frame")].concat(),
        [
            header(1),
            atom(b"mdat", b"frame"),
            atom(b"mdat", b"next"),
            fragment(1),
        ]
        .concat(),
    ] {
        let files = SessionFiles::new(&video);
        files.clip.finish(&files.index, None).unwrap();
        let (path, record) = files.saved();
        assert_eq!(fs::read(&path).unwrap(), video);
        assert_eq!(record.app_name, "Editor");
        assert!(!files.clip.output.exists());
        assert!(!files.receipt.exists());
        // A crash after indexing but before the receipt removal must not duplicate a clip.
        files.clip.track(&files.index).unwrap();
        recover(&files.index, &files.receipt).unwrap();
        assert_eq!(files.saved().0, path);
        assert!(!files.receipt.exists());
    }
}

#[test]
fn restart_recovers_only_completed_fragments_without_modifying_the_source() {
    let complete = [header(0), fragment(1), atom(b"mdat", b"frame")].concat();
    for tail in [
        [fragment(1), b"\0\0\0\x20mdatpartial".to_vec()].concat(),
        [fragment(1), b"\0\0\0\0mdatpartial".to_vec()].concat(),
        atom(b"moof", b"bad"),
        atom(b"mdat", b"no index yet"),
    ] {
        let original = [complete.clone(), tail].concat();
        let f = SessionFiles::new(&original);
        let message = recover(&f.index, &f.receipt).unwrap_err();
        let (path, record) = f.saved();
        assert_ne!(record.app_name, f.clip.target);
        assert!(message.contains(&path.display().to_string()));
        assert!(message.contains(&f.clip.output.display().to_string()));
        assert_eq!(fs::read(path).unwrap(), complete);
        assert_eq!(fs::read(&f.clip.output).unwrap(), original);
        assert!(!f.receipt.exists());
    }
}

#[test]
fn empty_or_audio_only_recordings_are_never_reported_as_success() {
    for bytes in [
        vec![],
        b"mp4".to_vec(),
        header(0),
        [header(0), fragment(2), atom(b"mdat", b"audio")].concat(),
    ] {
        let f = SessionFiles::new(&bytes);
        let message = f
            .clip
            .finish(&f.index, Some("stream lost".into()))
            .unwrap_err();
        assert!(message.contains("stream lost"));
        if bytes.is_empty() {
            assert!(!f.clip.output.exists());
        } else {
            assert!(message.contains(&f.clip.output.display().to_string()));
            assert_eq!(fs::read(&f.clip.output).unwrap(), bytes);
        }
        assert!(!f.index.exists());
    }
}

#[test]
fn corrupt_history_keeps_published_video_and_original_registry() {
    let video = [header(1), atom(b"mdat", b"frame")].concat();
    let f = SessionFiles::new(&video);
    fs::write(&f.index, b"invalid").unwrap();
    let message = f.clip.finish(&f.index, None).unwrap_err();
    assert_eq!(fs::read(&f.index).unwrap(), b"invalid");
    let published = fs::read_dir(&f.root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|path| path.extension() == Some(OsStr::new("mp4")))
        .unwrap();
    assert!(message.contains(&published.display().to_string()));
    assert_eq!(fs::read(published).unwrap(), video);
    assert!(!f.receipt.exists());
}

#[test]
fn failed_copy_never_truncates_the_only_recording() {
    let f = SessionFiles::new(b"only bytes");
    assert_eq!(
        copy_prefix(&f.clip.output, 1000).unwrap_err().kind(),
        io::ErrorKind::UnexpectedEof
    );
    assert_eq!(fs::read(&f.clip.output).unwrap(), b"only bytes");
    assert_eq!(
        fs::read_dir(f.clip.output.parent().unwrap())
            .unwrap()
            .count(),
        1
    );
}

#[cfg(unix)]
#[test]
fn recovery_never_publishes_a_replaced_symlink() {
    let f = SessionFiles::new(b"");
    let other = f.root.join("private");
    fs::write(&other, [header(1), atom(b"mdat", b"frame")].concat()).unwrap();
    fs::remove_file(&f.clip.output).unwrap();
    std::os::unix::fs::symlink(&other, &f.clip.output).unwrap();
    assert!(recover(&f.index, &f.receipt).is_err());
    assert!(!f.index.exists());
    assert!(other.exists());
}

/// Optional end-to-end check with a real muxer and decoder, without desktop or mic access.
#[test]
#[ignore = "requires FFmpeg with libx264 and AAC"]
fn recover_real_fragmented_mp4() {
    use std::process::Command;

    let f = SessionFiles::new(&[]);
    fs::remove_file(&f.clip.output).unwrap();
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-n",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440",
            "-t",
            "8",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "23",
            "-c:a",
            "aac",
            "-g",
            "60",
            "-movflags",
            "+frag_keyframe+delay_moov+default_base_moof",
            "-flush_packets",
            "1",
        ])
        .arg(&f.clip.output)
        .status()
        .unwrap();
    assert!(status.success());
    let bytes = fs::read(&f.clip.output).unwrap();
    // Simulate a write stopping inside a fragment.
    let interrupted = &bytes[..bytes.len() * 2 / 3];
    fs::write(&f.clip.output, interrupted).unwrap();
    recover(&f.index, &f.receipt).unwrap_err();
    let (path, _) = f.saved();
    assert_eq!(fs::read(&f.clip.output).unwrap(), interrupted);
    assert!(Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-map", "0:a:0", "-f", "null", "-"])
        .status()
        .unwrap()
        .success());
}
