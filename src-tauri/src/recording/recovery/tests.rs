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
fn recovered_recording_precedes_the_trace_and_keeps_the_complete_diagnostics() {
    let video = [header(1), atom(b"mdat", b"real frames")].concat();
    let trace = format!(
        "H.264 encoder\n*** Terminating app\n{}",
        "AVAssetWriterInput appendSampleBuffer\n".repeat(200)
    );
    for english in [false, true] {
        let f = SessionFiles::new(&video);
        let detail = f
            .clip
            .finish_with_locale(&f.index, Some(trace.clone()), english)
            .unwrap_err();
        let (path, _) = f.saved();
        let brief = diagnostics::summary(&detail);
        assert_eq!(
            brief,
            if english {
                "Recovered to History. Check the recording for missing content."
            } else {
                "已将可恢复的录像加入历史，请检查完整性"
            }
        );
        assert!(detail.contains(&trace));
        assert!(detail.contains(&path.display().to_string()));
        assert_eq!(fs::read(path).unwrap(), video);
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
fn encoder_switch_publishes_both_parts_without_reencoding() {
    let first = [header(0), fragment(1), atom(b"mdat", b"gpu")].concat();
    let next = [header(1), atom(b"mdat", b"cpu")].concat();
    let f = SessionFiles::new(&first);
    fs::write(software_output(&f.clip.output), &next).unwrap();
    let notice = f
        .clip
        .finish_with_locale(&f.index, None, true)
        .unwrap()
        .unwrap();
    assert!(notice.contains("Both parts"));
    let entries = read_recording_meta(&f.index);
    let id = f.clip.id();
    assert_eq!(entries.len(), 2);
    for (key, label, expected) in [
        (id.clone(), "Editor · Part 1", &first),
        (format!("{id}-software"), "Editor · Part 2", &next),
    ] {
        let StoredRecordingMeta::Managed { path, record, .. } = &entries[&key] else {
            panic!()
        };
        assert_eq!(record.app_name, label);
        assert_eq!(&fs::read(path).unwrap(), expected);
    }
    assert!(!f.receipt.exists());
    assert!(!f.clip.output.parent().unwrap().exists());
}

#[test]
fn first_frame_rejection_only_publishes_the_software_recording() {
    let next = [header(1), atom(b"mdat", b"cpu")].concat();
    let f = SessionFiles::new(b"");
    #[cfg(unix)]
    fs::write(child::opening_path(&f.clip.output), b"").unwrap();
    fs::write(software_output(&f.clip.output), &next).unwrap();
    assert!(f.clip.finish(&f.index, None).unwrap().is_none());
    let entries = read_recording_meta(&f.index);
    assert_eq!(entries.len(), 1);
    let StoredRecordingMeta::Managed { path, record, .. } =
        &entries[&format!("{}-software", f.clip.id())]
    else {
        panic!()
    };
    assert_eq!(record.app_name, "Editor");
    assert_eq!(fs::read(path).unwrap(), next);
    assert!(!f.clip.output.parent().unwrap().exists());
}

#[test]
fn restart_after_indexing_only_the_first_part_recovers_the_continuation_once() {
    let first = [header(1), atom(b"mdat", b"hardware")].concat();
    let next = [header(0), fragment(1), atom(b"mdat", b"software")].concat();
    let f = SessionFiles::new(&first);
    let output = software_output(&f.clip.output);
    fs::write(&output, [&next[..], b"short"].concat()).unwrap();
    let mut resolved = false;
    f.clip
        .finish_part(&f.index, f.clip.id(), None, true, &mut resolved)
        .unwrap();
    assert!(resolved && f.receipt.exists());
    let published = f.saved().0;
    let message = recover_with_locale(&f.index, &f.receipt, true).unwrap_err();
    assert!(message.contains("Recovered to History"));
    let entries = read_recording_meta(&f.index);
    assert_eq!(entries.len(), 2);
    let StoredRecordingMeta::Managed { path, .. } = &entries[&format!("{}-software", f.clip.id())]
    else {
        panic!()
    };
    assert_eq!(fs::read(path).unwrap(), next);
    assert_eq!(fs::read(published).unwrap(), first);
    assert!(fs::read(output).unwrap().ends_with(b"short"));
    assert!(!f.receipt.exists());
}

#[test]
fn failed_hardware_finalization_still_reports_the_saved_part() {
    let f = SessionFiles::new(b"broken");
    let next = [header(1), atom(b"mdat", b"cpu")].concat();
    fs::write(software_output(&f.clip.output), &next).unwrap();
    let error = f.clip.finish_with_locale(&f.index, None, true).unwrap_err();
    assert!(error.contains("Saved to History: Editor · Part 2"));
    assert!(error.contains("source retained"));
    assert_eq!(fs::read(&f.clip.output).unwrap(), b"broken");
    assert_eq!(read_recording_meta(&f.index).len(), 1);
}

#[test]
fn unusable_hardware_output_does_not_hide_a_playable_continuation() {
    let f = SessionFiles::new(b"broken");
    let next = [header(1), atom(b"mdat", b"cpu")].concat();
    fs::write(software_output(&f.clip.output), &next).unwrap();
    let error = recover_with_locale(&f.index, &f.receipt, true).unwrap_err();
    assert!(error.contains("source retained") && error.contains("Recovered to History"));
    assert_eq!(fs::read(&f.clip.output).unwrap(), b"broken");
    assert_eq!(read_recording_meta(&f.index).len(), 1);
    assert!(!f.receipt.exists());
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

#[cfg(unix)]
#[test]
fn opening_rescues_a_missing_empty_or_incomplete_writer_once() {
    let frame = [header(0), fragment(1), atom(b"mdat", b"opening")].concat();
    for main in [None, Some(vec![]), Some(header(0))] {
        let f = SessionFiles::new(main.as_deref().unwrap_or_default());
        if main.is_none() {
            fs::remove_file(&f.clip.output).unwrap();
        }
        let opening = child::opening_path(&f.clip.output);
        fs::write(&opening, &frame).unwrap();
        let message = recover_with_locale(&f.index, &f.receipt, true).unwrap_err();
        assert!(message.contains("without audio"));
        let (saved, record) = f.saved();
        assert_eq!(fs::read(saved).unwrap(), frame);
        assert!(record.app_name.contains("Recovered"));
        assert!(!f.receipt.exists() && !opening.exists());
        if let Some(bytes) = main.filter(|bytes| !bytes.is_empty()) {
            assert_eq!(fs::read(&f.clip.output).unwrap(), bytes);
        } else {
            assert!(!f.clip.output.parent().unwrap().exists());
        }
    }
}

#[cfg(unix)]
#[test]
fn complete_main_fragment_wins_and_discards_the_opening() {
    let video = [header(0), fragment(1), atom(b"mdat", b"main")].concat();
    for interrupted in [false, true] {
        let f = SessionFiles::new(&video);
        let opening = child::opening_path(&f.clip.output);
        fs::write(&opening, [header(1), atom(b"mdat", b"opening")].concat()).unwrap();
        if interrupted {
            let error = recover_with_locale(&f.index, &f.receipt, true).unwrap_err();
            assert!(!error.contains("without audio"));
        } else {
            f.clip.finish(&f.index, None).unwrap();
        }
        assert_eq!(fs::read(f.saved().0).unwrap(), video);
        assert!(!f.clip.output.parent().unwrap().exists());
    }
}

#[cfg(unix)]
#[test]
fn a_short_silent_backup_cannot_hide_a_longer_repairable_first_fragment() {
    let (moof, _) = video_run(&[0x205, 4, 0, 0x02000000, 4, 4, 4, 4]);
    let data = atom(b"mdat", b"key!pic1pic2pic3");
    let input = [&header(0)[..], &moof, &data[..8 + 13]].concat();
    let f = SessionFiles::new(&input);
    let opening = child::opening_path(&f.clip.output);
    fs::write(&opening, [header(1), atom(b"mdat", b"key!")].concat()).unwrap();
    recover(&f.index, &f.receipt).unwrap_err();
    let (saved, _) = f.saved();
    assert_eq!(mp4::valid_prefix(&saved).unwrap().video_samples, 3);
    assert!(fs::read(saved).unwrap().ends_with(b"key!pic1pic2"));
    assert_eq!(fs::read(&f.clip.output).unwrap(), input);
}

#[cfg(unix)]
#[test]
fn handoff_keeps_silent_frames_beyond_a_cleanly_closed_audio_segment() {
    let video = [header(0), fragment(1), atom(b"mdat", b"first")].concat();
    let f = SessionFiles::new(&video);
    let opening = child::opening_path(&f.clip.output);
    let longer = [video.clone(), fragment(1), atom(b"mdat", b"extra")].concat();
    let next = [header(1), atom(b"mdat", b"software")].concat();
    fs::write(&opening, &longer).unwrap();
    fs::write(software_output(&f.clip.output), &next).unwrap();

    let notice = f
        .clip
        .finish_with_locale(&f.index, None, true)
        .unwrap()
        .unwrap();
    assert_eq!(fs::read(&opening).unwrap(), longer);
    assert!(notice.contains("Both parts") && notice.contains(&opening.display().to_string()));
    let entries = read_recording_meta(&f.index);
    assert_eq!(entries.len(), 2);
    for (key, expected) in [
        (f.clip.id(), video),
        (format!("{}-software", f.clip.id()), next),
    ] {
        let StoredRecordingMeta::Managed { path, .. } = &entries[&key] else {
            panic!()
        };
        assert_eq!(fs::read(path).unwrap(), expected);
    }
    assert!(!f.receipt.exists());
}

#[cfg(unix)]
#[test]
fn a_shorter_main_clip_keeps_the_extra_silent_frames_outside_history() {
    let video = [header(0), fragment(1), atom(b"mdat", b"first")].concat();
    let f = SessionFiles::new(&video);
    let opening = child::opening_path(&f.clip.output);
    let longer = [video.clone(), fragment(1), atom(b"mdat", b"second")].concat();
    fs::write(&opening, &longer).unwrap();
    let error = recover_with_locale(&f.index, &f.receipt, true).unwrap_err();
    assert!(error.contains(&opening.display().to_string()));
    assert_eq!(fs::read(f.saved().0).unwrap(), video);
    assert_eq!(fs::read(opening).unwrap(), longer);
    assert!(!f.receipt.exists());
}

#[cfg(unix)]
#[test]
fn interrupted_supplement_has_a_playable_copy_and_an_untouched_original() {
    let video = [header(0), fragment(1), atom(b"mdat", b"first")].concat();
    let f = SessionFiles::new(&video);
    let opening = child::opening_path(&f.clip.output);
    let longer = [video.clone(), fragment(1), atom(b"mdat", b"second")].concat();
    let broken = [longer.clone(), fragment(1), b"partial".to_vec()].concat();
    fs::write(&opening, &broken).unwrap();
    let error = recover_with_locale(&f.index, &f.receipt, true).unwrap_err();
    let extra = error
        .lines()
        .find(|line| line.contains("/recovered-"))
        .unwrap();
    assert_eq!(fs::read(extra).unwrap(), longer);
    assert_eq!(fs::read(f.saved().0).unwrap(), video);
    assert_eq!(fs::read(opening).unwrap(), broken);
    assert!(!f.receipt.exists());
}

#[cfg(unix)]
#[test]
fn an_empty_opening_does_not_leave_a_staging_directory() {
    let f = SessionFiles::new(b"");
    fs::write(child::opening_path(&f.clip.output), []).unwrap();
    assert!(recover(&f.index, &f.receipt).is_err());
    assert!(!f.index.exists() && !f.receipt.exists());
    assert!(!f.clip.output.parent().unwrap().exists());
}

#[cfg(unix)]
#[test]
fn never_recover_a_linked_or_audio_only_opening() {
    let f = SessionFiles::new(b"");
    let other = f.root.join("private");
    fs::write(&other, [header(1), atom(b"mdat", b"frame")].concat()).unwrap();
    std::os::unix::fs::symlink(&other, child::opening_path(&f.clip.output)).unwrap();
    assert!(recover(&f.index, &f.receipt).is_err());
    assert!(!f.index.exists() && other.exists());
    let f = SessionFiles::new(b"");
    fs::write(
        child::opening_path(&f.clip.output),
        [header(0), fragment(2), atom(b"mdat", b"audio")].concat(),
    )
    .unwrap();
    assert!(recover(&f.index, &f.receipt).is_err());
    assert!(!f.index.exists());
}

fn video_run(fields: &[u32]) -> (Vec<u8>, usize) {
    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }
    let tfhd = atom(b"tfhd", &words(&[0x020038, 1, 512, 4, 0x01010000]));
    let tfdt = atom(b"tfdt", &words(&[0x01000000, 0, 0]));
    let run = atom(b"trun", &words(fields));
    let traf = atom(b"traf", &[tfhd, tfdt, run].concat());
    let mut moof = atom(b"moof", &[atom(b"mfhd", &words(&[0, 1])), traf].concat());
    let trun = moof.windows(4).position(|b| b == b"trun").unwrap() - 4;
    let offset = (moof.len() as u32 + 8).to_be_bytes();
    moof[trun + 16..trun + 20].copy_from_slice(&offset);
    (moof, trun)
}

#[test]
fn truncated_low_latency_recordings_keep_every_complete_frame() {
    let data = atom(b"mdat", b"key!pic1pic2pic3");
    for fields in [
        &[0x205, 4, 0, 0x02000000, 4, 4, 4, 4][..],
        &[0x305, 4, 0, 0x02000000, 512, 4, 1536, 4, 512, 4, 1024, 4],
    ] {
        let (moof, _) = video_run(fields);
        for available in [4, 9, 15] {
            let input = [&header(0)[..], &moof, &data[..8 + available]].concat();
            let f = SessionFiles::new(&input);
            recover(&f.index, &f.receipt).unwrap_err();
            let (saved, _) = f.saved();
            let prefix = mp4::valid_prefix(&saved).unwrap();
            assert_eq!(prefix.video_samples, (available / 4) as u32);
            assert_eq!(prefix.complete, fs::metadata(&saved).unwrap().len());
            assert!(fs::read(saved)
                .unwrap()
                .ends_with(&data[8..8 + available / 4 * 4]));
            assert_eq!(fs::read(&f.clip.output).unwrap(), input);
        }
    }
    // A zero duration cannot be used to rebuild a variable-rate timeline.
    let (moof, _) = video_run(&[0x305, 4, 0, 0x02000000, 512, 4, 0, 4, 512, 4, 1024, 4]);
    let invalid = SessionFiles::new(&[&header(0)[..], &moof, &data[..23]].concat());
    assert!(mp4::valid_prefix(&invalid.clip.output).is_err());
}

#[test]
fn truncated_video_run_keeps_only_complete_gapless_frames() {
    // A keyframe followed by frames in presentation order 2, 1, 3.
    let (moof, trun) = video_run(&[0xa05, 4, 0, 0x02000000, 4, 1024, 4, 1536, 4, 512, 4, 1024]);
    let data = atom(b"mdat", b"key!pic2pic1pic3");
    let init = header(0);
    for (available, kept) in [(4, 1), (9, 1), (15, 3)] {
        let input = [&init[..], &moof, &data[..8 + available]].concat();
        let f = SessionFiles::new(&input);
        recover(&f.index, &f.receipt).unwrap_err();
        let (path, _) = f.saved();
        assert_eq!(fs::read(&f.clip.output).unwrap(), input);
        let saved = fs::read(&path).unwrap();
        let count = init.len() + trun + 12;
        assert_eq!(&saved[count..count + 4], &(kept as u32).to_be_bytes());
        let payload = init.len() + moof.len() + 8;
        assert_eq!(&saved[payload..], &data[8..8 + 4 * kept]);
        assert_eq!(
            mp4::valid_prefix(&path).unwrap().complete,
            saved.len() as u64
        );
    }

    // A foreign track, wrong data offset, invalid sizes or timestamps must
    // never displace an earlier intact fragment.
    let complete = [init, fragment(1), atom(b"mdat", b"safe")].concat();
    for bad in [trun - 36, trun + 16, trun + 24, trun + 36, trun + 48] {
        let mut broken = moof.clone();
        broken[bad + 3] ^= 1;
        let input = [&complete[..], &broken, &data[..23]].concat();
        let f = SessionFiles::new(&input);
        recover(&f.index, &f.receipt).unwrap_err();
        assert_eq!(fs::read(f.saved().0).unwrap(), complete);
        assert_eq!(fs::read(&f.clip.output).unwrap(), input);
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

#[test]
fn clone_prefix_trims_independent_clone_without_modifying_source() {
    use std::io::Write;

    let complete = [header(0), fragment(1), atom(b"mdat", b"frame")].concat();
    let original = [complete.clone(), b"damaged-tail-bytes".to_vec()].concat();
    let f = SessionFiles::new(&original);
    let stage = f.clip.output.parent().unwrap();
    let target = stage.join("recovered-reflink-ok.mp4");

    let cloned = clone_prefix_with(&target, complete.len() as u64, |mut dest| {
        dest.write_all(&original)
    })
    .expect("reflink success returns Some")
    .expect("reflink trim succeeds");

    assert_eq!(cloned, target);
    assert_eq!(fs::read(&target).unwrap(), complete);
    assert_eq!(fs::read(&f.clip.output).unwrap(), original);
}

#[test]
fn clone_prefix_cleans_up_destination_on_trim_error_and_enospc_or_unsupported() {
    use std::io::Write;

    let original = b"0123456789abcdef".to_vec();
    let f = SessionFiles::new(&original);
    let stage = f.clip.output.parent().unwrap();

    // 1. Post-clone set_len / sync failure cleans up destination immediately.
    let trim_fail_target = stage.join("recovered-trim-fail.mp4");
    let trim_err = clone_and_trim_prefix_with(
        &trim_fail_target,
        8,
        |mut dest| dest.write_all(&original),
        |_dest, _len| Err(io::Error::other("simulated set_len failure")),
    )
    .expect("trim failure aborts without fallback")
    .unwrap_err();
    assert_eq!(trim_err.kind(), io::ErrorKind::Other);
    assert!(!trim_fail_target.exists());
    assert_eq!(fs::read_dir(stage).unwrap().count(), 1);
    assert_eq!(fs::read(&f.clip.output).unwrap(), original);

    // 2. FICLONE ENOSPC short-circuits immediately (returns Some(Err)) and removes empty target.
    let enospc_target = stage.join("recovered-enospc.mp4");
    let no_space = {
        #[cfg(unix)]
        {
            io::Error::from_raw_os_error(libc::ENOSPC)
        }
        #[cfg(not(unix))]
        {
            io::Error::from(io::ErrorKind::StorageFull)
        }
    };
    let enospc_err = clone_prefix_with(&enospc_target, 8, |_dest| Err(no_space))
        .expect("ENOSPC must short-circuit without falling back to io::copy")
        .unwrap_err();
    assert!(is_no_space(&enospc_err));
    assert!(!enospc_target.exists());
    assert_eq!(fs::read_dir(stage).unwrap().count(), 1);

    // 3. EOPNOTSUPP removes empty target and returns None so copy_prefix falls back to io::copy.
    let unavail_target = stage.join("recovered-eopnotsupp.mp4");
    let unsupported = {
        #[cfg(unix)]
        {
            io::Error::from_raw_os_error(libc::EOPNOTSUPP)
        }
        #[cfg(not(unix))]
        {
            io::Error::from(io::ErrorKind::Unsupported)
        }
    };
    assert!(clone_prefix_with(&unavail_target, 8, |_dest| Err(unsupported)).is_none());
    assert!(!unavail_target.exists());
    assert_eq!(fs::read_dir(stage).unwrap().count(), 1);

    // Verify full copy_prefix stream-copy fallback produces exact prefix without touching source.
    let fallback_path = copy_prefix(&f.clip.output, 10).unwrap();
    assert_eq!(fs::read(&fallback_path).unwrap(), &original[..10]);
    assert_eq!(fs::read(&f.clip.output).unwrap(), original);
}

#[test]
fn enospc_retention_error_formats_bilingual_recovery_guidance() {
    let f = SessionFiles::new(b"partial");
    let no_space = {
        #[cfg(unix)]
        {
            io::Error::from_raw_os_error(libc::ENOSPC)
        }
        #[cfg(not(unix))]
        {
            io::Error::from(io::ErrorKind::StorageFull)
        }
    };
    let zh = format_retention_io_error(&no_space, &f.clip.output, false);
    assert!(zh
        .starts_with("磁盘空间不足，录制原件已完整保留，释放磁盘空间后重新打开应用即可自动恢复 ("));
    assert!(zh.contains("\n保留的录制原件\n"));
    assert!(zh.ends_with(&f.clip.output.display().to_string()));

    let en = format_retention_io_error(&no_space, &f.clip.output, true);
    assert!(en.starts_with(
        "Disk is full. The original recording is preserved intact — free up disk space and reopen Snapshot to recover it automatically. ("
    ));
    assert!(en.contains("\nRecording source retained at\n"));
    assert!(en.ends_with(&f.clip.output.display().to_string()));

    assert!(is_no_space_message(&no_space.to_string()));
}

#[test]
fn recovery_and_finish_errors_emit_clean_english_without_chinese_leaks() {
    fn has_han(text: &str) -> bool {
        text.chars().any(|c| ('\u{3400}'..='\u{9FFF}').contains(&c))
    }

    struct LocaleReset(bool);
    impl Drop for LocaleReset {
        fn drop(&mut self) {
            crate::INTERFACE_ENGLISH.store(self.0, Ordering::Relaxed);
        }
    }

    // 1. Unavailable staging directory (e.g. stage replaced by regular file) in zh vs en.
    let bad_dir = SessionFiles::new(b"partial");
    let stage_path = bad_dir.clip.output.parent().unwrap().to_path_buf();
    fs::remove_file(&bad_dir.clip.output).unwrap();
    fs::remove_dir(&stage_path).unwrap();
    fs::write(&stage_path, b"not-a-dir").unwrap();

    let zh_dir_err = recover_with_locale(&bad_dir.index, &bad_dir.receipt, false).unwrap_err();
    assert_eq!(
        zh_dir_err,
        format!("录制目录不可用：{}", stage_path.display())
    );
    let en_dir_err = recover_with_locale(&bad_dir.index, &bad_dir.receipt, true).unwrap_err();
    assert_eq!(
        en_dir_err,
        format!(
            "The recording folder is unavailable. {}",
            stage_path.display()
        )
    );
    assert!(!has_han(&en_dir_err));

    // 2. Missing recording.mp4 without prior problem.
    let missing = SessionFiles::new(b"");
    fs::remove_file(&missing.clip.output).unwrap();
    let zh_missing = missing
        .clip
        .finish_with_locale(&missing.index, None, false)
        .unwrap_err();
    assert_eq!(
        zh_missing,
        format!(
            "录制文件不可用：找不到文件\n{}",
            missing.clip.output.display()
        )
    );
    let missing_en = SessionFiles::new(b"");
    fs::remove_file(&missing_en.clip.output).unwrap();
    let en_missing = missing_en
        .clip
        .finish_with_locale(&missing_en.index, None, true)
        .unwrap_err();
    assert_eq!(
        en_missing,
        format!(
            "The recording file can’t be opened. File not found.\n{}",
            missing_en.clip.output.display()
        )
    );
    assert!(!has_han(en_missing.lines().next().unwrap()));

    // 3. Invalid recording path (output is a directory) & 0-byte empty output.
    let invalid_path = SessionFiles::new(b"");
    fs::remove_file(&invalid_path.clip.output).unwrap();
    fs::create_dir(&invalid_path.clip.output).unwrap();
    assert_eq!(
        invalid_path
            .clip
            .finish_with_locale(&invalid_path.index, None, false)
            .unwrap_err(),
        "录像路径无效"
    );
    assert_eq!(
        invalid_path
            .clip
            .finish_with_locale(&invalid_path.index, None, true)
            .unwrap_err(),
        "That recording path is invalid."
    );

    let empty_en = SessionFiles::new(b"");
    let en_empty_err = empty_en
        .clip
        .finish_with_locale(&empty_en.index, None, true)
        .unwrap_err();
    assert_eq!(en_empty_err, "No video frames were saved");
    assert!(!has_han(&en_empty_err));

    // 4. Sub-GOP incomplete MP4 & still-writing errors.
    let sub_gop = SessionFiles::new(b"mp4");
    let en_sub_gop = sub_gop
        .clip
        .finish_with_locale(&sub_gop.index, None, true)
        .unwrap_err();
    assert!(en_sub_gop.starts_with(
        "The original was retained. Recovery is incomplete.\nRecording source retained at\n"
    ));
    assert!(en_sub_gop.contains("Incomplete recording (Incomplete MP4)"));
    assert!(!has_han(&en_sub_gop));

    let en_still_writing =
        still_writing_error(&retained_source_note(&sub_gop.clip.output, true), true);
    assert!(en_still_writing.starts_with(
        "The recording is still being written. Snapshot will retry on the next launch.\nRecording source retained at\n"
    ));
    assert!(!has_han(&en_still_writing));
    assert!(still_writing_error(&sub_gop.clip.output.display(), false)
        .starts_with("录像仍在写入，将在下次启动时重试\n"));

    // 5. Corrupt history index in English mode.
    let video = [header(1), atom(b"mdat", b"frame")].concat();
    let corrupt = SessionFiles::new(&video);
    fs::write(&corrupt.index, b"invalid").unwrap();
    let en_corrupt = corrupt
        .clip
        .finish_with_locale(&corrupt.index, None, true)
        .unwrap_err();
    assert!(en_corrupt.starts_with("Recording saved but not added to History\n"));
    assert!(en_corrupt.ends_with("\nCannot read recording history"));
    assert!(!has_han(&en_corrupt));

    // 6. End-to-end INTERFACE_ENGLISH=true wiring through public recover() and Clip::finish().
    let complete = [header(0), fragment(1), atom(b"mdat", b"frame")].concat();
    let truncated = [complete, b"\0\0\0\x20mdatpartial".to_vec()].concat();
    let interrupted = SessionFiles::new(&truncated);
    let _reset = LocaleReset(crate::INTERFACE_ENGLISH.swap(true, Ordering::Relaxed));
    let en_recovered = recover(&interrupted.index, &interrupted.receipt).unwrap_err();
    assert!(en_recovered
        .starts_with("Recovered to History. Check the recording for missing content.\n"));
    assert!(en_recovered.contains("The previous recording was interrupted"));
    assert!(en_recovered.contains("\nRecording source retained at\n"));
    assert!(!has_han(&en_recovered));
    let (_, rec) = interrupted.saved();
    assert_eq!(rec.app_name, "Editor · Recovered");

    assert_eq!(
        translate_core_recording_error("目标窗口已关闭", true),
        "That window is closed. Choose another one."
    );
}

/// Optional end-to-end check with a real muxer and decoder, without desktop or mic access.
#[test]
#[ignore = "requires FFmpeg with libx264"]
fn recover_real_fragmented_mp4_cut_inside_first_video_run() {
    use std::process::Command;

    let video = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=30",
            "-t",
            "3",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-g",
            "60",
            "-movflags",
            "+frag_keyframe+delay_moov+default_base_moof",
            "-f",
            "mp4",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(video.status.success());
    let bytes = video.stdout;
    let mdat = bytes.windows(4).position(|s| s == b"mdat").unwrap() - 4;
    let size = u32::from_be_bytes(bytes[mdat..mdat + 4].try_into().unwrap()) as usize;
    let interrupted = &bytes[..mdat + size - 1];
    let f = SessionFiles::new(interrupted);
    recover(&f.index, &f.receipt).unwrap_err();
    assert_eq!(fs::read(&f.clip.output).unwrap(), interrupted);
    let decoded = Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-i"])
        .arg(f.saved().0)
        .args(["-map", "0:v:0", "-f", "framehash", "pipe:1"])
        .output()
        .unwrap();
    assert!(decoded.status.success());
    let frames = String::from_utf8_lossy(&decoded.stdout)
        .lines()
        .filter(|l| l.starts_with("0,"))
        .count();
    assert!((55..60).contains(&frames), "recovered {frames} frames");
}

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
    #[cfg(target_os = "linux")]
    {
        let index = mp4::playback::index(&f.clip.output).unwrap().unwrap();
        let index = serde_json::to_value(index).unwrap();
        assert_eq!(index["bytes"], bytes.len());
        assert!((index["duration"].as_f64().unwrap() - 8.0).abs() < 0.15);
        let points = index["points"].as_array().unwrap();
        assert_eq!(points.len(), 4);
        for (i, point) in points.iter().enumerate() {
            assert!((point[0].as_f64().unwrap() - 2.0 * i as f64).abs() < 0.15);
            let offset = point[1].as_u64().unwrap() as usize;
            assert_eq!(&bytes[offset + 4..offset + 8], b"moof");
        }
    }
    // Simulate a write stopping inside a fragment.
    let interrupted = &bytes[..bytes.len() * 2 / 3];
    fs::write(&f.clip.output, interrupted).unwrap();
    recover(&f.index, &f.receipt).unwrap_err();
    let (path, _) = f.saved();
    assert_eq!(fs::read(&f.clip.output).unwrap(), interrupted);
    #[cfg(target_os = "linux")]
    assert!(mp4::playback::index(&path).unwrap().is_some());
    assert!(Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-map", "0:a:0", "-f", "null", "-"])
        .status()
        .unwrap()
        .success());
}
