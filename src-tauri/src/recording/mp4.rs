//! Only inspect the MP4 boxes written by our encoders. Seek over media data;
//! never read a multi-hour recording into memory or rewrite the original.
use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
};

#[cfg(target_os = "linux")]
pub(super) mod playback;

#[derive(Clone, Copy)]
struct Atom {
    kind: [u8; 4],
    data: u64,
    end: u64,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Incomplete MP4")
}

type Input = BufReader<File>;

impl Atom {
    fn word(self, file: &mut Input, offset: u64) -> io::Result<u32> {
        if self.end - self.data < offset + 4 {
            return Err(invalid());
        }
        let position = file.stream_position()?;
        file.seek_relative((self.data + offset) as i64 - position as i64)?;
        let mut b = [0; 4];
        file.read_exact(&mut b)?;
        Ok(u32::from_be_bytes(b))
    }

    fn next(&mut self, file: &mut Input) -> io::Result<Option<Self>> {
        if self.data == self.end {
            return Ok(None);
        }
        let size = self.word(file, 0)?;
        let kind = self.word(file, 4)?.to_be_bytes();
        let (header, len) = match size {
            // Our writers use size zero while media data is still being written.
            0 => return Err(invalid()),
            1 => (
                16,
                (u64::from(self.word(file, 8)?) << 32) | u64::from(self.word(file, 12)?),
            ),
            n => (8, u64::from(n)),
        };
        if len < header || len > self.end - self.data {
            return Err(invalid());
        }
        let data = self.data + header;
        self.data += len;
        Ok(Some(Self {
            kind,
            data,
            end: self.data,
        }))
    }

    fn child(mut self, file: &mut Input, kind: &[u8; 4]) -> io::Result<Self> {
        while let Some(atom) = self.next(file)? {
            if &atom.kind == kind {
                return Ok(atom);
            }
        }
        Err(invalid())
    }

    fn expect(&mut self, file: &mut Input, kind: &[u8; 4]) -> io::Result<Self> {
        self.next(file)?
            .filter(|a| &a.kind == kind)
            .ok_or_else(invalid)
    }

    fn video_track(mut self, file: &mut Input) -> io::Result<(u32, Self)> {
        while let Some(track) = self.next(file)? {
            if &track.kind != b"trak" {
                continue;
            }
            let media = track.child(file, b"mdia")?;
            if media.child(file, b"hdlr")?.word(file, 8)?.to_be_bytes() != *b"vide" {
                continue;
            }
            let header = track.child(file, b"tkhd")?;
            let id_offset = if header.word(file, 0)? >> 24 == 1 {
                20
            } else {
                12
            };
            let id = header.word(file, id_offset)?;
            return Ok((id, media));
        }
        Err(invalid())
    }

    fn video(self, file: &mut Input) -> io::Result<(u32, u32)> {
        let (id, media) = self.video_track(file)?;
        let table = media.child(file, b"minf")?.child(file, b"stbl")?;
        let samples = table.child(file, b"stsz")?.word(file, 8)?;
        if id == 0 || (samples > 0 && table.child(file, b"stts")?.word(file, 4)? == 0) {
            return Err(invalid());
        }
        Ok((id, samples))
    }

    fn video_fragment(mut self, file: &mut Input, video_id: u32) -> io::Result<u32> {
        let mut samples = 0_u32;
        while let Some(mut track) = self.next(file)? {
            if &track.kind != b"traf" || track.child(file, b"tfhd")?.word(file, 4)? != video_id {
                continue;
            }
            while let Some(run) = track.next(file)? {
                if &run.kind == b"trun" {
                    samples = samples.saturating_add(run.word(file, 4)?);
                }
            }
        }
        Ok(samples)
    }
}

pub(super) struct Prefix {
    pub complete: u64,
    pub video_samples: u32,
    pub tail: Option<Tail>,
}

pub(super) struct Tail {
    pub end: u64,
    headers: [u64; 3],
    mdat: u64,
    samples: u32,
}

impl Tail {
    // Only the single video run emitted by our FFmpeg writer. Never infer
    // boundaries from payload bytes, or shorten one track of a mixed fragment.
    fn inspect(file: &mut Input, mut moof: Atom, mdat: Atom, video_id: u32) -> io::Result<Self> {
        let size = u64::from(mdat.word(file, 0)?);
        if mdat.word(file, 4)?.to_be_bytes() != *b"mdat" || size <= mdat.end - mdat.data {
            return Err(invalid());
        }
        let start = moof.data - 8;
        let fragment = moof.expect(file, b"mfhd")?;
        let mut traf = moof.expect(file, b"traf")?;
        if traf.data != fragment.end + 8 {
            return Err(invalid());
        }
        let header = traf.expect(file, b"tfhd")?;
        let time = traf.expect(file, b"tfdt")?;
        let run_start = traf.data;
        let run = traf.expect(file, b"trun")?;
        let count = run.word(file, 4)?;
        let duration = header.word(file, 8)?;
        // FFmpeg writes sizes only for constant-rate low-latency video,
        // duration + size for variable rate, or size + offset for B-frames.
        let flags = run.word(file, 0)?;
        let stride = match flags {
            0x0205 => 4,
            0x0305 | 0x0a05 => 8,
            _ => return Err(invalid()),
        };
        if fragment.end - fragment.data != 8
            || fragment.word(file, 0)? != 0
            || time.end - time.data != 12
            || time.word(file, 0)? != 0x01000000
            || header.end - header.data != 20
            || moof.data != moof.end
            || traf.data != traf.end
            || run.data != run_start + 8
            || run.end != mdat.data
            || header.word(file, 0)? != 0x020038
            || header.word(file, 4)? != video_id
            || header.word(file, 16)? != 0x01010000
            || duration == 0
            || !(2..=60).contains(&count)
            || run.end - run.data != 16 + stride * u64::from(count)
            || u64::from(run.word(file, 8)?) != mdat.data + 8 - start
            || run.word(file, 12)? != 0x02000000
        {
            return Err(invalid());
        }
        // Decode order can put a future reference frame before earlier B
        // frames. Keep the longest prefix that is also gapless in display order.
        let origin = if flags == 0x0a05 {
            u64::from(run.word(file, 20)?)
        } else {
            0
        };
        let mut seen = 0_u64;
        let mut bytes = 8_u64;
        let mut kept = None;
        for i in 0..count {
            let entry = 16 + stride * u64::from(i);
            let first = run.word(file, entry)?;
            let len = if flags == 0x0305 {
                run.word(file, entry + 4)?
            } else {
                first
            };
            let index = if flags == 0x0a05 {
                let pts =
                    u64::from(i) * u64::from(duration) + u64::from(run.word(file, entry + 4)?);
                let offset = pts.checked_sub(origin).ok_or_else(invalid)?;
                if offset % u64::from(duration) != 0 {
                    return Err(invalid());
                }
                offset / u64::from(duration)
            } else {
                u64::from(i)
            };
            if first == 0 || len == 0 || index >= u64::from(count) || seen & (1 << index) != 0 {
                return Err(invalid());
            }
            seen |= 1 << index;
            bytes += u64::from(len);
            if bytes <= mdat.end - mdat.data && seen == (1 << (i + 1)) - 1 {
                kept = Some(Self {
                    end: mdat.data + bytes,
                    headers: [start, fragment.end, run_start],
                    mdat: run.data + entry + stride,
                    samples: i + 1,
                });
            }
        }
        kept.filter(|_| bytes == size).ok_or_else(invalid)
    }

    pub fn repair_copy(&self, path: &Path) -> io::Result<()> {
        let mut file = File::options().write(true).open(path)?;
        // A single removed size can leave only four bytes, too small for a
        // free box. End moof/traf/trun together and absorb the unused bytes
        // into mdat padding. The sample data and trun's offset stay fixed.
        for start in self.headers {
            file.seek(SeekFrom::Start(start))?;
            file.write_all(&((self.mdat - start) as u32).to_be_bytes())?;
        }
        file.seek(SeekFrom::Start(self.headers[2] + 12))?;
        file.write_all(&self.samples.to_be_bytes())?;
        file.seek(SeekFrom::Start(self.mdat))?;
        let size = u32::try_from(self.end - self.mdat).map_err(|_| invalid())?;
        file.write_all(&size.to_be_bytes())?;
        file.write_all(b"mdat")?;
        file.sync_all()
    }
}

/// Length through the last complete sample group. AVAssetWriter can put
/// mdat before its moof, while FFmpeg puts moof before mdat. Keep fragments
/// for the other tracks, but don't report a file with only audio as video.
pub(super) fn valid_prefix(path: &Path) -> io::Result<Prefix> {
    let mut file = BufReader::new(File::open(path)?);
    let mut root = Atom {
        kind: *b"file",
        data: 0,
        end: file.get_ref().metadata()?.len(),
    };
    if root.next(&mut file)?.map(|a| a.kind) != Some(*b"ftyp") {
        return Err(invalid());
    }
    let mut video_id = None;
    let mut video_samples = 0_u32;
    let mut complete_samples = 0;
    let mut media = false;
    let mut fragment = false;
    let mut last = 0;
    let mut pending = None;
    let mut tail = None;
    loop {
        let previous = pending.take();
        let start = root.data;
        let atom = match root.next(&mut file) {
            Ok(Some(a)) => a,
            Ok(None) => break,
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                if let Some((moof, id)) = previous {
                    match Tail::inspect(&mut file, moof, root, id) {
                        Ok(repair) => tail = Some(repair),
                        Err(e) if e.kind() == io::ErrorKind::InvalidData => {}
                        Err(e) => return Err(e),
                    }
                }
                break;
            }
            Err(e) => return Err(e),
        };
        match &atom.kind {
            b"moov" => {
                let (id, samples) = atom.video(&mut file)?;
                video_id = Some(id);
                video_samples = samples;
                fragment = samples != 0;
            }
            b"moof" => {
                let id = video_id.ok_or_else(invalid)?;
                match atom.video_fragment(&mut file, id) {
                    Ok(samples) => {
                        if samples != 0 && !fragment && !media && atom.data == start + 8 {
                            pending = Some((atom, id));
                        }
                        video_samples = video_samples.saturating_add(samples);
                    }
                    Err(e) if e.kind() == io::ErrorKind::InvalidData => break,
                    Err(e) => return Err(e),
                }
                fragment = true;
            }
            b"mdat" if atom.end > atom.data => media = true,
            _ => {}
        }
        if media && fragment {
            media = false;
            fragment = false;
        }
        if video_samples != 0 && !media && !fragment {
            last = atom.end;
            complete_samples = video_samples;
        }
    }
    if last == 0 && tail.is_none() {
        Err(invalid())
    } else {
        Ok(Prefix {
            complete: last,
            video_samples: complete_samples.saturating_add(tail.as_ref().map_or(0, |t| t.samples)),
            tail,
        })
    }
}
