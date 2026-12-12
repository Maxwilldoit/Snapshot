use super::*;
use crate::capture_timing::CaptureTrace;

#[cfg(target_os = "windows")]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER,
};

pub(crate) fn sync_tray_texts(state: &AppState) -> Result<(), String> {
    if let Some(item) = state.tray_open_item.lock().as_ref() {
        item.set_text(ui_text("打开设置", "Settings…"))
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
    let anchor = (x, y);
    #[cfg(not(target_os = "macos"))]
    let anchor = {
        let scale = app
            .get_webview_window("pet")
            .and_then(|window| window.scale_factor().ok())
            .or_else(|| {
                app.get_webview_window("quick-menu")
                    .and_then(|window| window.scale_factor().ok())
            })
            .unwrap_or(1.0);
        (x * scale, y * scale)
    };
    *state.quick_menu_anchor.lock() = Some(anchor);
    open_palette(&app, &state, None)
}

/// 全局快捷键呼出：放在光标所在屏幕的上方居中，像系统的搜索框
pub(crate) fn show_palette_centered(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    *state.quick_menu_anchor.lock() = None;
    open_palette(app, &state, None)
}

fn pet_anchor(app: &AppHandle, state: &AppState) -> Option<(f64, f64)> {
    if state.settings.lock().pet_hidden {
        return None;
    }
    let pet = app.get_webview_window("pet")?;
    if !pet.is_visible().unwrap_or(false) {
        return None;
    }
    let position = pet.outer_position().ok()?;
    let size = pet.outer_size().ok()?;
    let cx = position.x as f64 + size.width as f64 / 2.0;
    let cy = position.y as f64 + size.height as f64 / 2.0;
    #[cfg(target_os = "macos")]
    {
        let scale = pet.scale_factor().unwrap_or(1.0).max(0.1);
        Some((cx / scale, cy / scale))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Some((cx, cy))
    }
}

/// 快捷键选窗模式：在桌宠旁直接展开窗口选择列表（桌宠隐藏时回落到光标所在屏居中）
pub(crate) fn show_picker_at_pet(app: &AppHandle, mode: &str) -> Result<(), String> {
    let state = app.state::<AppState>();
    *state.quick_menu_anchor.lock() = pet_anchor(app, &state);
    open_palette(app, &state, Some(mode))
}

fn open_palette(app: &AppHandle, state: &AppState, mode: Option<&str>) -> Result<(), String> {
    app.get_webview_window("quick-menu")
        .ok_or_else(|| "输入框窗口不存在".to_string())?;
    // The frontend resets content and remounts the panel on palette-opened. Wait until
    // that mount reports its measured size before showing the native window.
    state.quick_menu_pending_show.store(true, Ordering::SeqCst);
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
        if !state.quick_menu_pending_show.swap(false, Ordering::SeqCst) {
            return;
        }
        if let Some(window) = fallback_app.get_webview_window("quick-menu") {
            let (width, height) = current_logical_size(&window).unwrap_or(PALETTE_INITIAL_SIZE);
            let anchor = *state.quick_menu_anchor.lock();
            if position_palette(&fallback_app, &window, anchor, width, height).is_ok() {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
    });
    Ok(())
}

fn current_logical_size(window: &tauri::WebviewWindow) -> Option<(f64, f64)> {
    let scale = window.scale_factor().ok()?;
    let size = window.inner_size().ok()?;
    Some((size.width as f64 / scale, size.height as f64 / scale))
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
    if state.quick_menu_pending_show.swap(false, Ordering::SeqCst) {
        window.show().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn monitor_at(window: &tauri::WebviewWindow, sx: f64, sy: f64) -> Option<tauri::Monitor> {
    window.available_monitors().ok().and_then(|monitors| {
        monitors.into_iter().find(|monitor| {
            let position = monitor.position();
            let size = monitor.size();
            sx >= position.x as f64
                && sx < (position.x + size.width as i32) as f64
                && sy >= position.y as f64
                && sy < (position.y + size.height as i32) as f64
        })
    })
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

fn position_palette(
    app: &AppHandle,
    window: &tauri::WebviewWindow,
    anchor: Option<(f64, f64)>,
    logical_width: f64,
    logical_height: f64,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        window
            .set_position(macos_palette_position(
                app,
                window,
                anchor,
                logical_width,
                logical_height,
            ))
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        window
            .set_position(palette_position(
                app,
                window,
                anchor,
                logical_width,
                logical_height,
            )?)
            .map_err(|e| e.to_string())
    }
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
        let position = palette_position(app, window, anchor, logical_width, logical_height)?;
        let scale = window.scale_factor().unwrap_or(1.0);
        let width = (logical_width * scale).round().max(1.0) as i32;
        let height = (logical_height * scale).round().max(1.0) as i32;
        let hwnd = window.hwnd().map_err(|e| e.to_string())?.0;
        let updated = unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                position.x,
                position.y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOZORDER,
            )
        };
        if updated == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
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
        let position = palette_position(app, window, anchor, logical_width, logical_height)?;
        window
            .set_size(LogicalSize::new(logical_width, logical_height))
            .map_err(|e| e.to_string())?;
        window.set_position(position).map_err(|e| e.to_string())?;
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
    let monitor = match anchor {
        Some((lx, ly)) => app.monitor_from_point(lx, ly).ok().flatten(),
        None => os::cursor_position()
            .and_then(|(x, y)| app.monitor_from_point(x, y).ok().flatten())
            .or_else(|| window.primary_monitor().ok().flatten()),
    };
    let bounds = monitor.map(|m| {
        let scale = m.scale_factor().max(0.1);
        let pos = m.position().to_logical::<f64>(scale);
        let size = m.size().to_logical::<f64>(scale);
        (pos.x, pos.y, size.width, size.height)
    });
    let (px, py) =
        compute_palette_origin(anchor, bounds, logical_width, logical_height, PALETTE_EDGE);
    tauri::LogicalPosition::new(px.round(), py.round())
}

#[cfg(not(target_os = "macos"))]
fn palette_position(
    app: &AppHandle,
    window: &tauri::WebviewWindow,
    anchor: Option<(f64, f64)>,
    logical_width: f64,
    logical_height: f64,
) -> Result<PhysicalPosition<i32>, String> {
    let scale = window.scale_factor().unwrap_or(1.0);
    let width = logical_width * scale;
    let height = logical_height * scale;
    let monitor = match anchor {
        Some((sx, sy)) => monitor_at(window, sx, sy),
        None => app
            .cursor_position()
            .ok()
            .and_then(|point| monitor_at(window, point.x, point.y))
            .or_else(|| window.primary_monitor().ok().flatten()),
    };
    let bounds = monitor.map(|m| {
        (
            m.position().x as f64,
            m.position().y as f64,
            m.size().width as f64,
            m.size().height as f64,
        )
    });
    let (px, py) = compute_palette_origin(anchor, bounds, width, height, PALETTE_EDGE * scale);
    Ok(PhysicalPosition::new(px.round() as i32, py.round() as i32))
}

#[tauri::command]
pub(crate) fn hide_quick_menu(app: AppHandle) {
    let _ = hide_quick_menu_window(&app);
}

fn hide_quick_menu_window(app: &AppHandle) -> Result<Option<tauri::WebviewWindow>, String> {
    if let Some(state) = app.try_state::<AppState>() {
        state.quick_menu_pending_show.store(false, Ordering::SeqCst);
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
            .map(|status| {
                if status.active {
                    status
                        .message
                        .unwrap_or_else(|| ui_text("录制已开始", "Recording started").into())
                } else if status.transitioning {
                    String::new()
                } else {
                    ui_text("录制已保存", "Recording saved").into()
                }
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
        "pins" => overlay::toggle_pins(app),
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
        }
        _ => Err("未知快捷键动作".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::{compute_palette_origin, PALETTE_EDGE};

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
}
