//! Run the ignored tests with `bash scripts/linux/test-x11-recording.sh`.
//! They use a private display and a red occluder that must never be recorded.
use super::super::recording::start_recording;
use super::*;
use std::{process::Command, thread};
use x11rb::protocol::xproto::{
    ConfigureWindowAux, CreateGCAux, CreateWindowAux, PropMode, WindowClass,
};

const GREEN: u32 = 0x00ff00;
const RED: u32 = 0xff0000;
const BLUE: u32 = 0x0000ff;
const CYAN: u32 = 0x00ffff;

fn pixels(frame: &VideoFrame) -> impl Iterator<Item = &[u8; 4]> {
    let (pixels, tail) = frame.raw.as_chunks::<4>();
    assert!(tail.is_empty());
    assert_eq!(pixels.len(), frame.width as usize * frame.height as usize);
    pixels.iter()
}

#[test]
fn image_reply_reuses_only_the_validated_pixel_payload() {
    let mut reply = vec![0; 40];
    reply[..2].copy_from_slice(&[1, 24]);
    reply[4..8].copy_from_slice(&2u32.to_ne_bytes());
    reply[32..].fill(7);
    let payload = reply[32..].as_ptr();
    let pixels = image_payload(reply, 8).unwrap();
    assert_eq!(pixels.as_ptr(), payload);
    assert_eq!(&pixels[..], &[7; 8]);

    let mut reply = vec![0; 40];
    reply[..2].copy_from_slice(&[1, 32]);
    reply[4..8].copy_from_slice(&2u32.to_ne_bytes());
    assert!(image_payload(reply.clone(), 4).is_err());
    assert!(image_payload(reply[..7].to_vec(), 8).is_err());
    reply[1] = 16;
    assert!(image_payload(reply.clone(), 8).is_err());
    reply[1] = 32;
    reply[4..8].copy_from_slice(&3u32.to_ne_bytes());
    assert!(image_payload(reply, 8).is_err());
}

#[test]
fn new_surface_requires_a_complete_paint() {
    let mut surface = Surface {
        width: 100,
        height: 80,
        ..Surface::default()
    };
    let full = Rectangle {
        x: 0,
        y: 0,
        width: 100,
        height: 80,
    };
    surface.damage(Rectangle { x: 1, ..full });
    assert!(!surface.painted);
    surface.mapping = true;
    surface.damage(full);
    assert!(!surface.painted);
    surface.mapping = false;
    surface.damage(full);
    assert!(surface.painted);
}

#[test]
fn cursor_blends_premultiplied_pixels_and_clips_hotspot() {
    let mut raw = vec![120, 80, 40, 255];
    let cursor = GetCursorImageReply {
        width: 2,
        height: 2,
        xhot: 1,
        yhot: 1,
        cursor_image: vec![0xffffffff, 0xffffffff, 0xffffffff, 0x80402010],
        ..Default::default()
    };
    draw_cursor(&mut raw, 1, 1, 0, 0, &cursor);
    assert_eq!(raw, vec![75, 71, 83, 255]);
}

fn window(conn: &RustConnection, root: Window, color: Option<u32>) -> XResult<Window> {
    let id = conn.generate_id()?;
    let mut attrs = CreateWindowAux::new().override_redirect(1);
    if let Some(color) = color {
        attrs = attrs.background_pixel(color);
    }
    conn.create_window(
        0,
        id,
        root,
        20,
        20,
        128,
        96,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &attrs,
    )?
    .check()?;
    conn.map_window(id)?.check()?;
    Ok(id)
}

fn paint(conn: &RustConnection, win: Window, color: u32) -> XResult<()> {
    conn.change_window_attributes(
        win,
        &ChangeWindowAttributesAux::new().background_pixel(color),
    )?
    .check()?;
    conn.clear_area(false, win, 0, 0, 0, 0)?.check()?;
    Ok(())
}

// Keep Background=None so that only explicitly painted pixels are valid.
fn paint_green_strip(conn: &RustConnection, target: Window, width: u16) -> XResult<()> {
    let gc = conn.generate_id()?;
    conn.create_gc(gc, target, &CreateGCAux::new().foreground(GREEN))?
        .check()?;
    conn.poly_fill_rectangle(
        target,
        gc,
        &[Rectangle {
            x: 0,
            y: 0,
            width,
            height: 96,
        }],
    )?
    .check()?;
    conn.free_gc(gc)?.check()?;
    Ok(())
}

#[test]
#[ignore = "requires private Xvfb with Composite, DAMAGE and XFixes"]
fn x11_isolation_rejects_unpainted_and_non_window_sources() -> XResult<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    assert!(WindowCapture::start(root, false).is_err());
    let target = window(&conn, root, None)?;
    let cover = window(&conn, root, Some(RED))?;
    // Background=None may leave a copy of the covering window in the
    // just-allocated pixmap. Do not accept that copy as a first frame.
    assert!(WindowCapture::start(target, false).is_err());
    conn.destroy_window(cover)?.check()?;
    conn.unmap_window(target)?.check()?;
    assert!(WindowCapture::start(target, false).is_err());
    Ok(())
}

#[test]
#[ignore = "requires private Xvfb with Composite, DAMAGE and XFixes"]
fn x11_isolation_checks_cursor_and_reused_window_id() -> XResult<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let target = window(&conn, root, Some(GREEN))?;
    conn.warp_pointer(0u32, target, 0, 0, 0, 0, 40, 40)?
        .check()?;
    let (mut capture, mut first) = WindowCapture::start(target, true)?;
    assert!(capture.pointer()?.is_some());
    let cover = window(&conn, root, Some(RED))?;
    assert!(capture.pointer()?.is_none());
    paint(&conn, target, BLUE)?;
    let previous = first.raw.as_ptr();
    let before = std::time::Instant::now();
    let (mut f, captured) = capture
        .frame_reusing(&mut first.raw)?
        .expect("occluded window did not update");
    assert!((before..=std::time::Instant::now()).contains(&captured));
    if capture.shared.is_some() {
        assert_eq!(previous.align_offset(64), 0);
        assert_eq!(previous, f.raw.as_ptr());
    }
    assert!(pixels(&f).all(|p| p[..3] == [255, 0, 0]));
    conn.destroy_window(cover)?.check()?;
    conn.destroy_window(target)?.check()?;
    conn.create_window(
        0,
        target,
        root,
        20,
        20,
        128,
        96,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new().background_pixel(RED),
    )?
    .check()?;
    conn.map_window(target)?.check()?;
    assert!(capture.frame_reusing(&mut f.raw).is_err());
    assert!(pixels(&f).all(|p| p[..3] == [255, 0, 0]));
    Ok(())
}

#[test]
#[ignore = "requires private Xvfb and FFmpeg with libx264"]
fn x11_isolation_checks_every_encoded_frame() -> XResult<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let backdrop = window(&conn, root, Some(RED))?;
    conn.configure_window(
        backdrop,
        &ConfigureWindowAux::new().width(600u32).height(480u32),
    )?
    .check()?;
    let target = window(&conn, root, Some(GREEN))?;
    let state = conn.intern_atom(false, b"WM_STATE")?.reply()?.atom;
    let set_state = |value| {
        conn.change_property32(PropMode::REPLACE, target, state, state, &[value, 0])?
            .check()
    };
    set_state(1)?;
    let stage = std::env::temp_dir().join(format!("snapshot-x11-{}", std::process::id()));
    std::fs::create_dir(&stage)?;
    let output = stage.join("recording.mp4");
    let (mut recording, _) = start_recording(target, false, false, false, &output)?;
    let settle = || thread::sleep(Duration::from_millis(450));
    settle();
    conn.configure_window(target, &ConfigureWindowAux::new().x(220).y(150))?
        .check()?;
    settle();
    let cover = window(&conn, root, Some(RED))?;
    conn.configure_window(
        cover,
        &ConfigureWindowAux::new().width(600u32).height(480u32),
    )?
    .check()?;
    paint(&conn, target, BLUE)?;
    settle();
    set_state(3)?;
    conn.unmap_window(target)?.check()?;
    thread::sleep(Duration::from_millis(1150));
    assert!(recording.exit_reason().is_none());
    set_state(1)?;
    conn.map_window(target)?.check()?;
    conn.configure_window(
        target,
        &ConfigureWindowAux::new().width(161u32).height(121u32),
    )?
    .check()?;
    paint(&conn, target, CYAN)?;
    settle();
    conn.destroy_window(target)?.check()?;
    let deadline = Instant::now() + Duration::from_secs(4);
    while recording.exit_reason().is_none() {
        assert!(
            Instant::now() < deadline,
            "target destruction did not stop capture"
        );
        thread::sleep(Duration::from_millis(40));
    }
    let reason = recording.stop().unwrap_err();
    assert!(reason.contains(closed()), "{reason}");
    // Reuse the same process immediately after an interrupted capture.
    let next = window(&conn, root, Some(BLUE))?;
    let second = stage.join("next.mp4");
    let (retry, _) = start_recording(next, false, false, false, &second)?;
    settle();
    retry.stop()?;
    assert!(Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(&second)
        .args(["-map", "0:v:0", "-f", "null", "-"])
        .status()?
        .success());
    std::fs::remove_file(second)?;
    let decoded = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(&output)
        .args([
            "-map", "0:v:0", "-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1",
        ])
        .output()?;
    std::fs::remove_file(output)?;
    std::fs::remove_dir(stage)?;
    assert!(
        decoded.status.success(),
        "{}",
        String::from_utf8_lossy(&decoded.stderr)
    );
    let (frames, remainder) = decoded.stdout.as_chunks::<{ 128 * 96 * 3 }>();
    let count = frames.len();
    assert!(
        count >= 78 && remainder.is_empty(),
        "short recording: {count} frames"
    );
    let mut phases = [0usize; 3];
    for (i, frame) in frames.iter().enumerate() {
        for rgb in frame.as_chunks::<3>().0 {
            assert!(
                rgb[0] < 50 && (rgb[1] > 160 || rgb[2] > 160),
                "unexpected pixel {rgb:?} in frame {i}"
            );
        }
        let phase = match (frame[1] > 160, frame[2] > 160) {
            (true, false) => 0,
            (false, true) => 1,
            (true, true) => 2,
            _ => unreachable!(),
        };
        phases[phase] += 1;
    }
    assert!(
        phases[0] >= 18 && phases[1] >= 39 && phases[2] >= 7,
        "{phases:?}"
    );
    println!("{count} decoded frames, zero foreign pixels, green / blue / cyan: {phases:?}");
    Ok(())
}

#[test]
#[ignore = "requires private Xvfb with Composite, DAMAGE and XFixes"]
fn x11_isolation_partial_repaint_after_remap() -> XResult<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let _backdrop = window(&conn, root, Some(RED))?;
    let target = window(&conn, root, None)?;
    let fill = |width| paint_green_strip(&conn, target, width);
    fill(128)?;
    let (mut capture, first) = WindowCapture::start(target, false)?;
    assert!(pixels(&first).all(|p| p[1] == 255));
    for (covered, rapid) in [(false, false), (true, false), (true, true)] {
        let cover = if covered {
            Some(window(&conn, root, Some(RED))?)
        } else {
            None
        };
        conn.unmap_window(target)?.check()?;
        if !rapid {
            assert!(capture.frame()?.is_none());
        }
        conn.map_window(target)?.check()?;
        if !rapid {
            assert!(
                capture.frame()?.is_none(),
                "unpainted remap, covered={covered}"
            );
        }
        fill(64)?;
        if !rapid {
            assert!(
                capture.frame()?.is_none(),
                "partial repaint, covered={covered}"
            );
        }
        if let Some(cover) = cover {
            conn.destroy_window(cover)?.check()?;
            if let Some(frame) = capture.frame()? {
                assert!(
                    pixels(&frame).all(|p| p[2] == 0),
                    "exposure revealed the occluder"
                );
            }
        }
        fill(128)?;
        let fresh = capture.frame()?.expect("missing repaint");
        assert!(pixels(&fresh).all(|p| p[1] == 255));
    }
    Ok(())
}

#[test]
#[ignore = "requires private Xvfb with Composite, DAMAGE and XFixes"]
fn x11_isolation_waits_for_client_content_after_server_background() -> XResult<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let target = window(&conn, conn.setup().roots[screen].root, Some(BLUE))?;
    paint_green_strip(&conn, target, 128)?;
    let (mut capture, first) = WindowCapture::start(target, false)?;
    assert!(pixels(&first).all(|p| p[1] == 255));
    conn.unmap_window(target)?.check()?;
    conn.map_window(target)?.check()?;
    assert!(
        capture.frame()?.is_none(),
        "server background flashed before repaint"
    );
    paint_green_strip(&conn, target, 128)?;
    let frame = capture.frame()?.expect("client redraw was delayed");
    assert!(pixels(&frame).all(|p| p[1] == 255));

    conn.unmap_window(target)?.check()?;
    conn.map_window(target)?.check()?;
    assert!(capture.frame()?.is_none());
    thread::sleep(Duration::from_millis(100));
    let frame = capture.frame()?.expect("static background never resumed");
    assert!(pixels(&frame).all(|p| p[0] == 255));
    Ok(())
}

#[test]
#[ignore = "requires private Xvfb with Composite, DAMAGE and XFixes"]
fn x11_isolation_rapid_cover_move_and_iconify() -> XResult<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let _backdrop = window(&conn, root, Some(RED))?;
    let target = window(&conn, root, Some(GREEN))?;
    let (mut capture, _) = WindowCapture::start(target, false)?;
    let cover = window(&conn, root, Some(RED))?;
    for i in 0..50 {
        conn.unmap_window(target)?.check()?;
        conn.configure_window(target, &ConfigureWindowAux::new().x(i).y(-i))?
            .check()?;
        conn.map_window(target)?.check()?;
        let color = if i % 2 == 0 { GREEN } else { BLUE };
        paint(&conn, target, color)?;
        conn.configure_window(cover, &ConfigureWindowAux::new().x(i * 2))?
            .check()?;
        let frame = capture.frame()?.expect("missing frame on remap");
        let bgr = color.to_le_bytes();
        assert!(pixels(&frame).all(|pixel| pixel[..3] == bgr[..3]));
    }
    Ok(())
}

#[test]
#[ignore = "requires private Xvfb with Composite, DAMAGE and XFixes"]
fn x11_isolation_hidden_window_manager_frame() -> XResult<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let outer = window(&conn, root, Some(RED))?;
    conn.configure_window(
        outer,
        &ConfigureWindowAux::new().width(180u32).height(150u32),
    )?
    .check()?;
    let target = window(&conn, outer, Some(GREEN))?;
    let (mut capture, first) = WindowCapture::start(target, false)?;
    assert!(pixels(&first).all(|p| p[1] == 255));
    conn.unmap_window(outer)?.check()?;
    assert!(capture.frame()?.is_none());
    conn.map_window(outer)?.check()?;
    paint(&conn, target, BLUE)?;
    let frame = capture.frame()?.expect("missing frame after parent remap");
    assert!(pixels(&frame).all(|p| p[..3] == [255, 0, 0]));
    Ok(())
}

#[test]
#[ignore = "requires private Xvfb with -extension Composite"]
fn x11_without_composite_refuses_recording() -> XResult<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let target = window(&conn, conn.setup().roots[screen].root, Some(GREEN))?;
    assert!(available().is_err());
    assert!(WindowCapture::start(target, false).is_err());
    Ok(())
}

#[test]
#[ignore = "requires private Xvfb with Composite, DAMAGE and XFixes"]
fn x11_isolation_initial_partial_cover() -> XResult<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    for background in [None, Some(GREEN)] {
        let target = window(&conn, root, background)?;
        let cover = window(&conn, root, Some(RED))?;
        conn.configure_window(
            cover,
            &ConfigureWindowAux::new()
                .width(40u32)
                .height(40u32)
                .x(60)
                .y(50),
        )?
        .check()?;
        match WindowCapture::start(target, false) {
            Ok((_capture, frame)) => assert!(
                pixels(&frame).all(|p| p[2] == 0),
                "red in first frame {background:?}"
            ),
            Err(e) => assert!(background.is_none(), "failed valid background {e}"),
        }
        conn.destroy_window(cover)?.check()?;
        conn.destroy_window(target)?.check()?;
    }
    Ok(())
}

#[test]
#[ignore = "requires private Xvfb with Composite, DAMAGE and XFixes"]
fn x11_isolation_move_while_resizing() -> XResult<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let bg = window(&conn, root, Some(RED))?;
    conn.configure_window(bg, &ConfigureWindowAux::new().width(800u32).height(600u32))?
        .check()?;
    let target = window(&conn, root, None)?;
    let fill = |width| paint_green_strip(&conn, target, width);
    fill(128)?;
    let (mut capture, _) = WindowCapture::start(target, false)?;
    let _cover = window(&conn, root, Some(RED))?;
    conn.configure_window(
        target,
        &ConfigureWindowAux::new().x(270).y(220).width(190u32),
    )?
    .check()?;
    if let Some(frame) = capture.frame()? {
        assert!(
            pixels(&frame).all(|p| p[2] == 0),
            "exposure leaked the new area"
        );
    }
    fill(128)?;
    if let Some(frame) = capture.frame()? {
        assert!(
            pixels(&frame).all(|p| p[2] == 0),
            "partial draw leaked the new area"
        );
    }
    fill(190)?;
    let frame = capture.frame()?.expect("full paint did not resume capture");
    assert!(pixels(&frame).all(|p| p[1] == 255));
    conn.configure_window(target, &ConfigureWindowAux::new().width(120u32))?
        .check()?;
    paint(&conn, target, BLUE)?;
    let shrunk = capture.frame()?.expect("missing full repaint after shrink");
    assert_eq!(shrunk.width, 120);
    assert!(pixels(&shrunk).all(|p| p[..3] == [255, 0, 0]));
    Ok(())
}
