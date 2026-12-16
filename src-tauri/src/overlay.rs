//! Reusable region picker and pinned windows. A frozen frame belongs to exactly one region picker.
//! Pins use the existing immutable media URL and never duplicate the image on disk.
use super::*;
use crate::capture_timing::CaptureTrace;
use tauri::{LogicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub(crate) mod unlock;

pub(crate) const REGION_LABEL: &str = "region-picker";
const UNLOCK_LABEL: &str = "unlock-pin";

struct Frame {
    id: u64,
    pixels: Arc<RgbaImage>,
    cursor_note: Option<String>,
    started: std::time::Instant,
    presented: bool,
    trace: CaptureTrace,
}

impl Frame {
    fn info(&self) -> Value {
        json!({ "id": self.id, "width": self.pixels.width(), "height": self.pixels.height(),
            "text": os::text_recognition_available() })
    }
}

static FRAME: Mutex<Option<Frame>> = Mutex::new(None);
static SEQUENCE: AtomicU64 = AtomicU64::new(1);
static OPENING: Mutex<()> = Mutex::new(());
static PICKER_BUILD: Mutex<()> = Mutex::new(());

fn picker(app: &AppHandle) -> Result<WebviewWindow, String> {
    let _building = PICKER_BUILD.lock();
    match app.get_webview_window(REGION_LABEL) {
        Some(window) => Ok(window),
        None => overlay(app, REGION_LABEL, false, None),
    }
}

#[cfg(not(feature = "lite"))]
pub(crate) fn preload(app: AppHandle) {
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "linux")]
        if !os::region_available() {
            return;
        }
        // Allow the visible windows to render first. An early shortcut can still build on demand.
        thread::sleep(Duration::from_millis(650));
        if let Err(error) = picker(&app) {
            eprintln!("snapshot: could not preload picker: {error}");
        }
    });
}

fn overlay(
    app: &AppHandle,
    label: &str,
    transparent: bool,
    initial_bounds: Option<(LogicalPosition<f64>, LogicalSize<f64>)>,
) -> Result<WebviewWindow, String> {
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .visible(false)
        .focused(false)
        .decorations(false)
        .transparent(transparent)
        .always_on_top(true)
        .shadow(false)
        // Linux GTK3 treats a non-resizable window's initial default size as a minimum floor,
        // blocking narrow pins, wheel zoom-out, and cross-monitor picker reuse from shrinking.
        .resizable(cfg!(target_os = "linux"))
        .skip_taskbar(true);
    if label == UNLOCK_LABEL {
        builder = builder
            .inner_size(unlock::SIZE, unlock::SIZE)
            .focusable(false)
            .accept_first_mouse(true);
    }
    if let Some((position, size)) = initial_bounds {
        builder = builder.inner_size(size.width, size.height);
        #[cfg(target_os = "linux")]
        if os::global_coordinates_available() {
            builder = builder.position(position.x, position.y);
        }
        #[cfg(not(target_os = "linux"))]
        {
            builder = builder.position(position.x, position.y);
        }
    }
    builder.build().map_err(|e| e.to_string())
}

// macOS monitor lookup in Tao and xcap both use CGDisplayBounds (points).
// Use a single cursor sample so the screenshot and picker always target the same screen.
fn pointer(app: &AppHandle) -> Result<(f64, f64), String> {
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        os::cursor_position().ok_or_else(|| "找不到显示器".into())
    }
    #[cfg(not(target_os = "macos"))]
    {
        actions::native_cursor_position(app).ok_or_else(|| "找不到显示器".into())
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn contains_physical_point(
    origin: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    (x, y): (f64, f64),
) -> bool {
    let left = f64::from(origin.x);
    let top = f64::from(origin.y);
    x >= left && x < left + f64::from(size.width) && y >= top && y < top + f64::from(size.height)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn xcap_point_for_display(
    origin: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    xcap_scale: f32,
) -> (i32, i32) {
    let scale = f64::from(xcap_scale).max(0.1);
    let cx = f64::from(origin.x) + f64::from(size.width) / 2.0;
    let cy = f64::from(origin.y) + f64::from(size.height) / 2.0;
    ((cx / scale).round() as i32, (cy / scale).round() as i32)
}

fn display_at(app: &AppHandle, (x, y): (f64, f64)) -> Result<tauri::Monitor, String> {
    #[cfg(target_os = "linux")]
    if let Ok(monitors) = app.available_monitors() {
        if let Some(monitor) = monitors
            .into_iter()
            .find(|m| contains_physical_point(*m.position(), *m.size(), (x, y)))
        {
            return Ok(monitor);
        }
    }
    app.monitor_from_point(x, y)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "找不到显示器".into())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_logical_bounds(
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    scale: f64,
) -> (LogicalPosition<f64>, LogicalSize<f64>) {
    let s = scale.max(0.1);
    let pos = position.to_logical::<f64>(s);
    let sz = size.to_logical::<f64>(s);
    (
        LogicalPosition::new(pos.x.round(), pos.y.round()),
        LogicalSize::new(sz.width.round().max(1.0), sz.height.round().max(1.0)),
    )
}

// A new NSWindow may start on a display with a different backing scale.
fn place(
    window: &WebviewWindow,
    display: &tauri::Monitor,
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    {
        os::configure_overlay(window, window.label().starts_with("region-"))
            .map_err(std::io::Error::other)?;
        let scale = display.scale_factor();
        window.set_size(size.to_logical::<f64>(scale))?;
        window.set_position(position.to_logical::<f64>(scale))
    }
    #[cfg(target_os = "windows")]
    {
        let _ = display;
        os::set_window_bounds(window, position.x, position.y, size.width, size.height)
            .map_err(std::io::Error::other)?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let (logical_pos, logical_size) =
            linux_logical_bounds(position, size, display.scale_factor());
        if !os::global_coordinates_available() {
            // Wayland owns placement. The compositor can still support manual drag.
            return window.set_size(logical_size);
        }
        window.set_position(logical_pos)?;
        window.set_size(logical_size)
    }
}

pub(crate) fn begin_region(app: &AppHandle, state: &AppState) -> Result<String, String> {
    let Some(_opening) = OPENING.try_lock() else {
        return Ok(String::new());
    };
    let trace = CaptureTrace::start();
    let current = FRAME
        .lock()
        .as_ref()
        .map(|frame| (frame.started.elapsed(), frame.presented));
    if let Some((age, presented)) = current {
        // macOS 预先把选区窗口放到前台，此时它仍全透明，不能只看 is_visible。
        if age < Duration::from_secs(10)
            || (presented
                && app
                    .get_webview_window(REGION_LABEL)
                    .is_some_and(|w| w.is_visible().unwrap_or(true)))
        {
            return Ok(String::new());
        }
        // A WebView that failed to boot must not block every subsequent shortcut.
        discard();
        if let Some(window) = app.get_webview_window(REGION_LABEL) {
            let _ = window.reload();
        }
    }
    #[cfg(target_os = "macos")]
    os::require_screen_capture_access()?;
    #[cfg(target_os = "linux")]
    if !os::region_available() {
        return Err("当前桌面不支持区域截图".into());
    }
    let (x, y) = pointer(app)?;
    let display = display_at(app, (x, y))?;
    // Linux X11 下 Tao 返回 X11 根窗口物理像素，而 xcap::Monitor::from_point 会乘以 xcap 自身的
    // Xft.dpi 缩放倍率（可能与 GTK 的 GDK_SCALE 不同）。取目标显示器物理中心并按 xcap 倍率换算，
    // 既不受 GTK/Xft 倍率差异影响，也不会在双屏边界处因浮点取整落入相邻屏幕。
    #[cfg(target_os = "linux")]
    let monitor = {
        let all = Monitor::all().ok();
        let xcap_scale = all
            .as_ref()
            .and_then(|list| list.first())
            .and_then(|m| m.scale_factor().ok())
            .unwrap_or(1.0);
        let (mx, my) = xcap_point_for_display(*display.position(), *display.size(), xcap_scale);
        Monitor::from_point(mx, my)
            .or_else(|err| {
                let (cx, cy) = xcap_point_for_display(*display.position(), *display.size(), 1.0);
                all.into_iter()
                    .flatten()
                    .find(|m| {
                        let s = f64::from(m.scale_factor().unwrap_or(1.0)).max(0.1);
                        let (Ok(ox), Ok(oy), Ok(ow), Ok(oh)) =
                            (m.x(), m.y(), m.width(), m.height())
                        else {
                            return false;
                        };
                        contains_physical_point(
                            PhysicalPosition::new(
                                (f64::from(ox) * s).round() as i32,
                                (f64::from(oy) * s).round() as i32,
                            ),
                            PhysicalSize::new(
                                (f64::from(ow) * s).round().max(1.0) as u32,
                                (f64::from(oh) * s).round().max(1.0) as u32,
                            ),
                            (f64::from(cx), f64::from(cy)),
                        )
                    })
                    .ok_or(err)
            })
            .map_err(|e| e.to_string())?
    };
    #[cfg(not(target_os = "linux"))]
    let monitor =
        Monitor::from_point(x.floor() as i32, y.floor() as i32).map_err(|e| e.to_string())?;
    let cursor = state.settings.lock().include_cursor;
    let (pixels, cursor_note) = capture::capture_monitor_image(monitor, cursor, &trace)?;
    trace.mark("region_pixels");
    let window = picker(app)?;
    place(&window, &display, *display.position(), *display.size()).map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    os::set_region_ready(&window, false)?;
    trace.mark("region_placed");
    let frame = Frame {
        trace,
        id: SEQUENCE.fetch_add(1, Ordering::Relaxed),
        pixels: Arc::new(pixels),
        started: std::time::Instant::now(),
        presented: false,
        cursor_note,
    };
    let info = frame.info();
    *FRAME.lock() = Some(frame);
    if let Err(error) = app.emit_to(REGION_LABEL, "region-ready", info) {
        discard();
        #[cfg(target_os = "macos")]
        let _ = window.hide();
        return Err(error.to_string());
    }
    Ok(String::new())
}

// A freshly built window can miss the ready event. It subscribes first and reads the same id once.
#[tauri::command]
pub(crate) fn current_region(window: WebviewWindow) -> Option<Value> {
    if window.label() != REGION_LABEL {
        return None;
    }
    FRAME.lock().as_ref().map(Frame::info)
}

pub(crate) fn region_image(session: &str) -> Result<Vec<u8>, String> {
    let pixels = FRAME
        .lock()
        .as_ref()
        .filter(|frame| Some(frame.id) == session.parse().ok())
        .map(|frame| {
            frame.trace.mark("region_request");
            Arc::clone(&frame.pixels)
        })
        .ok_or("截图尚未加载完成")?;
    Ok(pixels.as_raw().clone())
}

pub(crate) fn discard() {
    *FRAME.lock() = None;
}

pub(crate) fn close_picker(app: &AppHandle) {
    let id = FRAME.lock().as_ref().map(|frame| frame.id);
    if let (Some(id), Some(window)) = (id, app.get_webview_window(REGION_LABEL)) {
        tauri::async_runtime::spawn(async move {
            let _ = cancel_region(window, id).await;
        });
    }
}

fn end_region(window: &WebviewWindow, id: u64) -> Result<Frame, String> {
    let frame = {
        let mut current = FRAME.lock();
        if window.label() != REGION_LABEL || !current.as_ref().is_some_and(|f| f.id == id) {
            return Err("截图尚未加载完成".into());
        }
        current.take().unwrap()
    };
    if window.hide().is_err() {
        let _ = window.destroy();
    } else {
        let _ = window.emit_to(REGION_LABEL, "region-cleared", id);
    }
    Ok(frame)
}

#[tauri::command]
pub(crate) async fn cancel_region(window: WebviewWindow, id: u64) -> Result<(), String> {
    let _opening = OPENING.lock();
    end_region(&window, id).map(drop)
}

fn bounds(size: (u32, u32), coords: [f64; 4]) -> Option<(u32, u32, u32, u32)> {
    if coords.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let [x1, y1, x2, y2] = coords;
    let px = |v: f64, side: u32| (v.clamp(0., 1.) * side as f64).round() as u32;
    let (left, top) = (px(x1.min(x2), size.0), px(y1.min(y2), size.1));
    let (right, bottom) = (px(x1.max(x2), size.0), px(y1.max(y2), size.1));
    (right > left && bottom > top).then_some((left, top, right - left, bottom - top))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum RegionAction {
    Capture,
    Pin,
    Markup,
    Text,
}

#[tauri::command]
pub(crate) async fn finish_region(
    app: AppHandle,
    window: WebviewWindow,
    id: u64,
    coords: [f64; 4],
    action: RegionAction,
) -> Result<(), String> {
    let frame = {
        let _opening = OPENING.lock();
        end_region(&window, id)?
    };
    let (x, y, w, h) = bounds(frame.pixels.dimensions(), coords).ok_or("截取结果为空图像")?;
    let order = actions::CAPTURE_ORDER.lock().await;
    let result = on_worker(app.clone(), move |app, state| {
        let pixels = image::imageops::crop_imm(frame.pixels.as_ref(), x, y, w, h).to_image();
        drop(frame.pixels);
        let trace = CaptureTrace::start();
        let result = capture::finalize_capture(
            app,
            state,
            pixels,
            ui_text("区域截图", "Region"),
            None,
            frame.cursor_note,
            trace.clone(),
        );
        trace.finish(if result.is_ok() { "ok" } else { "error" });
        result
    })
    .await;
    let captured = result.inspect_err(|_| {
        let _ = app.emit("pet-event", "capture.failure");
    })?;
    let id = captured.snapshot_id.ok_or(captured.message)?;
    // OCR replaces the copied image with text. Keep clipboard writes in capture order.
    if matches!(action, RegionAction::Text) {
        return recognition::copy_image_text(app, id).await;
    }
    drop(order);
    match action {
        RegionAction::Pin => pin_snapshot(app, id).await,
        RegionAction::Markup => snapshots::annotate_snapshot(app, id, None).await,
        _ => Ok(()),
    }
}

#[tauri::command]
pub(crate) async fn show_overlay(window: WebviewWindow, id: Option<u64>) -> Result<(), String> {
    let is_pin = window.label().starts_with("pin-");
    let _opening = if is_pin { None } else { Some(OPENING.lock()) };
    if !is_pin
        && (window.label() != REGION_LABEL
            || !FRAME.lock().as_ref().is_some_and(|f| Some(f.id) == id))
    {
        return Err("截图尚未加载完成".into());
    }
    #[cfg(target_os = "macos")]
    if !is_pin {
        os::set_region_ready(&window, true)?;
    }
    window
        .show()
        .and_then(|_| window.set_focus())
        .map_err(|e| e.to_string())?;
    if is_pin {
        emit_status(window.app_handle(), None);
    } else if let Some(frame) = FRAME.lock().as_mut() {
        frame.presented = true;
        frame.trace.mark("region_present");
        frame.trace.finish("region_shown");
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn pin_snapshot(app: AppHandle, id: String) -> Result<(), String> {
    on_worker(app, move |app, state| {
        let record = snapshots::find_record(state, &id)?;
        let label = format!("pin-{id}");
        if let Some(window) = app.get_webview_window(&label) {
            change_pin_lock(&window, false)?;
            window
                .show()
                .and_then(|_| window.set_focus())
                .map_err(|e| e.to_string())?;
            emit_status(app, None);
            return Ok(());
        }
        let monitor = pointer(app)
            .and_then(|point| display_at(app, point))
            .or_else(|_| {
                ["main", "pet"]
                    .into_iter()
                    .find_map(|label| {
                        app.get_webview_window(label)
                            .filter(|w| w.is_visible().unwrap_or(false))
                            .and_then(|w| w.current_monitor().ok().flatten())
                    })
                    .or_else(|| app.primary_monitor().ok().flatten())
                    .ok_or_else(|| "找不到显示器".to_string())
            })?;
        let area = monitor.work_area();
        let ratio = (area.size.width as f64 * 0.45 / record.width.max(1) as f64)
            .min(area.size.height as f64 * 0.55 / record.height.max(1) as f64)
            .min(1.);
        let w = (ratio * record.width as f64).round().max(1.) as u32;
        let h = (ratio * record.height as f64).round().max(1.) as u32;
        let x = area.position.x + area.size.width.saturating_sub(w) as i32 / 2;
        let y = area.position.y + area.size.height.saturating_sub(h) as i32 / 2;
        let initial_pos = PhysicalPosition::new(x, y);
        let initial_size = PhysicalSize::new(w, h);
        let window = overlay(
            app,
            &label,
            true,
            cfg!(target_os = "linux")
                .then(|| linux_logical_bounds(initial_pos, initial_size, monitor.scale_factor())),
        )?;
        if let Err(e) = place(&window, &monitor, initial_pos, initial_size) {
            let _ = window.destroy();
            return Err(e.to_string());
        }
        emit_status(app, None);
        Ok(())
    })
    .await
}

pub(crate) fn dismiss_pin(app: &AppHandle, id: &str) {
    let label = format!("pin-{id}");
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.destroy();
        emit_status(app, Some(&label));
    }
}

fn pins(app: &AppHandle, excluding: Option<&str>) -> Vec<WebviewWindow> {
    app.webview_windows()
        .into_iter()
        .filter_map(|(k, w)| (k.starts_with("pin-") && Some(k.as_str()) != excluding).then_some(w))
        .collect()
}

impl AppState {
    fn pin_is_locked(&self, label: &str) -> bool {
        self.locked_pins.lock().iter().any(|id| id == label)
    }
}

fn change_pin_lock(window: &WebviewWindow, locked: bool) -> Result<(), String> {
    if !window.label().starts_with("pin-") {
        return Err("未知快捷键动作".into());
    }
    let state = window.state::<AppState>();
    if state.pin_is_locked(window.label()) == locked {
        return Ok(());
    }
    window
        .set_ignore_cursor_events(locked)
        .map_err(|error| error.to_string())?;
    let _ = window.set_focusable(!locked);
    let mut labels = state.locked_pins.lock();
    labels.retain(|id| id != window.label());
    if locked {
        labels.push(window.label().to_owned());
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn set_pin_locked(window: WebviewWindow, locked: bool) -> Result<(), String> {
    let window = if window.label() == UNLOCK_LABEL && !locked {
        let Some(pin) = unlock::target(window.app_handle()) else {
            return Ok(());
        };
        pin
    } else {
        window
    };
    change_pin_lock(&window, locked)?;
    emit_status(window.app_handle(), None);
    Ok(())
}

fn status_value(app: &AppHandle, excluding: Option<&str>) -> Value {
    let windows = pins(app, excluding);
    let state = app.state::<AppState>();
    let locked = state.locked_pins.lock().clone();
    json!({
        "pinned": !windows.is_empty(),
        "visible": windows.iter().any(|w| w.is_visible().unwrap_or(false)),
        "locked": locked,
    })
}

pub(crate) fn emit_status(app: &AppHandle, excluding: Option<&str>) {
    let state = app.state::<AppState>();
    if let Some(label) = excluding {
        state.locked_pins.lock().retain(|id| id != label);
    }
    let has_locks = !state.locked_pins.lock().is_empty();
    unlock::refresh(app, has_locks);
    let item = state.unlock_pins_item.lock().clone();
    if let Some(item) = item {
        let _ = item.set_enabled(has_locks);
    }
    let _ = app.emit("overlays-changed", status_value(app, excluding));
}

#[tauri::command]
pub(crate) fn overlay_status(app: AppHandle) -> Value {
    status_value(&app, None)
}

// Recover every reachable image even if another window was closed during this action.
pub(crate) fn toggle_pins(app: &AppHandle, unlock_only: bool) -> Result<String, String> {
    let windows = pins(app, None);
    let hide = !unlock_only && windows.iter().any(|w| w.is_visible().unwrap_or(false));
    let mut failure = None;
    for window in windows {
        if unlock_only && !app.state::<AppState>().pin_is_locked(window.label()) {
            continue;
        }
        let result = if hide {
            window.hide().map_err(|e| e.to_string())
        } else {
            change_pin_lock(&window, false).and_then(|()| window.show().map_err(|e| e.to_string()))
        };
        if let Err(error) = result {
            failure = Some(error);
        }
    }
    emit_status(app, None);
    failure.map_or_else(|| Ok(String::new()), Err)
}

#[cfg(test)]
mod tests {
    use super::{
        bounds, contains_physical_point, linux_logical_bounds, xcap_point_for_display,
        PhysicalPosition, PhysicalSize,
    };
    #[test]
    fn linux_overlay_bounds_preserve_narrow_pins_and_clamp_hidpi_subpixel_edges() {
        let (pos, size) = linux_logical_bounds(
            PhysicalPosition::new(320, 430),
            PhysicalSize::new(800, 40),
            1.0,
        );
        assert_eq!((pos.x, pos.y), (320.0, 430.0));
        assert_eq!((size.width, size.height), (800.0, 40.0));

        let (hi_pos, hi_size) = linux_logical_bounds(
            PhysicalPosition::new(-1440, 211),
            PhysicalSize::new(800, 1),
            2.0,
        );
        assert_eq!((hi_pos.x, hi_pos.y), (-720.0, 106.0));
        assert_eq!((hi_size.width, hi_size.height), (400.0, 1.0));
    }
    #[test]
    fn only_current_region_returns_exact_unencoded_pixels() {
        let pixels = vec![204, 1, 44, 255, 32, 223, 1, 255];
        *super::FRAME.lock() = Some(super::Frame {
            id: 78,
            trace: super::CaptureTrace::start(),
            started: std::time::Instant::now(),
            presented: false,
            pixels: std::sync::Arc::new(super::RgbaImage::from_raw(2, 1, pixels.clone()).unwrap()),
            cursor_note: None,
        });
        assert!(super::region_image("77").is_err());
        assert_eq!(super::region_image("78").unwrap(), pixels);
        super::discard();
        assert!(super::region_image("78").is_err());
    }

    #[test]
    fn reverse_drag_hidpi_clipping_and_empty_region() {
        assert_eq!(
            bounds((3000, 2000), [0.5, 0.75, -0.1, 0.25]),
            Some((0, 500, 1500, 1000))
        );
        assert_eq!(bounds((10, 10), [0.5, 0.2, 0.5, 0.8]), None);
        assert_eq!(bounds((100, 200), [0., 0., f64::NAN, 1.]), None);
    }

    #[test]
    fn physical_monitor_bounds_match_hidpi_and_negative_secondary_origins() {
        let primary = (PhysicalPosition::new(0, 0), PhysicalSize::new(3840, 2160));
        let left = (
            PhysicalPosition::new(-1920, 180),
            PhysicalSize::new(1920, 1080),
        );
        assert!(contains_physical_point(
            primary.0,
            primary.1,
            (2400.0, 1400.0)
        ));
        assert!(!contains_physical_point(
            primary.0,
            primary.1,
            (3840.0, 2160.0)
        ));
        assert!(contains_physical_point(left.0, left.1, (-1.0, 720.0)));
        assert!(!contains_physical_point(left.0, left.1, (0.0, 720.0)));

        // Disagreement between GDK_SCALE and Xft.dpi (e.g. 1.5x or 1.75x) still lands dead-center
        // inside the target XRandR physical bounds when xcap multiplies back by xcap_scale.
        for xcap_scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            let (mx, my) = xcap_point_for_display(primary.0, primary.1, xcap_scale);
            assert!(contains_physical_point(
                primary.0,
                primary.1,
                (
                    f64::from((mx as f32 * xcap_scale) as i32),
                    f64::from((my as f32 * xcap_scale) as i32),
                ),
            ));
            let (lx, ly) = xcap_point_for_display(left.0, left.1, xcap_scale);
            assert!(contains_physical_point(
                left.0,
                left.1,
                (
                    f64::from((lx as f32 * xcap_scale) as i32),
                    f64::from((ly as f32 * xcap_scale) as i32),
                ),
            ));
        }
    }
}
