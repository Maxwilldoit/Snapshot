//! A locked image always ignores mouse events. All pins share a separate button
//! so moving from the corner to the button never makes the image intercept a click.
use super::*;
use std::sync::{
    mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    OnceLock,
};

pub(super) const SIZE: f64 = 32.0;
const GAP: f64 = 4.0;
static WAKE: OnceLock<SyncSender<()>> = OnceLock::new();
static TARGET: Mutex<Option<(String, Corner)>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Rect {
    fn new(pos: PhysicalPosition<i32>, size: PhysicalSize<u32>, scale: f64) -> Self {
        let pos = pos.to_logical::<f64>(scale);
        let size = size.to_logical::<f64>(scale);
        Self {
            left: pos.x,
            top: pos.y,
            right: pos.x + size.width,
            bottom: pos.y + size.height,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Corner {
    right: f64,
    top: f64,
    button: (f64, f64),
}

impl Corner {
    fn layout(pin: Rect, area: Rect) -> Option<Self> {
        let right = pin.right.min(area.right);
        let top = pin.top.max(area.top);
        if right <= pin.left.max(area.left)
            || top >= pin.bottom.min(area.bottom)
            || area.right - area.left < SIZE
            || area.bottom - area.top < SIZE
        {
            return None;
        }
        // Prefer the lock's original location. At a display edge keep the entire
        // button outside the image, even when only the bottom or left is free.
        let x = (right - SIZE - GAP).clamp(area.left, area.right - SIZE);
        let y = (top + GAP).clamp(area.top, area.bottom - SIZE);
        let button = [
            (pin.right + GAP, y),
            (x, pin.top - GAP - SIZE),
            (x, pin.bottom + GAP),
            (pin.left - GAP - SIZE, y),
        ]
        .into_iter()
        .find(|&(x, y)| {
            x >= area.left && y >= area.top && x + SIZE <= area.right && y + SIZE <= area.bottom
        })?;
        Some(Self { right, top, button })
    }

    fn hit(self, (x, y): (f64, f64), shown: bool) -> bool {
        let near_corner = (self.right - 44.0..=self.right + 8.0).contains(&x)
            && (self.top - 8.0..=self.top + 44.0).contains(&y);
        if near_corner || !shown {
            return near_corner;
        }
        // The active corridor bridges the gap and follows the edge if the
        // button had to move to another side. It has no native hit surface.
        let (bx, by) = self.button;
        x >= bx.min(self.right) - 12.0
            && x <= (bx + SIZE).max(self.right) + 12.0
            && y >= by.min(self.top) - 12.0
            && y <= (by + SIZE).max(self.top) + 12.0
    }
}

struct Pin {
    label: String,
    display: tauri::Monitor,
    corner: Corner,
}

impl Pin {
    fn read(app: &AppHandle, label: String) -> Option<Self> {
        let window = app.get_webview_window(&label)?;
        if !window.is_visible().ok()? {
            return None;
        }
        let display = window.current_monitor().ok()??;
        let scale = display.scale_factor();
        let area = display.work_area();
        let corner = Corner::layout(
            Rect::new(
                window.outer_position().ok()?,
                window.outer_size().ok()?,
                scale,
            ),
            Rect::new(area.position, area.size, scale),
        )?;
        Some(Self {
            label,
            display,
            corner,
        })
    }

    fn hit(&self, point: (f64, f64), shown: bool) -> bool {
        // CoreGraphics uses points. X11 and Windows report physical pixels.
        #[cfg(not(target_os = "macos"))]
        let point = (
            point.0 / self.display.scale_factor(),
            point.1 / self.display.scale_factor(),
        );
        self.corner.hit(point, shown)
    }

    fn show(&self, button: &WebviewWindow) -> tauri::Result<()> {
        let scale = self.display.scale_factor();
        let (x, y) = self.corner.button;
        place(
            button,
            &self.display,
            LogicalPosition::new(x, y).to_physical(scale),
            LogicalSize::new(SIZE, SIZE).to_physical(scale),
        )?;
        button.show()
    }
}

pub(super) fn target(app: &AppHandle) -> Option<WebviewWindow> {
    let (label, _) = TARGET.lock().clone()?;
    let window = app.get_webview_window(&label)?;
    window.is_visible().ok()?.then_some(window)
}

fn wake() {
    if let Some(tx) = WAKE.get() {
        let _ = tx.try_send(());
    }
}

pub(crate) fn geometry_changed(window: &tauri::Window) {
    if WAKE.get().is_some()
        && window
            .try_state::<AppState>()
            .is_some_and(|state| state.pin_is_locked(window.label()))
    {
        wake();
    }
}

pub(super) fn refresh(app: &AppHandle, has_locks: bool) {
    #[cfg(target_os = "linux")]
    if !os::global_coordinates_available() {
        return;
    }
    if has_locks {
        WAKE.get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel(1);
            let app = app.clone();
            thread::spawn(move || watch(app, rx));
            tx
        });
    }
    wake();
}

// Read window bounds only on lock, visibility or geometry changes. With no
// visible locked pins, sleep until the next change without sampling the cursor.
fn watch(app: AppHandle, rx: Receiver<()>) {
    let mut pins: Vec<Pin> = Vec::new();
    let mut button = None;
    loop {
        let changed = if pins.is_empty() {
            if rx.recv().is_err() {
                return;
            }
            true
        } else {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(()) => true,
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        };
        if changed {
            let labels = app.state::<AppState>().locked_pins.lock().clone();
            pins = labels
                .into_iter()
                .rev()
                .filter_map(|label| Pin::read(&app, label))
                .collect();
        }
        // Build the one hidden webview on the first lock, before the first hover.
        if !pins.is_empty() && button.is_none() {
            match overlay(&app, UNLOCK_LABEL, true, None) {
                Ok(window) => button = Some(window),
                Err(error) => {
                    eprintln!("snapshot: could not create pin unlock button: {error}");
                    pins.clear();
                }
            }
        }
        if let Some(window) = &button {
            let point = if pins.is_empty() {
                None
            } else {
                pointer(&app).ok()
            };
            if let Err(error) = update(window, &pins, point) {
                eprintln!("snapshot: could not position pin unlock button: {error}");
                *TARGET.lock() = None;
                let _ = window.destroy();
                button = None;
                pins.clear();
            }
        }
    }
}

fn update(button: &WebviewWindow, pins: &[Pin], point: Option<(f64, f64)>) -> tauri::Result<()> {
    // A different pin may have moved while the pointer is over this button.
    // Release the mutex before calling into the main thread.
    let was_visible = {
        let mut target = TARGET.lock();
        if let Some((label, corner)) = target.as_ref() {
            if pins.iter().any(|pin| {
                pin.label == *label
                    && pin.corner == *corner
                    && point.is_some_and(|p| pin.hit(p, true))
            }) {
                return Ok(());
            }
        }
        target.take().is_some()
    };
    if was_visible {
        button.hide()?;
    }
    if let Some(pin) = point.and_then(|p| pins.iter().find(|pin| pin.hit(p, false))) {
        *TARGET.lock() = Some((pin.label.clone(), pin.corner));
        pin.show(button)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32, scale: f64) -> Rect {
        Rect::new(
            PhysicalPosition::new(x, y),
            PhysicalSize::new(width, height),
            scale,
        )
    }

    #[test]
    fn only_the_corner_reveals_and_the_gap_keeps_the_button_reachable() {
        let area = rect(0, 0, 1280, 720, 1.);
        let corner = Corner::layout(rect(280, 250, 220, 140, 1.), area).unwrap();
        assert_eq!(corner.button, (504., 254.));
        assert!(!corner.hit((390., 320.), false));
        assert!(corner.hit((485., 270.), false));
        assert!(!corner.hit((520., 270.), false));
        for x in 485..=535 {
            assert!(corner.hit((f64::from(x), 270.), true));
        }
        assert!(!corner.hit((550., 270.), true));
        assert!(!corner.hit((390., 320.), true));
    }

    #[test]
    fn layout_uses_logical_points_on_a_retina_display_left_of_primary() {
        let area = rect(-2400, 50, 2400, 1400, 2.);
        let corner = Corner::layout(rect(-800, 300, 600, 400, 2.), area).unwrap();
        assert_eq!(corner.button, (-96., 154.));
        assert!(corner.hit((-120., 170.), false));
        assert!(corner.hit((-80., 170.), true));
    }

    #[test]
    fn keep_the_button_outside_the_image_at_screen_edges() {
        let area = rect(0, 25, 1280, 695, 1.);
        for (pin, expected) in [
            (rect(1080, 200, 200, 140, 1.), (1244., 164.)),
            (rect(1080, 25, 200, 140, 1.), (1244., 169.)),
            (rect(1080, 25, 200, 695, 1.), (1044., 29.)),
            (rect(300, 717, 1, 3, 1.), (305., 688.)),
        ] {
            let corner = Corner::layout(pin, area).unwrap();
            assert_eq!(corner.button, expected);
            for t in 0..=100 {
                let t = f64::from(t) / 100.;
                let x = corner.right * (1. - t) + (expected.0 + 16.) * t;
                let y = corner.top * (1. - t) + (expected.1 + 16.) * t;
                assert!(corner.hit((x, y), true));
            }
        }
        assert!(Corner::layout(area, area).is_none());
        assert!(Corner::layout(rect(1280, 25, 20, 20, 1.), area).is_none());
    }
}
