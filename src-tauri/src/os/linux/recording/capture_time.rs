//! Timestamp the X11 pixels before the pipe can block. With rawvideo FFmpeg
//! timestamps the *end* of its 32 MiB read, often several frames too late.
//! This is a single top-down video track in a streaming Matroska segment.
//! Only headers travel in addition to the pixels. The output remains MP4.
use std::io::{self, Write};
use std::time::Duration;

use super::VIDEO_FPS;

fn element(id: &[u8], payload: &[u8]) -> Vec<u8> {
    // All fixed header elements have single-byte EBML sizes.
    assert!(payload.len() < 127);
    [id, &[0x80 | payload.len() as u8], payload].concat()
}

pub(super) fn header(width: u32, height: u32) -> Vec<u8> {
    let ebml = [
        element(b"\x42\x82", b"matroska"),
        element(b"\x42\x87", &[4]),
        element(b"\x42\x85", &[2]),
    ]
    .concat();
    let info = [
        element(b"\x2a\xd7\xb1", &1_000_000u32.to_be_bytes()), // milliseconds
        element(b"\x4d\x80", b"Snapshot"),
        element(b"\x57\x41", b"Snapshot"),
    ]
    .concat();
    // V_MS/VFW/FOURCC uses a little-endian BITMAPINFOHEADER. BI_RGB,
    // 32 bits, one plane, negative height for X11's top-down rows.
    let mut bitmap = [0; 40];
    bitmap[0] = 40;
    bitmap[4..8].copy_from_slice(&width.to_le_bytes());
    bitmap[8..12].copy_from_slice(&height.wrapping_neg().to_le_bytes());
    bitmap[12] = 1;
    bitmap[14] = 32;
    let video = [
        element(b"\xb0", &width.to_be_bytes()),
        element(b"\xba", &height.to_be_bytes()),
    ]
    .concat();
    let track = [
        element(b"\xd7", &[1]),     // number
        element(b"\x73\xc5", &[1]), // UID
        element(b"\x83", &[1]),     // video
        element(b"\x23\xe3\x83", &(1_000_000_000 / VIDEO_FPS).to_be_bytes()),
        element(b"\x86", b"V_MS/VFW/FOURCC"),
        element(b"\x63\xa2", &bitmap),
        element(b"\xe0", &video),
    ]
    .concat();
    [
        element(b"\x1a\x45\xdf\xa3", &ebml),
        b"\x18\x53\x80\x67\x01\xff\xff\xff\xff\xff\xff\xff".to_vec(), // unknown length
        element(b"\x15\x49\xa9\x66", &info),
        element(b"\x16\x54\xae\x6b", &element(b"\xae", &track)),
    ]
    .concat()
}

pub(super) fn frame(out: &mut impl Write, pixels: &[u8], pts: Duration) -> io::Result<()> {
    // One Cluster per frame. Its SimpleBlock has zero relative time, so a
    // long gap (e.g. suspend) cannot overflow a signed 16-bit block offset.
    let size = |bytes: usize| (bytes as u64 | (1 << 56)).to_be_bytes();
    let block = pixels.len() + 4;
    let mut prefix = [0; 35];
    prefix[..4].copy_from_slice(b"\x1f\x43\xb6\x75");
    // Cluster payload = Timestamp (10), SimpleBlock ID + size (9), block.
    prefix[4..12].copy_from_slice(&size(10 + 9 + block));
    prefix[12..14].copy_from_slice(b"\xe7\x88");
    prefix[14..22].copy_from_slice(&(pts.as_millis() as u64).to_be_bytes());
    prefix[22] = 0xa3;
    prefix[23..31].copy_from_slice(&size(block));
    prefix[31..].copy_from_slice(b"\x81\x00\x00\x80"); // track 1, independent frame
    out.write_all(&prefix)?;
    out.write_all(pixels)
}

#[test]
#[ignore = "requires FFmpeg with Matroska and rawvideo"]
fn timed_window_preserves_pixels_and_sparse_capture_times() {
    use std::process::{Command, Stdio};
    let mut decoder = Command::new("ffmpeg")
        .args([
            "-v", "error", "-xerror", "-copyts", "-f", "matroska", "-i", "-",
        ])
        .args(["-vf", "select='eq(pts,0)+eq(pts,123)+eq(pts,50736)'"])
        .args([super::window_options().0, "passthrough"])
        .args(["-pix_fmt", "bgra", "-f", "rawvideo", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = decoder.stdin.take().unwrap();
    pipe.write_all(&header(16, 8)).unwrap();
    let mut expected = Vec::new();
    for (i, ms) in [0, 123, 50736].into_iter().enumerate() {
        let pixels: Vec<_> = (0..16 * 8 * 4).map(|v| (v + i) as u8).collect();
        frame(&mut pipe, &pixels, Duration::from_millis(ms)).unwrap();
        expected.extend(pixels);
    }
    drop(pipe);
    let output = decoder.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, expected);
}
