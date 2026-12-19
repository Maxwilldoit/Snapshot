//! A fragmented AAC track has no initial samples. Keep its existing edit list,
//! and explicitly signal one packet of pre-roll so players don't assume a
//! second, 2112-sample encoder delay. Only touch the header in memory, before
//! its first write. A stopped/crashed session never needs an in-place rewrite.
use std::io::{self, Read, Write};
use std::ops::Range;
use std::sync::mpsc::SyncSender;

// sgpd v1: one "roll" description with distance -1. sbgp v0: zero entries
// because stbl is empty; all the actual samples are in subsequent fragments.
const ROLL: &[u8] = b"\0\0\0\x1asgpd\x01\0\0\0roll\0\0\0\x02\0\0\0\x01\xff\xff\
                     \0\0\0\x14sbgp\0\0\0\0roll\0\0\0\0";

fn find(data: &[u8], range: Range<usize>, tag: &[u8; 4]) -> Option<Range<usize>> {
    let mut pos = range.start;
    while pos + 8 <= range.end {
        let len = u32::from_be_bytes(data[pos..pos + 4].try_into().ok()?) as usize;
        if !(8..=range.end - pos).contains(&len) {
            return None;
        }
        if &data[pos + 4..pos + 8] == tag {
            return Some(pos..pos + len);
        }
        pos += len;
    }
    None
}

fn signal_priming(moov: &mut [u8]) -> Option<()> {
    let children = |r: &Range<usize>| r.start + 8..r.end;
    let video = find(moov, 8..moov.len(), b"trak")?;
    let audio = find(moov, video.end..moov.len(), b"trak")?;
    let media = find(moov, children(&audio), b"mdia")?;
    let info = find(moov, children(&media), b"minf")?;
    let table = find(moov, children(&info), b"stbl")?;
    let formats = find(moov, children(&table), b"stsd")?;
    let sizes = find(moov, children(&table), b"stsz")?;
    if audio.end != media.end
        || media.end != info.end
        || info.end != table.end
        || moov[formats].get(20..24)? != b"mp4a"
        || moov[sizes].get(16..20)? != [0; 4]
        || find(moov, children(&audio), b"edts").is_none()
        || find(moov, children(&table), b"sgpd").is_some()
        || find(moov, children(&table), b"sbgp").is_some()
    {
        return None;
    }
    // Trade only FFmpeg's own muxer-name tag for the two boxes. Keep all
    // moof, mdat and random-access offsets unchanged. Pass other layouts on.
    let udta = find(moov, audio.end..moov.len(), b"udta")?;
    let meta = find(moov, children(&udta), b"meta")?;
    let list = find(moov, meta.start + 12..meta.end, b"ilst")?;
    let tool = find(moov, children(&list), b"\xa9too")?;
    if udta.len() < ROLL.len() + 8
        || meta != children(&udta)
        || find(moov, meta.start + 12..meta.end, b"hdlr")?.end != list.start
        || list.end != meta.end
        || tool != children(&list)
        || moov[tool].get(24..28)? != b"Lavf"
    {
        return None;
    }
    let pos = table.end;
    for atom in [audio, media, info, table] {
        let len = (atom.len() + ROLL.len()) as u32;
        moov[atom.start..atom.start + 4].copy_from_slice(&len.to_be_bytes());
    }
    moov.copy_within(pos..udta.start, pos + ROLL.len());
    moov[pos..pos + ROLL.len()].copy_from_slice(ROLL);
    let free = &mut moov[udta.start + ROLL.len()..udta.end];
    let len = free.len() as u32;
    free[..4].copy_from_slice(&len.to_be_bytes());
    free[4..8].copy_from_slice(b"free");
    free[8..].fill(0);
    Some(())
}

pub(super) fn write(
    mut from: impl Read,
    mut into: impl Write,
    started: SyncSender<()>,
) -> io::Result<()> {
    let mut buf = Vec::with_capacity(2048);
    let mut header_written = false;
    for tag in [b"ftyp", b"moov"] {
        buf.clear();
        let n = from.by_ref().take(8).read_to_end(&mut buf)?;
        if n != 8 || &buf[4..8] != tag {
            into.write_all(&buf)?;
            break;
        }
        let size = u32::from_be_bytes(buf[..4].try_into().unwrap());
        if !(8..=16_384).contains(&size) {
            into.write_all(&buf)?;
            break;
        }
        from.by_ref()
            .take((size - 8) as u64)
            .read_to_end(&mut buf)?;
        if tag == b"moov" && buf.len() == size as usize {
            signal_priming(&mut buf);
            header_written = true;
        }
        into.write_all(&buf)?;
    }
    if header_written {
        let _ = started.try_send(());
    }
    drop(started);
    io::copy(&mut from, &mut into)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn only_the_empty_aac_table_changes_and_fragments_stay_put() {
        fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let size = (8 + body.len()) as u32;
            [&size.to_be_bytes()[..], kind, body].concat()
        }

        let stsd = atom(b"stsd", &[&[0u8; 12][..], b"mp4a"].concat());
        let sizes = atom(b"stsz", &[0; 12]);
        let table = [stsd, sizes].concat();
        let track = |entries: &[u8]| {
            let info = atom(b"minf", &atom(b"stbl", entries));
            atom(
                b"trak",
                &[atom(b"edts", &[]), atom(b"mdia", &info)].concat(),
            )
        };
        let video = atom(b"trak", b"video");
        let init = atom(b"mvex", b"defaults");
        let media = atom(b"moof", b"fragment");
        let input = |name: &[u8]| {
            let tool = atom(b"\xa9too", &[&[0u8; 16][..], name].concat());
            let meta = [vec![0; 4], atom(b"hdlr", &[]), atom(b"ilst", &tool)].concat();
            let tags = atom(b"udta", &atom(b"meta", &meta));
            let movie = [video.clone(), track(&table), init.clone(), tags].concat();
            [atom(b"ftyp", b"iso6"), atom(b"moov", &movie), media.clone()].concat()
        };
        for name in [b"Lavf", b"User"] {
            let data = input(name);
            let (tx, rx) = mpsc::sync_channel(1);
            let mut out = Vec::new();
            write(&data[..], &mut out, tx).unwrap();
            assert!(rx.try_recv().is_ok());
            assert_eq!(out.len(), data.len());
            assert!(out.ends_with(&media));
            if name == b"User" {
                assert_eq!(out, data);
                continue;
            }
            let entries = [&table[..], ROLL].concat();
            let expected = [video.clone(), track(&entries), init.clone()].concat();
            let body = &out[20..out.len() - media.len()];
            assert!(body.starts_with(&expected));
            let padding = &body[expected.len()..];
            assert_eq!(padding, atom(b"free", &vec![0; padding.len() - 8]));
        }
    }

    #[test]
    fn partial_or_unrecognized_headers_are_forwarded_without_acknowledgment() {
        let data = b"\0\0\0\x0cftypiso6\0\0\0\x0cmoovabcd";
        for bytes in (0..data.len()).map(|n| &data[..n]).chain([
            &b"\0\0\0\x08free"[..],
            &b"\0\xff\xff\xffftyp"[..],
            &b"\0\0\0\x04ftyp"[..],
        ]) {
            let (tx, rx) = mpsc::sync_channel(1);
            let mut saved = Vec::new();
            write(bytes, &mut saved, tx).unwrap();
            assert_eq!(saved, bytes);
            assert!(rx.recv().is_err());
        }
    }

    #[test]
    fn failed_header_write_never_confirms_recording() {
        let (tx, rx) = mpsc::sync_channel(1);
        let mut small = [0; 10];
        let input = b"\0\0\0\x08ftyp\0\0\0\x0cmoovabcd";
        assert!(write(&input[..], &mut small[..], tx).is_err());
        assert!(rx.recv().is_err());
    }
}
