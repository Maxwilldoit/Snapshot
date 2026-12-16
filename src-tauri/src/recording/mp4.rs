//! Only inspect the MP4 boxes written by our encoders. Seek over media data;
//! never read a multi-hour recording into memory or rewrite the original.
use std::{
    fs::File,
    io::{self, BufReader, Read, Seek},
    path::Path,
};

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

    fn video(mut self, file: &mut Input) -> io::Result<(u32, bool)> {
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
            let table = media.child(file, b"minf")?.child(file, b"stbl")?;
            let samples = table.child(file, b"stsz")?.word(file, 8)?;
            if id == 0 || (samples > 0 && table.child(file, b"stts")?.word(file, 4)? == 0) {
                return Err(invalid());
            }
            return Ok((id, samples > 0));
        }
        Err(invalid())
    }

    fn video_fragment(mut self, file: &mut Input, video_id: u32) -> io::Result<bool> {
        while let Some(mut track) = self.next(file)? {
            if &track.kind != b"traf" || track.child(file, b"tfhd")?.word(file, 4)? != video_id {
                continue;
            }
            while let Some(run) = track.next(file)? {
                if &run.kind == b"trun" && run.word(file, 4)? != 0 {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

/// Length through the last complete sample group. AVAssetWriter can put
/// mdat before its moof, while FFmpeg puts moof before mdat. Keep fragments
/// for the other tracks, but don't report a file with only audio as video.
pub(super) fn valid_prefix(path: &Path) -> io::Result<u64> {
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
    let mut has_samples = false;
    let mut media = false;
    let mut fragment = false;
    let mut last = 0;
    loop {
        let atom = match root.next(&mut file) {
            Ok(Some(a)) => a,
            Ok(None) => break,
            Err(e) if e.kind() == io::ErrorKind::InvalidData => break,
            Err(e) => return Err(e),
        };
        match &atom.kind {
            b"moov" => {
                let (id, samples) = atom.video(&mut file)?;
                video_id = Some(id);
                has_samples = samples;
                fragment = samples;
            }
            b"moof" => {
                match atom.video_fragment(&mut file, video_id.ok_or_else(invalid)?) {
                    Ok(video) => has_samples |= video,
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
        if has_samples && !media && !fragment {
            last = atom.end;
        }
    }
    if last == 0 {
        Err(invalid())
    } else {
        Ok(last)
    }
}
