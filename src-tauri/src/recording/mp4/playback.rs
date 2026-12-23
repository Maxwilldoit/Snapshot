//! Linux FFmpeg 分片录像的只读索引。跳过 mdat，只读头部；即使异常退出
//! 没有写入结尾的 mfra，也可以定位已保留的关键帧。
use super::{invalid, Atom, File, Input, Path};
use std::io;

#[derive(serde::Serialize)]
pub(in crate::recording) struct Index {
    bytes: u64,
    duration: f64,
    // 每个可独立解码的 moof 的开始时间和文件偏移。
    points: Vec<(f64, u64)>,
}

pub(in crate::recording) fn index(path: &Path) -> io::Result<Option<Index>> {
    let mut file = Input::new(File::open(path)?);
    let bytes = file.get_ref().metadata()?.len();
    let mut root = Atom {
        kind: *b"file",
        data: 0,
        end: bytes,
    };
    let moov = root.child(&mut file, b"moov")?;
    let (id, media) = moov.video_track(&mut file)?;
    let mdhd = media.child(&mut file, b"mdhd")?;
    let offset = if mdhd.word(&mut file, 0)? >> 24 == 1 {
        20
    } else {
        12
    };
    let scale = f64::from(mdhd.word(&mut file, offset)?);
    if scale == 0.0 {
        return Err(invalid());
    }
    let mut points = Vec::new();
    let mut end = 0;
    while root.data < bytes {
        let position = root.data;
        let mut fragment = root.next(&mut file)?.ok_or_else(invalid)?;
        if &fragment.kind != b"moof" {
            continue;
        }
        while let Some(track) = fragment.next(&mut file)? {
            if &track.kind != b"traf" {
                continue;
            }
            let header = track.child(&mut file, b"tfhd")?;
            if header.word(&mut file, 4)? != id {
                continue;
            }
            let time = track.child(&mut file, b"tfdt")?;
            let run = track.child(&mut file, b"trun")?;
            // 本应用的 FFmpeg 使用 default_base_moof 和 64 位解码时间。
            // 不认识的容器布局交给普通文件回放，不猜测媒体字节的含义。
            if header.word(&mut file, 0)? != 0x020038 || time.word(&mut file, 0)? != 0x01000000 {
                return Ok(None);
            }
            let start =
                u64::from(time.word(&mut file, 4)?) << 32 | u64::from(time.word(&mut file, 8)?);
            let flags = run.word(&mut file, 0)?;
            let count = u64::from(run.word(&mut file, 4)?);
            let mut first = 8 + 4 * u64::from(flags & 1 != 0);
            let sample_flags = if flags & 4 != 0 {
                first += 4;
                run.word(&mut file, first - 4)?
            } else {
                header.word(&mut file, 16)?
            };
            if count == 0 || start < end {
                return Err(invalid());
            }
            if sample_flags & 0x10000 == 0 {
                points.push((start as f64 / scale, position));
            } else if points.is_empty() {
                return Ok(None);
            }
            let ticks = if flags & 0x100 == 0 {
                count * u64::from(header.word(&mut file, 8)?)
            } else {
                let stride = 4 * u64::from((flags & 0xf00).count_ones());
                let mut sum = 0;
                for i in 0..count {
                    sum += u64::from(run.word(&mut file, first + i * stride)?);
                }
                sum
            };
            end = start.checked_add(ticks).ok_or_else(invalid)?;
            break;
        }
    }
    Ok((!points.is_empty() && end > 0).then_some(Index {
        bytes,
        duration: end as f64 / scale,
        points,
    }))
}
