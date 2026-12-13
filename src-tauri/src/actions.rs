use super::*;
use crate::capture_timing::CaptureTrace;

pub(crate) fn sync_tray_texts(state: &AppState) -> Result<(), String> {
    if let Some(item) = state.tray_open_item.lock().as_ref() {
        item.set_text(ui_text("打开设置", "Settings…"))
            .map_err(|error| error.to_string())?;
    }
    if let Some(item) = state.unlock_pins_item.lock().as_ref() {
        item.set_text(ui_text("解锁全部贴图", "Unlock Pinned Images"))
            .map_err(|error| error.to_string())?;
    }
    if let Some(item) = state.shortcut_pause_item.lock().as_ref() {
        item.set_text(ui_text("暂停全局快捷键", "Pause Shortcuts"))
            .map_err(|error| error.to_string())?;
    }
    if let Some(item) = state.autostart_item.lock().as_ref() {
        item.set_text(ui_text("开机时静默启动", "Open quietly at login"))
            .map_err(|error| error.to_string())?;
    }
    if let Some(item) = state.tray_quit_item.lock().as_ref() {
        item.set_text(ui_text("退出", "Quit Snapshot"))
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn set_app_language(
    app: AppHandle,
    state: State<'_, AppState>,
    language: String,
) -> Result<(), String> {
    let english = language == "en";
    super::INTERFACE_ENGLISH.store(english, Ordering::Relaxed);
    sync_tray_texts(&state)?;
    let updated = {
        let mut settings = state.settings.lock();
        let changed = polish::sync_builtin_prompt(&mut settings, english);
        if changed {
            let snapshot = settings.clone();
            drop(settings);
            settings::persist_settings(&state.settings_path, &snapshot)?;
            Some(snapshot)
        } else {
            None
        }
    };
    if let Some(settings) = updated {
        settings::emit_settings(&app, &settings);
    }
    Ok(())
}

/// 托盘勾选「开机时静默启动」：在互斥锁外更新系统启动项并原子落盘，失败时自动回滚系统启动项并同步托盘状态。
pub(crate) fn toggle_autostart_from_tray(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = on_worker(app.clone(), |app, state| {
            let target = !state.settings.lock().launch_on_boot;
            settings::apply_preferences_patch(
                app,
                state,
                settings::PreferencesPatch {
                    launch_on_boot: Some(target),
                    ..Default::default()
                },
            )
            .map(|updated| updated.launch_on_boot)
        })
        .await;
        let state = app.state::<AppState>();
        let actual = state.settings.lock().launch_on_boot;
        if let Some(item) = state.autostart_item.lock().as_ref() {
            // 原生勾选项点击后会先改变外观；失败时也必须同步回真实状态。
            let _ = item.set_checked(actual);
        }
        if let Err(error) = result {
            use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
            let message = if interface_is_english() {
                "Couldn’t update your login items. Check permissions for the startup folder or registry and try again.".to_string()
            } else {
                error
            };
            app.dialog()
                .message(message)
                .title(ui_text(
                    "开机启动设置未生效",
                    "Couldn’t change opening at login",
                ))
                .kind(MessageDialogKind::Error)
                .show(|_| {});
        }
    });
}

/// 快捷菜单窗口的逻辑大小由页面按当前视图量好再告诉这里（resize_quick_menu）；
/// 这是页面还没量过时的初始值，以及防止量错的上下限
const PALETTE_EDGE: f64 = 12.0;
const PALETTE_INITIAL_SIZE: (f64, f64) = (244.0, 192.0);
const PALETTE_WIDTH_RANGE: (f64, f64) = (160.0, 760.0);
const PALETTE_HEIGHT_RANGE: (f64, f64) = (80.0, 760.0);

/// 右键桌宠：在桌宠旁边展开，往屏幕中心的方向开
#[tauri::command]
pub(crate) fn show_quick_menu(
    app: AppHandle,
    state: State<'_, AppState>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let anchor = resolve_macos_pet_interaction((x, y), pet_logical_rect(&app, &state));
    #[cfg(not(target_os = "macos"))]
    let anchor = physical_pet_interaction_point(&app, x, y);
    *state.quick_menu_anchor.lock() = anchor;
    open_palette(&app, &state, None)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn resolve_macos_pet_interaction(
    event_point: (f64, f64),
    pet_rect: Option<(f64, f64, f64, f64)>,
) -> Option<(f64, f64)> {
    let (x, y) = event_point;
    let pet_center = pet_rect.map(|(px, py, pw, ph)| (px + pw / 2.0, py + ph / 2.0));
    if !x.is_finite() || !y.is_finite() {
        return pet_center;
    }
    if x == 0.0 && y == 0.0 {
        if let Some((px, py, pw, ph)) = pet_rect {
            let near_origin = 0.0 >= px - 32.0
                && 0.0 <= px + pw + 32.0
                && 0.0 >= py - 32.0
                && 0.0 <= py + ph + 32.0;
            if !near_origin {
                return Some((px + pw / 2.0, py + ph / 2.0));
            }
        }
    }
    Some((x, y))
}

#[cfg(target_os = "macos")]
fn pet_logical_rect(app: &AppHandle, state: &AppState) -> Option<(f64, f64, f64, f64)> {
    if state.settings.lock().pet_hidden {
        return None;
    }
    let pet = app.get_webview_window("pet")?;
    if !pet.is_visible().unwrap_or(false) {
        return None;
    }
    let position = pet.outer_position().ok()?;
    let size = pet.outer_size().ok()?;
    let scale = pet.scale_factor().unwrap_or(1.0).max(0.1);
    Some((
        f64::from(position.x) / scale,
        f64::from(position.y) / scale,
        f64::from(size.width) / scale,
        f64::from(size.height) / scale,
    ))
}

/// Windows WebView2 的 `MouseEvent.screenX/screenY` 是跨混合 DPI 屏幕拼接的 DIP 坐标，
/// 单乘一个 `scale_factor` 在副屏上会落回错误的物理屏幕。优先结合原生光标物理坐标与桌宠物理外框定位：
/// - 鼠标点击桌宠时，原生光标落在桌宠外框附近，直接取原生光标的精确物理像素（兼顾桌宠跨屏骑缝点击）；
/// - 键盘菜单键触发或点击后鼠标已甩离桌宠时，回落到桌宠自身的物理中心；
/// - Wayland 下桌宠 `outer_position` 恒为虚构的 `(0, 0)` 且与 `current_monitor` 不相交时，回落到桌宠所在显示器的物理范围。
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn resolve_physical_pet_interaction(
    cursor: Option<(f64, f64)>,
    pet_rect: Option<(f64, f64, f64, f64)>,
    pet_monitor_rect: Option<(f64, f64, f64, f64)>,
    pet_scale: f64,
    fallback_dip: (f64, f64),
) -> Option<(f64, f64)> {
    let scale = if pet_scale.is_finite() && pet_scale > 0.0 {
        pet_scale.max(0.1)
    } else {
        1.0
    };
    let cursor = cursor.filter(|(cx, cy)| cx.is_finite() && cy.is_finite());
    if let Some((px, py, pw, ph)) = pet_rect.filter(|&(_, _, w, h)| w > 0.0 && h > 0.0) {
        let overlaps_pet_monitor = match pet_monitor_rect {
            Some((mx, my, mw, mh)) => px + pw > mx && px < mx + mw && py + ph > my && py < my + mh,
            None => true,
        };
        if overlaps_pet_monitor {
            let margin = 64.0 * scale;
            if let Some((cx, cy)) = cursor {
                if cx >= px - margin
                    && cx <= px + pw + margin
                    && cy >= py - margin
                    && cy <= py + ph + margin
                {
                    return Some((cx, cy));
                }
            }
            return Some((px + pw / 2.0, py + ph / 2.0));
        }
    }
    if let Some((mx, my, mw, mh)) = pet_monitor_rect.filter(|&(_, _, w, h)| w > 0.0 && h > 0.0) {
        if let Some((cx, cy)) = cursor {
            if cx >= mx && cx < mx + mw && cy >= my && cy < my + mh {
                return Some((cx, cy));
            }
        }
        return Some((mx + mw / 2.0, my + mh / 2.0));
    }
    if let Some(point) = cursor {
        return Some(point);
    }
    let (dx, dy) = fallback_dip;
    (dx.is_finite() && dy.is_finite()).then_some((dx * scale, dy * scale))
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn physical_monitor_rect(monitor: &tauri::Monitor) -> (f64, f64, f64, f64) {
    (
        f64::from(monitor.position().x),
        f64::from(monitor.position().y),
        f64::from(monitor.size().width),
        f64::from(monitor.size().height),
    )
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn native_cursor_position(app: &AppHandle) -> Option<(f64, f64)> {
    #[cfg(target_os = "linux")]
    if !os::global_coordinates_available() {
        return None;
    }
    app.cursor_position()
        .ok()
        .map(|point| (point.x, point.y))
        .filter(|(cx, cy)| cx.is_finite() && cy.is_finite())
}

#[cfg(not(target_os = "macos"))]
fn native_window_outer_rect(window: &tauri::WebviewWindow) -> Option<(f64, f64, f64, f64)> {
    #[cfg(target_os = "linux")]
    if !os::global_coordinates_available() {
        return None;
    }
    let pos = window.outer_position().ok()?;
    let size = window.outer_size().ok()?;
    Some((
        f64::from(pos.x),
        f64::from(pos.y),
        f64::from(size.width),
        f64::from(size.height),
    ))
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn physical_pet_interaction_point(
    app: &AppHandle,
    x: f64,
    y: f64,
) -> Option<(f64, f64)> {
    let cursor = native_cursor_position(app);
    let pet = app.get_webview_window("pet");
    let visible_pet = pet
        .as_ref()
        .filter(|window| window.is_visible().unwrap_or(false));
    let pet_rect = visible_pet.and_then(native_window_outer_rect);
    let pet_monitor_rect = visible_pet
        .and_then(|window| window.current_monitor().ok().flatten())
        .map(|monitor| physical_monitor_rect(&monitor));
    let scale = pet
        .as_ref()
        .and_then(|window| window.scale_factor().ok())
        .or_else(|| {
            app.get_webview_window("quick-menu")
                .and_then(|window| window.scale_factor().ok())
        })
        .unwrap_or(1.0);
    resolve_physical_pet_interaction(cursor, pet_rect, pet_monitor_rect, scale, (x, y))
}

/// 全局快捷键呼出：放在光标所在屏幕的上方居中，像系统的搜索框
pub(crate) fn show_palette_centered(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    *state.quick_menu_anchor.lock() = None;
    open_palette(app, &state, None)
}

fn pet_anchor(app: &AppHandle, state: &AppState) -> Option<(f64, f64)> {
    #[cfg(target_os = "macos")]
    {
        pet_logical_rect(app, state).map(|(px, py, pw, ph)| (px + pw / 2.0, py + ph / 2.0))
    }
    #[cfg(not(target_os = "macos"))]
    {
        if state.settings.lock().pet_hidden {
            return None;
        }
        let pet = app.get_webview_window("pet")?;
        if !pet.is_visible().unwrap_or(false) {
            return None;
        }
        let pet_rect = native_window_outer_rect(&pet);
        let pet_monitor_rect = pet
            .current_monitor()
            .ok()
            .flatten()
            .map(|monitor| physical_monitor_rect(&monitor));
        if pet_rect.is_none() && pet_monitor_rect.is_none() {
            return None;
        }
        let scale = pet.scale_factor().unwrap_or(1.0);
        resolve_physical_pet_interaction(
            None,
            pet_rect,
            pet_monitor_rect,
            scale,
            (f64::NAN, f64::NAN),
        )
    }
}

/// 快捷键选窗模式：在桌宠旁直接展开窗口选择列表（桌宠隐藏时回落到光标所在屏居中）
pub(crate) fn show_picker_at_pet(app: &AppHandle, mode: &str) -> Result<(), String> {
    let state = app.state::<AppState>();
    *state.quick_menu_anchor.lock() = pet_anchor(app, &state);
    open_palette(app, &state, Some(mode))
}

fn next_palette_show_generation() -> u64 {
    static SEQUENCE: AtomicU64 = AtomicU64::new(1);
    SEQUENCE
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            Some(current.wrapping_add(1).max(1))
        })
        .unwrap_or(1)
}

fn open_palette(app: &AppHandle, state: &AppState, mode: Option<&str>) -> Result<(), String> {
    app.get_webview_window("quick-menu")
        .ok_or_else(|| "输入框窗口不存在".to_string())?;
    // The frontend resets content and remounts the panel on palette-opened. Wait until
    // that mount reports its measured size before showing the native window.
    let generation = next_palette_show_generation();
    state
        .quick_menu_pending_show
        .store(generation, Ordering::SeqCst);
    let _ = app.emit_to("quick-menu", "palette-opened", mode);

    // If the webview is still starting, do not leave the menu permanently hidden.
    let fallback_app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = tauri::async_runtime::spawn_blocking(|| {
            thread::sleep(Duration::from_millis(160));
        })
        .await;
        let Some(state) = fallback_app.try_state::<AppState>() else {
            return;
        };
        if state
            .quick_menu_pending_show
            .compare_exchange(generation, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        if let Some(window) = fallback_app.get_webview_window("quick-menu") {
            let (width, height) = current_logical_size(&window).unwrap_or(PALETTE_INITIAL_SIZE);
            let anchor = *state.quick_menu_anchor.lock();
            if set_palette_bounds(&fallback_app, &window, anchor, width, height).is_ok() {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
    });
    Ok(())
}

fn valid_palette_logical_size(width: f64, height: f64) -> Option<(f64, f64)> {
    (width.is_finite()
        && height.is_finite()
        && width >= PALETTE_WIDTH_RANGE.0
        && height >= PALETTE_HEIGHT_RANGE.0)
        .then(|| {
            (
                width.min(PALETTE_WIDTH_RANGE.1),
                height.min(PALETTE_HEIGHT_RANGE.1),
            )
        })
}

fn current_logical_size(window: &tauri::WebviewWindow) -> Option<(f64, f64)> {
    let scale = window
        .scale_factor()
        .ok()
        .filter(|&s| s.is_finite() && s > 0.0)?;
    let size = window.inner_size().ok()?;
    valid_palette_logical_size(size.width as f64 / scale, size.height as f64 / scale)
}

/// 页面换了视图、内容变多变少（进润色、展开窗口列表）时由页面告诉窗口该多大
#[tauri::command]
pub(crate) fn resize_quick_menu(
    app: AppHandle,
    state: State<'_, AppState>,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let window = app
        .get_webview_window("quick-menu")
        .ok_or_else(|| "输入框窗口不存在".to_string())?;
    let width = width.clamp(PALETTE_WIDTH_RANGE.0, PALETTE_WIDTH_RANGE.1);
    let height = height.clamp(PALETTE_HEIGHT_RANGE.0, PALETTE_HEIGHT_RANGE.1);
    set_palette_bounds(
        &app,
        &window,
        *state.quick_menu_anchor.lock(),
        width,
        height,
    )?;
    if state.quick_menu_pending_show.swap(0, Ordering::SeqCst) != 0 {
        window.show().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn nearest_monitor_index(
    rects: &[(f64, f64, f64, f64)],
    x: f64,
    y: f64,
) -> Option<usize> {
    if !x.is_finite() || !y.is_finite() || rects.is_empty() {
        return None;
    }
    if let Some(exact) = rects
        .iter()
        .position(|&(rx, ry, rw, rh)| x >= rx && x < rx + rw && y >= ry && y < ry + rh)
    {
        return Some(exact);
    }
    rects
        .iter()
        .enumerate()
        .min_by(|(_, &(ax, ay, aw, ah)), (_, &(bx, by, bw, bh))| {
            let dist_sq = |rx: f64, ry: f64, rw: f64, rh: f64| {
                let dx = if x < rx {
                    rx - x
                } else if x > rx + rw {
                    x - (rx + rw)
                } else {
                    0.0
                };
                let dy = if y < ry {
                    ry - y
                } else if y > ry + rh {
                    y - (ry + rh)
                } else {
                    0.0
                };
                dx * dx + dy * dy
            };
            dist_sq(ax, ay, aw, ah).total_cmp(&dist_sq(bx, by, bw, bh))
        })
        .map(|(index, _)| index)
}

fn compute_palette_origin(
    anchor: Option<(f64, f64)>,
    bounds: Option<(f64, f64, f64, f64)>,
    width: f64,
    height: f64,
    edge: f64,
) -> (f64, f64) {
    let (mut px, mut py) = match anchor {
        Some((sx, sy)) => {
            // 桌宠在哪个象限，就往朝屏幕中心的那只角展开
            let (open_right, open_down) = match bounds {
                Some((mx, my, mw, mh)) => (sx < mx + mw / 2.0, sy < my + mh / 2.0),
                None => (true, true),
            };
            let px = if open_right {
                sx - edge
            } else {
                sx - width + edge
            };
            let py = if open_down {
                sy - edge
            } else {
                sy - height + edge
            };
            (px, py)
        }
        None => match bounds {
            Some((mx, my, mw, mh)) => (mx + (mw - width) / 2.0, my + mh * 0.16),
            None => (200.0, 160.0),
        },
    };
    if let Some((mx, my, mw, mh)) = bounds {
        let max_x = (mx + mw - width).max(mx);
        let max_y = (my + mh - height).max(my);
        px = px.clamp(mx, max_x);
        py = py.clamp(my, max_y);
    }
    (px, py)
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn compute_palette_physical_bounds(
    anchor: Option<(f64, f64)>,
    monitors: &[(f64, f64, f64, f64, f64)],
    cursor: Option<(f64, f64)>,
    fallback_index: Option<usize>,
    fallback_scale: f64,
    logical_width: f64,
    logical_height: f64,
) -> (
    PhysicalPosition<i32>,
    PhysicalSize<u32>,
    tauri::LogicalPosition<f64>,
) {
    let rects: Vec<(f64, f64, f64, f64)> = monitors
        .iter()
        .map(|&(x, y, w, h, _)| (x, y, w, h))
        .collect();
    let selected = match anchor {
        Some((sx, sy)) => nearest_monitor_index(&rects, sx, sy).or(fallback_index),
        None => cursor
            .and_then(|(cx, cy)| nearest_monitor_index(&rects, cx, cy))
            .or(fallback_index),
    };
    let (bounds, scale) = match selected.and_then(|index| monitors.get(index)) {
        Some(&(mx, my, mw, mh, m_scale)) => (Some((mx, my, mw, mh)), m_scale.max(0.1)),
        None => (None, fallback_scale.max(0.1)),
    };
    let width = (logical_width * scale).round().max(1.0);
    let height = (logical_height * scale).round().max(1.0);
    let (px, py) = compute_palette_origin(anchor, bounds, width, height, PALETTE_EDGE * scale);
    (
        PhysicalPosition::new(px.round() as i32, py.round() as i32),
        PhysicalSize::new(width as u32, height as u32),
        tauri::LogicalPosition::new((px / scale).round(), (py / scale).round()),
    )
}

/// 尺寸和位置放在同一次系统窗口更新里。分成 set_size + set_position 会先长一下、
/// 再挪到新位置；快捷菜单换页时，这两帧之间的空隙就会闪。
fn set_palette_bounds(
    app: &AppHandle,
    window: &tauri::WebviewWindow,
    anchor: Option<(f64, f64)>,
    logical_width: f64,
    logical_height: f64,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let (position, size, _) =
            palette_physical_bounds(app, window, anchor, logical_width, logical_height);
        os::set_window_bounds(window, position.x, position.y, size.width, size.height)?;
    }
    #[cfg(target_os = "macos")]
    {
        let position = macos_palette_position(app, window, anchor, logical_width, logical_height);
        window
            .set_size(LogicalSize::new(logical_width, logical_height))
            .map_err(|e| e.to_string())?;
        window.set_position(position).map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        let (_, _, logical_position) =
            palette_physical_bounds(app, window, anchor, logical_width, logical_height);
        if os::global_coordinates_available() {
            window
                .set_position(logical_position)
                .map_err(|e| e.to_string())?;
        }
        window
            .set_size(LogicalSize::new(logical_width, logical_height))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// macOS 窗口与屏幕全局坐标统一使用 CoreGraphics / AppKit 逻辑点，
/// 直接传入 LogicalPosition，避免跨 Retina / 1x 副屏移动前被旧窗口的 scale_factor 错除。
#[cfg(target_os = "macos")]
fn macos_palette_position(
    app: &AppHandle,
    window: &tauri::WebviewWindow,
    anchor: Option<(f64, f64)>,
    logical_width: f64,
    logical_height: f64,
) -> tauri::LogicalPosition<f64> {
    let monitor_logical_rect = |m: &tauri::Monitor| {
        let scale = m.scale_factor().max(0.1);
        let pos = m.position().to_logical::<f64>(scale);
        let size = m.size().to_logical::<f64>(scale);
        (pos.x, pos.y, size.width, size.height)
    };
    let logical_rects: Vec<(f64, f64, f64, f64)> = window
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(monitor_logical_rect)
        .collect();
    let lookup = |x: f64, y: f64| {
        nearest_monitor_index(&logical_rects, x, y)
            .and_then(|index| logical_rects.get(index).copied())
            .or_else(|| {
                app.monitor_from_point(x, y)
                    .ok()
                    .flatten()
                    .map(|m| monitor_logical_rect(&m))
            })
    };
    let bounds = match anchor {
        Some((lx, ly)) => lookup(lx, ly),
        None => os::cursor_position().and_then(|(x, y)| lookup(x, y)),
    }
    .or_else(|| {
        window
            .primary_monitor()
            .ok()
            .flatten()
            .map(|m| monitor_logical_rect(&m))
    });
    let (px, py) =
        compute_palette_origin(anchor, bounds, logical_width, logical_height, PALETTE_EDGE);
    tauri::LogicalPosition::new(px.round(), py.round())
}

#[cfg(not(target_os = "macos"))]
fn palette_physical_bounds(
    app: &AppHandle,
    window: &tauri::WebviewWindow,
    anchor: Option<(f64, f64)>,
    logical_width: f64,
    logical_height: f64,
) -> (
    PhysicalPosition<i32>,
    PhysicalSize<u32>,
    tauri::LogicalPosition<f64>,
) {
    let mut monitors: Vec<(f64, f64, f64, f64, f64)> = window
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .map(|m| {
            let (x, y, w, h) = physical_monitor_rect(&m);
            (x, y, w, h, m.scale_factor())
        })
        .collect();
    let primary = window.primary_monitor().ok().flatten();
    if monitors.is_empty() {
        if let Some(m) = &primary {
            let (x, y, w, h) = physical_monitor_rect(m);
            monitors.push((x, y, w, h, m.scale_factor()));
        }
    }
    let fallback_index = primary
        .as_ref()
        .map(physical_monitor_rect)
        .and_then(|(px, py, pw, ph)| {
            monitors
                .iter()
                .position(|&(x, y, w, h, _)| x == px && y == py && w == pw && h == ph)
        })
        .or_else(|| (!monitors.is_empty()).then_some(0));
    let cursor = native_cursor_position(app);
    let fallback_scale = window.scale_factor().unwrap_or(1.0);
    compute_palette_physical_bounds(
        anchor,
        &monitors,
        cursor,
        fallback_index,
        fallback_scale,
        logical_width,
        logical_height,
    )
}

#[tauri::command]
pub(crate) fn hide_quick_menu(app: AppHandle) {
    let _ = hide_quick_menu_window(&app);
}

fn hide_quick_menu_window(app: &AppHandle) -> Result<Option<tauri::WebviewWindow>, String> {
    if let Some(state) = app.try_state::<AppState>() {
        state.quick_menu_pending_show.store(0, Ordering::SeqCst);
    }
    if let Some(window) = app.get_webview_window("quick-menu") {
        if matches!(window.is_visible(), Ok(false)) {
            return Ok(None);
        }
        window.hide().map_err(|error| error.to_string())?;
        return Ok(Some(window));
    }
    Ok(None)
}

// Serialize capture work before allocating screen-sized buffers. Fast consecutive
// shortcuts keep their copy/archive order and quick markup sees the committed image.
pub(crate) static CAPTURE_ORDER: tauri::async_runtime::Mutex<()> =
    tauri::async_runtime::Mutex::const_new(());

/// 输入框里执行一个会截屏的动作：先把自己藏起来再动手，否则会截进画面里。
/// `target_id` 只对「截一个窗口」有用。失败会记进活动，主窗口的猫会播报。
#[tauri::command]
pub(crate) async fn run_action(
    app: AppHandle,
    action: String,
    target_id: Option<u32>,
) -> Result<String, String> {
    let is_capture = capture_action(&action);
    let trace = is_capture.then(CaptureTrace::start);
    let _order = capture_turn(&action).await;
    let menu = match hide_quick_menu_window(&app) {
        Ok(menu) => menu,
        Err(error) if is_capture => {
            if let Some(trace) = &trace {
                trace.finish("error");
            }
            emit_pet_failure(&app, &action);
            return Err(error);
        }
        Err(_) => None,
    };
    if let Some(trace) = &trace {
        trace.mark("menu_hide");
    }

    // 只有会读取屏幕的动作才需要在菜单消失后等待。窗口选择和其它菜单动作
    // 没必要承担这个固定开销。
    if is_capture {
        if let Some(menu) = menu {
            settle_hidden_quick_menu(menu).await;
        }
        if let Some(trace) = &trace {
            trace.mark("menu_settle");
        }
    }

    let result = perform_with_trace(&app, &action, target_id, trace.as_ref()).await;
    if let Some(trace) = &trace {
        trace.finish(if result.is_ok() { "ok" } else { "error" });
    }
    if result.is_err() && action != "polish" {
        emit_pet_failure(&app, &action);
    }
    result
}

fn capture_action(action: &str) -> bool {
    matches!(
        action,
        "capture" | "snapshot" | "region" | "fullscreen" | "scrolling"
    )
}

async fn settle_hidden_quick_menu(window: tauri::WebviewWindow) {
    #[cfg(target_os = "windows")]
    {
        let settled = tauri::async_runtime::spawn_blocking(move || os::wait_until_hidden(&window))
            .await
            .unwrap_or_else(|error| Err(error.to_string()));
        if settled.is_ok() {
            return;
        }
        // DwmFlush 不可用时宁可多等，也不能把菜单拍进截图。
    }
    #[cfg(not(target_os = "windows"))]
    let _ = window;

    let _ = tauri::async_runtime::spawn_blocking(|| {
        thread::sleep(Duration::from_millis(160));
    })
    .await;
}

pub(crate) fn emit_pet_failure(app: &AppHandle, action: &str) {
    let event = match action {
        action if capture_action(action) => "capture.failure",
        "record" => "recording.failure",
        "polish" => "polish.failure",
        _ => return,
    };
    let _ = app.emit("pet-event", event);
}

/// 第二个实例启动时把已有窗口唤到前台。
/// 这里刻意不调 center()：窗口多半已在用户摆好的位置上，没必要弹回屏幕中央。
pub(crate) fn focus_existing_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub(crate) fn show_main_window(app: AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.center();
        let _ = window.set_focus();
    }
}

/// 执行一个全局快捷键动作（由 shortcuts.rs 的按键回调调用）。
pub(crate) async fn perform(app: &AppHandle, action: &str) -> Result<String, String> {
    let state = app.state::<AppState>();
    if state.settings.lock().shortcut_pick_window {
        match action {
            "snapshot" => return show_picker_at_pet(app, "capture").map(|_| String::new()),
            "record" if !state.recorder.lock().is_busy() && !os::recording_uses_system_picker() => {
                return show_picker_at_pet(app, "record").map(|_| String::new());
            }
            _ => {}
        }
    }
    let _order = capture_turn(action).await;
    if capture_action(action) {
        if let Some(menu) = hide_quick_menu_window(app)? {
            settle_hidden_quick_menu(menu).await;
        }
    }
    let trace = capture_action(action).then(CaptureTrace::start);
    let result = perform_with_trace(app, action, None, trace.as_ref()).await;
    if let Some(trace) = &trace {
        trace.finish(if result.is_ok() { "ok" } else { "error" });
    }
    result
}

// Reserve the turn before hiding the palette. Otherwise a second shortcut
// can overtake a capture while we wait for the compositor.
async fn capture_turn(action: &str) -> Option<impl Drop> {
    if capture_action(action) || matches!(action, "markup" | "pin") {
        Some(CAPTURE_ORDER.lock().await)
    } else {
        None
    }
}

async fn perform_with_trace(
    app: &AppHandle,
    action: &str,
    target_id: Option<u32>,
    trace: Option<&CaptureTrace>,
) -> Result<String, String> {
    // Screen-wide actions have no picker of their own. Reuse the usual
    // permission recovery page and resume exactly the requested action.
    #[cfg(target_os = "macos")]
    if matches!(action, "region" | "fullscreen") && os::require_screen_capture_access().is_err() {
        return show_picker_at_pet(app, action).map(|_| String::new());
    }
    let state = app.state::<AppState>();
    match action {
        "capture" | "snapshot" => {
            let capture_app = app.clone();
            let capture_trace = trace.cloned().unwrap_or_else(CaptureTrace::start);
            // xcap/GDI、编码、缩略图和剪贴板都会阻塞，整段放到阻塞线程池，
            // 避免占住 Tauri 的异步运行时。即时快门事件仍在原图返回时立即发送。
            tauri::async_runtime::spawn_blocking(move || {
                let state = capture_app.state::<AppState>();
                capture::capture_window(capture_app.clone(), state, target_id, capture_trace)
            })
            .await
            .map_err(|error| error.to_string())?
        }
        "palette" => show_palette_centered(app).map(|_| String::new()),
        "prompts" => prompt_library::show_prompt_library(app.clone())
            .await
            .map(|_| String::new()),
        "record" => recording::recording_shortcut(app.clone())
            .await
            .map(|status| match status.phase {
                recording::RecordingPhase::Recording => status
                    .message
                    .unwrap_or_else(|| ui_text("录制已开始", "Recording started").into()),
                recording::RecordingPhase::Starting | recording::RecordingPhase::Saving => {
                    String::new()
                }
                recording::RecordingPhase::Idle => ui_text("录制已保存", "Recording saved").into(),
            }),
        "polish" => polish::polish_clipboard(app.clone(), state).await,
        "region" => on_worker(app.clone(), overlay::begin_region).await,
        "markup" => {
            let id = snapshots::latest(app.clone()).await?;
            snapshots::annotate_snapshot(app.clone(), id, None)
                .await
                .map(|_| String::new())
        }
        "pin" => {
            let id = snapshots::latest(app.clone()).await?;
            overlay::pin_snapshot(app.clone(), id)
                .await
                .map(|_| String::new())
        }
        "pins" => overlay::toggle_pins(app, false),
        "unlock-pins" => overlay::toggle_pins(app, true),
        "fullscreen" => {
            let include_cursor = state.settings.lock().include_cursor;
            let capture_trace = trace.cloned().unwrap_or_else(CaptureTrace::start);
            let capture_app = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let state = capture_app.state::<AppState>();
                let (image, name, cursor_degraded) =
                    capture::capture_fullscreen_image(include_cursor, &capture_trace)?;
                capture::finalize_capture(
                    &capture_app,
                    &state,
                    image,
                    &name,
                    // 全屏截的是整块屏幕，不属于某个应用，没有来源角标
                    None,
                    cursor_degraded,
                    capture_trace,
                )
                .map(|capture| capture.message)
            })
            .await
            .map_err(|error| error.to_string())?
        }
        // 滚动长截图只有 Linux/X11 有实现（其余平台的 SHORTCUT_ACTIONS 里也没有这一项）
        #[cfg(target_os = "linux")]
        "scrolling" => {
            let previous = state
                .tracker
                .lock()
                .previous
                .clone()
                .ok_or_else(|| "还没有上一个应用可截取".to_string())?;
            let target_id = previous.id;
            let app_id = os::app_stable_id(previous.pid);
            let image = tauri::async_runtime::spawn_blocking(move || {
                os::capture_scrolling_window(target_id)
            })
            .await
            .map_err(|error| error.to_string())??;
            capture::finalize_capture(
                app,
                &state,
                image,
                ui_text("滚动长截图", "Scrolling Screenshot"),
                app_id,
                None,
                trace.cloned().unwrap_or_else(CaptureTrace::start),
            )
            .map(|capture| capture.message)
        }
        _ => Err("未知快捷键动作".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compute_palette_origin, compute_palette_physical_bounds, nearest_monitor_index,
        resolve_macos_pet_interaction, resolve_physical_pet_interaction,
        valid_palette_logical_size, PALETTE_EDGE,
    };

    #[test]
    fn palette_origin_centers_and_flips_quadrants_inside_secondary_and_negative_monitors() {
        // macOS mixed-DPI: Primary 2x (0..1512 x 0..982), Secondary 1x on right (1512..3432 x 0..1080)
        let secondary = Some((1512.0, 0.0, 1920.0, 1080.0));
        let (cx, cy) = compute_palette_origin(None, secondary, 244.0, 256.0, PALETTE_EDGE);
        assert_eq!(cx.round() as i32, 2350);
        assert_eq!(cy.round() as i32, 173);

        // Bottom-right pet anchor on a negative-origin left display (-1920..0 x 180..1260) opens top-left
        let left_display = Some((-1920.0, 180.0, 1920.0, 1080.0));
        let (qx, qy) = compute_palette_origin(
            Some((-40.0, 1220.0)),
            left_display,
            244.0,
            256.0,
            PALETTE_EDGE,
        );
        assert_eq!(qx.round() as i32, -272);
        assert_eq!(qy.round() as i32, 976);

        // Near top-left corner clamps inside monitor bounds rather than spilling off-screen
        let (clamped_x, clamped_y) = compute_palette_origin(
            Some((-1918.0, 182.0)),
            left_display,
            244.0,
            256.0,
            PALETTE_EDGE,
        );
        assert_eq!(clamped_x, -1920.0);
        assert_eq!(clamped_y, 180.0);
    }

    #[test]
    fn physical_palette_bounds_use_target_monitor_scale_instead_of_hidden_window_scale() {
        // Primary 4K @ 200% (0..3840 x 0..2160), Right 1080p @ 100% (3840..5760 x 0..1080),
        // Left 1440p @ 150% (-2560..0 x -200..1240). Hidden quick-menu still reports stale 2.0x.
        let monitors = [
            (0.0, 0.0, 3840.0, 2160.0, 2.0),
            (3840.0, 0.0, 1920.0, 1080.0, 1.0),
            (-2560.0, -200.0, 2560.0, 1440.0, 1.5),
        ];

        // Pet in bottom-right of 1.0x secondary monitor: size and quadrant flip must use 1.0x (244x192, edge 12),
        // not the hidden window's stale 2.0x (488x384, edge 24).
        let (pos_right, size_right, logical_right) = compute_palette_physical_bounds(
            Some((5700.0, 1000.0)),
            &monitors,
            None,
            Some(0),
            2.0,
            244.0,
            192.0,
        );
        assert_eq!((size_right.width, size_right.height), (244, 192));
        assert_eq!((pos_right.x, pos_right.y), (5468, 820));
        assert_eq!((logical_right.x, logical_right.y), (5468.0, 820.0));

        // Linux GDK mixed-DPI: Primary 2x (0..3840 physical = 0..1920 logical), Secondary 1x (1920..3840).
        // Moving from 1x Secondary back to 2x Primary must emit LogicalPosition in Primary's GDK logical space
        // (1618, 820) rather than PhysicalPosition (3236, 1640) divided by hidden window's stale 1x scale.
        let (_, size_primary_2x, logical_primary_2x) = compute_palette_physical_bounds(
            Some((3700.0, 2000.0)),
            &monitors,
            None,
            Some(0),
            1.0,
            244.0,
            192.0,
        );
        assert_eq!((size_primary_2x.width, size_primary_2x.height), (488, 384));
        assert_eq!(
            (logical_primary_2x.x, logical_primary_2x.y),
            (1618.0, 820.0)
        );

        // Centered shortcut on 1.5x negative-origin left monitor while hidden window is on 1.0x/2.0x:
        // size must be 244*1.5 = 366 x 192*1.5 = 288, centered inside -2560..0.
        let (pos_left, size_left, _) = compute_palette_physical_bounds(
            None,
            &monitors,
            Some((-1200.0, 400.0)),
            Some(0),
            2.0,
            244.0,
            192.0,
        );
        assert_eq!((size_left.width, size_left.height), (366, 288));
        assert_eq!(pos_left.x, -1463);
        assert_eq!(pos_left.y, 30);

        // Slightly overhanging transparent pet anchor (-6, 500) snaps to nearest monitor and stays clamped.
        let single = [(0.0, 0.0, 1920.0, 1080.0, 1.0)];
        let (pos_overhang, size_overhang, _) = compute_palette_physical_bounds(
            Some((-6.0, 500.0)),
            &single,
            None,
            Some(0),
            1.0,
            244.0,
            192.0,
        );
        assert_eq!((size_overhang.width, size_overhang.height), (244, 192));
        assert_eq!(pos_overhang.x, 0);
        assert_eq!(pos_overhang.y, 488);

        // Unmapped 0x0 / 1x1 hidden WebView sizes fall back to PALETTE_INITIAL_SIZE instead of 1x1.
        assert_eq!(valid_palette_logical_size(0.0, 0.0), None);
        assert_eq!(valid_palette_logical_size(1.0, 1.0), None);
        assert_eq!(
            valid_palette_logical_size(244.0, 192.0),
            Some((244.0, 192.0))
        );
        assert_eq!(
            valid_palette_logical_size(900.0, 900.0),
            Some((760.0, 760.0))
        );
    }

    #[test]
    fn pet_interaction_resolves_native_physical_coords_across_stitched_dip_keyboard_and_wayland() {
        // Windows mixed-DPI: Primary 4K @ 200% (0..3840), Secondary 1080p @ 100% (3840..5760).
        // Pet at physical (4200, 300, 120, 120) on Secondary; WebView2 reports stitched DIP screenX=2250.
        let secondary_monitor = Some((3840.0, 0.0, 1920.0, 1080.0));
        let pet_on_secondary = Some((4200.0, 300.0, 120.0, 120.0));
        assert_eq!(
            resolve_physical_pet_interaction(
                Some((4250.0, 340.0)),
                pet_on_secondary,
                secondary_monitor,
                1.0,
                (2250.0, 340.0),
            ),
            Some((4250.0, 340.0))
        );

        // Keyboard Shift+F10 context menu while cursor is parked on Primary (900, 500):
        // falls back to Pet's physical center on Secondary rather than jumping to Primary.
        assert_eq!(
            resolve_physical_pet_interaction(
                Some((900.0, 500.0)),
                pet_on_secondary,
                secondary_monitor,
                1.0,
                (0.0, 0.0),
            ),
            Some((4260.0, 360.0))
        );

        // Wayland: native_cursor_position / native_window_outer_rect filter out Tao's dummy Ok((0, 0))
        // values and resolve directly from current_monitor even when current_monitor starts at (0, 0).
        assert_eq!(
            resolve_physical_pet_interaction(
                None,
                None,
                Some((0.0, 0.0, 1920.0, 1080.0)),
                1.0,
                (0.0, 0.0),
            ),
            Some((960.0, 540.0))
        );
        assert_eq!(
            resolve_physical_pet_interaction(
                None,
                Some((0.0, 0.0, 120.0, 120.0)),
                Some((1920.0, 0.0, 3840.0, 2160.0)),
                2.0,
                (0.0, 0.0),
            ),
            Some((3840.0, 1080.0))
        );

        // macOS keyboard/VoiceOver contextmenu (0, 0) when pet is far from origin falls back to pet center.
        assert_eq!(
            resolve_macos_pet_interaction((0.0, 0.0), Some((1200.0, 600.0, 80.0, 80.0))),
            Some((1240.0, 640.0))
        );
        assert_eq!(
            resolve_macos_pet_interaction((1620.0, 340.0), Some((1600.0, 300.0, 80.0, 80.0))),
            Some((1620.0, 340.0))
        );

        // Half-open boundary x == 3840 belongs to right monitor (index 1), not primary (index 0).
        let rects = [(0.0, 0.0, 3840.0, 2160.0), (3840.0, 0.0, 1920.0, 1080.0)];
        assert_eq!(nearest_monitor_index(&rects, 3840.0, 100.0), Some(1));
        assert_eq!(nearest_monitor_index(&rects, f64::NAN, 100.0), None);
        assert_eq!(nearest_monitor_index(&[], 100.0, 100.0), None);
    }
}
