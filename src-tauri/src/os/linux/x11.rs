//! Read only the selected client's redirected pixmap. A root-window crop, or
//! GetImage on an obscured window, can include pixels from other applications.
use std::{
    fs::File,
    os::unix::fs::FileExt,
    time::{Duration, Instant},
};

use bytes::{Buf, Bytes, BytesMut};
use x11rb::{
    connection::{Connection, RequestConnection},
    errors::ReplyError,
    protocol::{
        composite::{self, ConnectionExt as _, Redirect},
        damage::{self, ConnectionExt as _, ReportLevel},
        shm::{self, ConnectionExt as _},
        xfixes::{self, ConnectionExt as _, GetCursorImageReply},
        xproto::{
            Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, ImageFormat,
            ImageOrder, MapState, Pixmap, Rectangle, VisualClass, Window,
        },
        ErrorKind, Event,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use crate::ui_text;

use super::recording::VideoFrame;

type XResult<T> = Result<T, Box<dyn std::error::Error>>;

fn connect() -> XResult<RustConnection> {
    let (conn, _) = RustConnection::connect(None)?;
    // Issue independent queries together. Every round trip before the first
    // safe frame also delays opening the audio devices on a busy display.
    for ext in [
        composite::X11_EXTENSION_NAME,
        damage::X11_EXTENSION_NAME,
        xfixes::X11_EXTENSION_NAME,
        shm::X11_EXTENSION_NAME,
    ] {
        conn.prefetch_extension_information(ext)?;
    }
    let version = conn.composite_query_version(0, 4)?;
    let damage = conn.damage_query_version(1, 1)?;
    let fixes = conn.xfixes_query_version(2, 0)?;
    let version = version.reply()?;
    if version.major_version == 0 && version.minor_version < 2 {
        return Err("XComposite 0.2".into());
    }
    damage.reply()?;
    if fixes.reply()?.major_version < 2 {
        return Err("XFixes 2.0".into());
    }
    Ok(conn)
}

fn unavailable(error: Box<dyn std::error::Error>) -> String {
    format!(
        "{} ({error})",
        ui_text(
            "无法单独录制 X11 窗口。请检查显示连接和 Composite、DAMAGE、XFixes 扩展",
            "Cannot isolate the X11 window. Check the display connection and the Composite, DAMAGE and XFixes extensions."
        )
    )
}

pub(super) fn available() -> Result<(), String> {
    connect().map(drop).map_err(unavailable)
}

fn closed() -> &'static str {
    ui_text("目标窗口已关闭", "The recorded window was closed.")
}

fn capture_error(error: Box<dyn std::error::Error>) -> String {
    if matches!(error.downcast_ref::<ReplyError>(), Some(ReplyError::X11Error(e)) if e.error_kind == ErrorKind::Window)
    {
        return closed().into();
    }
    format!(
        "{} ({error})",
        ui_text("无法读取目标窗口画面", "Couldn’t read the recorded window.")
    )
}

fn repaint_error() -> &'static str {
    ui_text(
        "尚未收到完整的窗口画面。请还原窗口并将其移到前台后重试",
        "The window hasn’t painted a complete frame. Restore it and bring it to the front, then try again.",
    )
}

/// A new backing pixmap can be seeded from its parent on non-composited
/// desktops. In particular Background=None can initially show the occluder.
/// DAMAGE on the window reports the initially visible area and subsequent
/// paints. Never publish a fresh surface until the full client area is valid.
#[derive(Default)]
struct Surface {
    width: u16,
    height: u16,
    border: u16,
    painted: bool,
    paints: Vec<Rectangle>,
    mapping: bool,
    background_since: Option<Instant>,
    dirty: bool,
    pixmap: Option<Pixmap>,
}

impl Surface {
    fn damage(&mut self, area: Rectangle) {
        self.dirty = true;
        if self.mapping || self.painted {
            return;
        }
        if area.x <= 0
            && area.y <= 0
            && i32::from(area.x) + i32::from(area.width) >= i32::from(self.width)
            && i32::from(area.y) + i32::from(area.height) >= i32::from(self.height)
        {
            self.painted = true;
            self.paints.clear();
        } else if self.paints.len() < 4096 {
            // Bound both memory use and the size of a single region request.
            // Dropping excess rectangles can only defer approval of a frame.
            self.paints.push(area);
        }
    }

    // The initially visible pixels and the server's background paint can
    // arrive separately. Union exact rectangles; their bounding box could
    // contain an unpainted hole where a covering window used to be.
    fn combine_paints(&mut self, conn: &RustConnection) -> XResult<()> {
        if self.paints.len() < 2 {
            return Ok(());
        }
        let region = conn.generate_id()?;
        conn.xfixes_create_region(region, &self.paints)?.check()?;
        let rectangles = conn.xfixes_fetch_region(region)?.reply()?.rectangles;
        conn.xfixes_destroy_region(region)?.check()?;
        self.paints.clear();
        for area in rectangles {
            self.damage(area);
        }
        Ok(())
    }
}

// MIT-SHM 1.2 can return a private file descriptor over a local X socket.
// Use the server's segment, never a globally accessible System V key.
struct SharedImage {
    id: u32,
    file: File,
    capacity: usize,
}

impl SharedImage {
    fn allocate(conn: &RustConnection, capacity: usize) -> Option<Self> {
        // One private surface, bounded by the same pixel budget as the video pipe.
        if capacity as u64 > super::recording::RAW_BUDGET * 4 {
            return None;
        }
        let version = conn.shm_query_version().ok()?.reply().ok()?;
        if (version.major_version, version.minor_version) < (1, 2) {
            return None;
        }
        let id = conn.generate_id().ok()?;
        let reply = conn
            .shm_create_segment(id, capacity.try_into().ok()?, false)
            .ok()?
            .reply()
            .ok()?;
        Some(Self {
            id,
            file: reply.shm_fd.into(),
            capacity,
        })
    }
}

/// The connection is exclusive to this recording. Dropping it releases
/// redirection, the event subscriptions and the last named pixmap together.
pub(super) struct WindowCapture {
    conn: RustConnection,
    shared: Option<SharedImage>,
    window: Window,
    root: Window,
    ancestors: Vec<Window>,
    wm_state: Atom,
    managed: bool,
    surface: Surface,
    include_cursor: bool,
    cursor: Option<(i16, i16, u32)>,
    waiting: Option<Instant>,
}

impl WindowCapture {
    pub(super) fn start(
        window: Window,
        include_cursor: bool,
    ) -> Result<(Self, VideoFrame), String> {
        let conn = connect().map_err(unavailable)?;
        let mut capture = Self::attach(conn, window, include_cursor).map_err(capture_error)?;
        let start = Instant::now();
        loop {
            if let Some(first) = capture.frame()? {
                return Ok((capture, first));
            }
            if start.elapsed() >= Duration::from_secs(1) {
                return Err(repaint_error().into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn attach(conn: RustConnection, window: Window, include_cursor: bool) -> XResult<Self> {
        let setup = conn.setup();
        if window == 0 || setup.roots.iter().any(|screen| screen.root == window) {
            return Err(ui_text("请选择应用窗口", "Select an application window.").into());
        }
        let subscribe = conn.change_window_attributes(
            window,
            &ChangeWindowAttributesAux::new().event_mask(
                EventMask::STRUCTURE_NOTIFY | EventMask::VISIBILITY_CHANGE | EventMask::EXPOSURE,
            ),
        )?;
        let attrs = conn.get_window_attributes(window)?;
        let geometry = conn.get_geometry(window)?;
        let wm_state = conn.intern_atom(false, b"WM_STATE")?;
        let attrs = attrs.reply()?;
        subscribe.check()?;
        let geometry = geometry.reply()?;
        let wm_state = wm_state.reply()?.atom;
        if attrs.map_state != MapState::VIEWABLE {
            return Err(repaint_error().into());
        }
        // Accept the native BGRX / BGRA TrueColor layouts. Do not guess a
        // format or read another drawable if the selected visual is unsupported.
        let compatible = matches!(geometry.depth, 24 | 32)
            && setup.image_byte_order == ImageOrder::LSB_FIRST
            && setup
                .pixmap_formats
                .iter()
                .any(|p| p.depth == geometry.depth && p.bits_per_pixel == 32)
            && setup
                .roots
                .iter()
                .flat_map(|s| &s.allowed_depths)
                .flat_map(|d| &d.visuals)
                .any(|v| {
                    v.visual_id == attrs.visual
                        && v.class == VisualClass::TRUE_COLOR
                        && (v.red_mask, v.green_mask, v.blue_mask) == (0xff0000, 0xff00, 0xff)
                });
        if !compatible {
            return Err(ui_text(
                "不支持这个 X11 窗口的像素格式",
                "Unsupported X11 window pixel format.",
            )
            .into());
        }
        let ancestors = watch_ancestors(&conn, window)?;
        let damage = conn.generate_id()?;
        // Get the initial visible area before redirection. A covering window
        // must not slip in between that snapshot and the copy into the new
        // pixmap. Queue the release before waiting for ANY server reply.
        let grab = conn.grab_server()?;
        let track = conn.damage_create(damage, window, ReportLevel::RAW_RECTANGLES)?;
        let redirect = conn.composite_redirect_window(window, Redirect::AUTOMATIC)?;
        conn.ungrab_server()?.check()?;
        grab.check()?;
        track.check()?;
        redirect.check()?;
        let mut capture = Self {
            shared: SharedImage::allocate(
                &conn,
                usize::from(geometry.width) * usize::from(geometry.height) * 4,
            ),
            conn,
            window,
            root: geometry.root,
            ancestors,
            wm_state,
            managed: false,
            include_cursor,
            surface: Surface {
                width: geometry.width,
                height: geometry.height,
                border: geometry.border_width,
                ..Surface::default()
            },
            cursor: None,
            waiting: None,
        };
        capture.managed = capture.state()?.is_some();
        Ok(capture)
    }

    fn state(&self) -> XResult<Option<u32>> {
        let reply = self
            .conn
            .get_property(false, self.window, self.wm_state, AtomEnum::ANY, 0, 1)?
            .reply()?;
        Ok(reply.value32().and_then(|mut values| values.next()))
    }

    fn invalidate(&mut self) -> XResult<()> {
        if let Some(id) = self.surface.pixmap.take() {
            self.conn.free_pixmap(id)?.check()?;
        }
        self.surface.painted = false;
        self.surface.background_since = None;
        self.surface.paints.clear();
        self.cursor = None;
        self.waiting = None;
        Ok(())
    }

    fn events(&mut self) -> XResult<()> {
        let mut exposed = false;
        let mut damage_received = false;
        while let Some(event) = self.conn.poll_for_event()? {
            match event {
                Event::DestroyNotify(e) if e.window == self.window => return Err(closed().into()),
                Event::UnmapNotify(e)
                    if e.window == self.window || self.ancestors.contains(&e.window) =>
                {
                    self.invalidate()?;
                    self.surface.mapping = true;
                }
                Event::MapNotify(e)
                    if e.window == self.window || self.ancestors.contains(&e.window) =>
                {
                    self.invalidate()?;
                    self.surface.mapping = true;
                }
                Event::ReparentNotify(e)
                    if e.window == self.window || self.ancestors.contains(&e.window) =>
                {
                    self.invalidate()?;
                    self.ancestors = watch_ancestors(&self.conn, self.window)?;
                }
                // Initial visibility precedes the server's real background paint.
                Event::VisibilityNotify(_) if self.surface.mapping => {
                    self.surface.mapping = false;
                    exposed = false;
                }
                Event::ConfigureNotify(e)
                    if e.window == self.window
                        && (e.width, e.height, e.border_width)
                            != (self.surface.width, self.surface.height, self.surface.border) =>
                {
                    self.invalidate()?;
                    self.surface.width = e.width;
                    self.surface.height = e.height;
                    self.surface.border = e.border_width;
                    // Moving out from under another window while growing
                    // produces full DAMAGE for the new, unpainted extent.
                    exposed = true;
                    self.conn.sync()?;
                }
                Event::Expose(e) if e.count == 0 => {
                    exposed = false;
                    // On remap the server can paint a full background before
                    // Expose tells the client to redraw its actual content.
                    if self.surface.painted && self.surface.pixmap.is_none() {
                        self.surface.background_since = Some(Instant::now());
                    }
                }
                // The parent subscription duplicates the client's notification.
                Event::ConfigureNotify(e) if e.window == self.window && e.event != self.window => {}
                // XComposite reports newly exposed pixels as DAMAGE even when
                // the client didn't draw. Drain the rest of this layout change
                // before accepting a first complete paint on untrusted storage.
                Event::UnmapNotify(_)
                | Event::ConfigureNotify(_)
                | Event::CirculateNotify(_)
                | Event::ReparentNotify(_)
                | Event::DestroyNotify(_)
                    if !self.surface.painted && !self.surface.mapping =>
                {
                    exposed = true;
                    self.conn.sync()?;
                }
                Event::DamageNotify(e) if e.drawable == self.window && !exposed => {
                    self.surface.background_since = None;
                    self.surface.damage(e.area);
                    damage_received = true;
                }
                _ => {}
            }
        }
        if damage_received {
            self.surface.combine_paints(&self.conn)?;
        }
        Ok(())
    }

    pub(super) fn frame(&mut self) -> Result<Option<VideoFrame>, String> {
        self.frame_reusing(&mut BytesMut::new())
            .map(|frame| frame.map(|(pixels, _)| pixels))
    }

    pub(super) fn frame_reusing(
        &mut self,
        previous: &mut BytesMut,
    ) -> Result<Option<(VideoFrame, Instant)>, String> {
        self.read(previous).map_err(capture_error)
    }

    fn wait_for_paint(&mut self) -> XResult<Option<(VideoFrame, Instant)>> {
        if self.waiting.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(3) {
            return Err(repaint_error().into());
        }
        Ok(None)
    }

    // A successful SHM request leaves the pixels in the server's segment.
    // Don't overwrite the last safe frame until we recheck the pixmap below.
    fn pixels(
        &self,
        pixmap: Pixmap,
        offset: i16,
        width: u16,
        height: u16,
    ) -> XResult<Option<BytesMut>> {
        let size = usize::from(width) * usize::from(height) * 4;
        if let Some(shared) = self.shared.as_ref().filter(|s| s.capacity >= size) {
            let reply = self
                .conn
                .shm_get_image(
                    pixmap,
                    offset,
                    offset,
                    width,
                    height,
                    u32::MAX,
                    ImageFormat::Z_PIXMAP.into(),
                    shared.id,
                    0,
                )?
                .reply()?;
            if reply.size as usize != size || !matches!(reply.depth, 24 | 32) {
                return Err(ui_text("画面数据不完整", "A video frame was incomplete.").into());
            }
            return Ok(None);
        }
        // Remote displays, older servers and larger resizes use the same
        // isolated pixmap via the regular X11 transport.
        let reply = self
            .conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                pixmap,
                offset,
                offset,
                width,
                height,
                u32::MAX,
            )?
            .raw_reply()?;
        image_payload(reply, size).map(Some)
    }

    fn read(&mut self, previous: &mut BytesMut) -> XResult<Option<(VideoFrame, Instant)>> {
        let attrs = self.conn.get_window_attributes(self.window)?.reply()?;
        self.events()?;
        if attrs.map_state != MapState::VIEWABLE {
            let state = self.state()?;
            if attrs.map_state == MapState::UNMAPPED
                && (state == Some(0) || (self.managed && state.is_none()))
            {
                return Err(closed().into());
            }
            // Iconic windows and windows on hidden workspaces have no live
            // backing. Keep the last safe video frame and let audio advance.
            self.waiting = None;
            return Ok(None);
        }
        if !self.surface.painted {
            return self.wait_for_paint();
        }
        // Keep the last safe frame until the next paint. A static client may
        // legitimately use just its background, so wait at most two frames.
        if self
            .surface
            .background_since
            .is_some_and(|t| t.elapsed() < super::recording::FRAME_PERIOD * 2)
        {
            return Ok(None);
        }
        let cursor = if self.include_cursor {
            self.pointer()?
        } else {
            None
        };
        let position = cursor
            .as_ref()
            .map(|(x, y, image)| (*x, *y, image.cursor_serial));
        if !self.surface.dirty && position == self.cursor {
            return Ok(None);
        }
        let pixmap = if let Some(id) = self.surface.pixmap {
            id
        } else {
            let id = self.conn.generate_id()?;
            let named = self
                .conn
                .composite_name_window_pixmap(self.window, id)?
                .check();
            if let Err(error) = named {
                if matches!(&error, ReplyError::X11Error(e) if e.error_kind == ErrorKind::Match) {
                    self.events()?;
                    return self.wait_for_paint();
                }
                return Err(error.into());
            }
            self.surface.pixmap = Some(id);
            id
        };
        let (width, height, border) =
            (self.surface.width, self.surface.height, self.surface.border);
        let offset = i16::try_from(border)?;
        self.surface.dirty = false;
        // Timestamp the GetImage request, before copying a large pixmap
        // across X11 and blending the cursor can delay it by another frame.
        let captured = Instant::now();
        let result = self.pixels(pixmap, offset, width, height);
        // A map or resize can race NameWindowPixmap/GetImage. A destroyed
        // XID must never be rebound to a new window that reused its number.
        self.events()?;
        if self.surface.pixmap != Some(pixmap) {
            return Ok(None);
        }
        let size = usize::from(width) * usize::from(height) * 4;
        let mut raw = match (result?, &self.shared) {
            (Some(raw), _) if raw.len() == size => raw,
            (None, Some(shared)) => {
                let mut pixels = if previous.len() == size {
                    std::mem::take(previous)
                } else {
                    // A large allocation can begin 16 bytes into a page.
                    // That offset made each 4K SHM read take 15 ms instead
                    // of 4 ms on x86-64. Align the reusable storage once.
                    const ALIGN: usize = 64;
                    let mut storage = BytesMut::zeroed(size + ALIGN - 1);
                    storage.advance(storage.as_ptr().align_offset(ALIGN));
                    storage.truncate(size);
                    storage
                };
                shared.file.read_exact_at(&mut pixels, 0)?;
                pixels
            }
            _ => return Err(ui_text("画面数据不完整", "A video frame was incomplete.").into()),
        };
        if let Some((x, y, image)) = cursor {
            draw_cursor(&mut raw, width, height, x, y, &image);
        }
        self.cursor = position;
        self.waiting = None;
        Ok(Some((
            VideoFrame {
                width: width.into(),
                height: height.into(),
                raw,
            },
            captured,
        )))
    }

    // A pointer inside the window's bounding box can belong to the window
    // covering it. Follow the actual pointer path through WM frame windows.
    fn pointer(&self) -> XResult<Option<(i16, i16, GetCursorImageReply)>> {
        let mut window = self.root;
        while window != 0 {
            let p = self.conn.query_pointer(window)?.reply()?;
            if !p.same_screen {
                break;
            }
            if window == self.window {
                let cursor = self.conn.xfixes_get_cursor_image()?.reply()?;
                if (cursor.x, cursor.y) == (p.root_x, p.root_y) {
                    return Ok(Some((p.win_x, p.win_y, cursor)));
                }
                break;
            }
            window = p.child;
        }
        Ok(None)
    }
}

// GetImage's typed reply copies the entire payload out of the wire buffer.
// Keep the allocation and advance past the fixed X11 reply header instead.
fn image_payload(reply: Vec<u8>, size: usize) -> XResult<BytesMut> {
    const HEADER: usize = 32;
    if reply.len().checked_sub(HEADER) != Some(size)
        || !matches!(reply.as_slice(), [1, 24 | 32, ..])
        || u32::from_ne_bytes(reply[4..8].try_into()?) as usize != size / 4
    {
        return Err(ui_text("画面数据不完整", "A video frame was incomplete.").into());
    }
    let mut pixels = BytesMut::from(Bytes::from(reply));
    pixels.advance(HEADER);
    Ok(pixels)
}

// A window manager may put one or more frames between the client and
// the root. Watch stacking changes at each level, without reading pixels.
fn watch_ancestors(conn: &RustConnection, mut window: Window) -> XResult<Vec<Window>> {
    let mut parents = Vec::new();
    loop {
        let tree = conn.query_tree(window)?.reply()?;
        window = tree.parent;
        conn.change_window_attributes(
            window,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY),
        )?
        .check()?;
        parents.push(window);
        if window == tree.root {
            return Ok(parents);
        }
    }
}

fn draw_cursor(
    raw: &mut [u8],
    width: u16,
    height: u16,
    x: i16,
    y: i16,
    cursor: &GetCursorImageReply,
) {
    if cursor.width == 0 {
        return;
    }
    let left = i32::from(x) - i32::from(cursor.xhot);
    let top = i32::from(y) - i32::from(cursor.yhot);
    for (row, line) in cursor
        .cursor_image
        .chunks(usize::from(cursor.width))
        .enumerate()
    {
        let y = top + row as i32;
        if !(0..i32::from(height)).contains(&y) {
            continue;
        }
        for (col, pixel) in line.iter().enumerate() {
            let x = left + col as i32;
            if !(0..i32::from(width)).contains(&x) {
                continue;
            }
            // XFixes supplies premultiplied ARGB. The video pipe is BGRX.
            let [b, g, r, a] = pixel.to_le_bytes();
            let i = (y as usize * usize::from(width) + x as usize) * 4;
            for (dst, src) in raw[i..i + 3].iter_mut().zip([b, g, r]) {
                *dst = src.saturating_add((u16::from(*dst) * u16::from(255 - a) / 255) as u8);
            }
        }
    }
}

#[cfg(test)]
#[path = "x11_tests.rs"]
mod tests;
