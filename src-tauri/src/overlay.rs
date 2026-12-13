//! Transient windows. A frozen frame belongs to exactly one region picker.
//! Pins use the existing immutable media URL and never duplicate the image on disk.
use super::*;
use crate::capture_timing::CaptureTrace;
use tauri::{WebviewUrl, WebviewWindow, WebviewWindowBuilder};

struct Frame {
    label: String,
    pixels: Arc<RgbaImage>,
    cursor_note: Option<String>,
}

static FRAME: Mutex<Option<Frame>> = Mutex::new(None);
static SEQUENCE: AtomicU64 = AtomicU64::new(1);
static OPENING: Mutex<()> = Mutex::new(());

fn overlay(app: &AppHandle, label: &str, transparent: bool) -> Result<WebviewWindow, String> {
    WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .visible(false)
        .decorations(false)
        .transparent(transparent)
        .always_on_top(true)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .build()
        .map_err(|e| e.to_string())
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
        let scale = display.scale_factor();
        let logical_size = size.to_logical::<f64>(scale);
        if !os::global_coordinates_available() {
            // Wayland owns placement. The compositor can still support manual drag.
            return window.set_size(logical_size);
        }
        window.set_position(position.to_logical::<f64>(scale))?;
        window.set_size(logical_size)
    }
}

pub(crate) fn begin_region(app: &AppHandle, state: &AppState) -> Result<String, String> {
    let Some(_opening) = OPENING.try_lock() else {
        return Ok(String::new());
    };
    if FRAME.lock().is_some() {
        return Ok(String::new());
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
    let (pixels, _, cursor_note) =
        capture::capture_monitor_image(monitor, cursor, &CaptureTrace::start())?;
    let label = format!("region-{}", SEQUENCE.fetch_add(1, Ordering::Relaxed));
    *FRAME.lock() = Some(Frame {
        label: label.clone(),
        pixels: Arc::new(pixels),
        cursor_note,
    });
    let result = overlay(app, &label, false).and_then(|window| {
        if let Err(e) = place(&window, &display, *display.position(), *display.size()) {
            let _ = window.destroy();
            return Err(e.to_string());
        }
        Ok(String::new())
    });
    if result.is_err() {
        discard(&label);
    }
    result
}

pub(crate) fn region_image(label: &str) -> Result<Vec<u8>, String> {
    let image = FRAME
        .lock()
        .as_ref()
        .filter(|frame| frame.label == label)
        .map(|f| f.pixels.clone())
        .ok_or("截图尚未加载完成")?;
    // The preview is never stored. Skip expensive adaptive filtering of a
    // whole display. The final crop still uses the normal archive encoder.
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::ImageEncoder;
    let mut bytes = Vec::new();
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::NoFilter)
        .write_image(
            &image,
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| format!("编码图像失败：{e}"))?;
    Ok(bytes)
}
pub(crate) fn discard(label: &str) {
    let mut current = FRAME.lock();
    if current.as_ref().is_some_and(|f| f.label == label) {
        *current = None;
    }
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

#[tauri::command]
pub(crate) async fn finish_region(
    app: AppHandle,
    window: WebviewWindow,
    coords: [f64; 4],
) -> Result<String, String> {
    let (frame, (x, y, w, h)) = {
        let mut current = FRAME.lock();
        let frame = current
            .as_ref()
            .filter(|f| f.label == window.label())
            .ok_or("截图尚未加载完成")?;
        let rect = bounds(frame.pixels.dimensions(), coords).ok_or("截取结果为空图像")?;
        (current.take().unwrap(), rect)
    };
    let _ = window.hide();
    let _order = actions::CAPTURE_ORDER.lock().await;
    let label = window.label().to_owned();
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
    if let Some(win) = app.get_webview_window(&label) {
        let _ = win.destroy();
    }
    if result.is_err() {
        let _ = app.emit("pet-event", "capture.failure");
    }
    result
}

#[tauri::command]
pub(crate) fn show_overlay(window: WebviewWindow) -> Result<(), String> {
    let is_pin = window.label().starts_with("pin-");
    if !is_pin && !window.label().starts_with("region-") {
        return Err("未知快捷键动作".into());
    }
    window
        .show()
        .and_then(|_| window.set_focus())
        .map_err(|e| e.to_string())?;
    if is_pin {
        emit_status(window.app_handle(), None);
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn pin_snapshot(app: AppHandle, id: String) -> Result<(), String> {
    on_worker(app, move |app, state| {
        let record = snapshots::find_record(state, &id)?;
        let label = format!("pin-{id}");
        if let Some(window) = app.get_webview_window(&label) {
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
        let window = overlay(app, &label, true)?;
        let x = area.position.x + area.size.width.saturating_sub(w) as i32 / 2;
        let y = area.position.y + area.size.height.saturating_sub(h) as i32 / 2;
        if let Err(e) = place(
            &window,
            &monitor,
            PhysicalPosition::new(x, y),
            PhysicalSize::new(w, h),
        ) {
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

fn status_value(app: &AppHandle, excluding: Option<&str>) -> Value {
    let windows = pins(app, excluding);
    json!({"pinned":!windows.is_empty(),"visible":windows.iter().any(|w|w.is_visible().unwrap_or(false))})
}

pub(crate) fn emit_status(app: &AppHandle, excluding: Option<&str>) {
    let _ = app.emit("overlays-changed", status_value(app, excluding));
}

#[tauri::command]
pub(crate) fn overlay_status(app: AppHandle) -> Value {
    status_value(&app, None)
}

pub(crate) fn toggle_pins(app: &AppHandle) -> Result<String, String> {
    let windows = pins(app, None);
    let hide = windows.iter().any(|w| w.is_visible().unwrap_or(false));
    for w in windows {
        (if hide { w.hide() } else { w.show() }).map_err(|e| e.to_string())?;
    }
    emit_status(app, None);
    Ok(String::new())
}

#[cfg(test)]
mod tests {
    use super::{
        bounds, contains_physical_point, xcap_point_for_display, PhysicalPosition, PhysicalSize,
    };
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
