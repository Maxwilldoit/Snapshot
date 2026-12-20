use super::*;
use crate::capture_timing::CaptureTrace;

/// 把 RGBA 位图编码成 PNG 字节（剪贴板、应用图标用）。
#[cfg(not(all(feature = "lite", target_os = "macos")))]
pub(crate) fn encode_png(image: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .map_err(|error| format!("编码图像失败：{error}"))?;
    Ok(bytes)
}

/// 截一个窗口（不传就是前台窗口）。快捷键和输入框都经 `actions` 调到这里
pub(crate) fn capture_window(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Option<u32>,
    trace: CaptureTrace,
) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    os::require_screen_capture_access()?;
    let used_previous = id.is_none();
    let target_id = id
        .or_else(|| {
            state
                .tracker
                .lock()
                .previous
                .as_ref()
                .map(|window| window.id)
        })
        .ok_or_else(|| "还没有上一个应用可截取".to_string())?;
    trace.mark("target_resolve");
    #[cfg(target_os = "windows")]
    if let Some(main) = tracker::own_main_window(&app, target_id) {
        trace.mark("window_enum");
        if main.is_minimized().map_err(|error| error.to_string())? {
            os::restore_minimized(target_id)?;
            trace.mark("window_restore");
        }
        let hwnd = target_id as isize;
        let (x, y, width, height) = os::capture_own_window_bounds(hwnd)?;
        let area = Some(Area {
            x,
            y,
            width,
            height,
        });
        trace.mark("window_metadata");
        let include_cursor = state.settings.lock().include_cursor;
        let (image, cursor_degraded) =
            capture_area(include_cursor, area, "窗口", &trace, || {
                os::capture_own_window(hwnd)
            })?;
        let app_id = os::app_stable_id(std::process::id());
        return finalize_capture(
            &app,
            &state,
            image,
            "snapshot",
            app_id,
            cursor_degraded,
            trace,
        )
        .map(|capture| capture.message);
    }
    #[cfg(target_os = "macos")]
    {
        // 独立窗口采集不依赖 xcap 的 on-screen 列表或台前调度的缩略图矩形，
        // 也不还原/激活后台应用。来源应用标识直接取自被截窗口所属进程，避免误标为上一个前台应用。
        let include_cursor = state.settings.lock().include_cursor;
        let captured =
            os::capture_window_image(target_id, include_cursor).inspect_err(|error| {
                if used_previous && error == "目标窗口已经关闭" {
                    tracker::evict_closed_window(&app, &state.tracker, target_id);
                }
            })?;
        trace.mark("engine_capture_screencapturekit");
        let app_id = captured
            .bundle_id
            .or_else(|| captured.pid.and_then(os::app_stable_id));
        finalize_capture(
            &app,
            &state,
            captured.image,
            &captured.app_name,
            app_id,
            None,
            trace,
        )
        .map(|capture| capture.message)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let window = Window::all()
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|window| window.id().ok() == Some(target_id))
            .ok_or_else(|| {
                if used_previous {
                    tracker::evict_closed_window(&app, &state.tracker, target_id);
                }
                "目标窗口已经关闭".to_string()
            })?;
        trace.mark("window_enum");
        if window.is_minimized().unwrap_or(false) {
            os::restore_minimized(target_id)?;
            trace.mark("window_restore");
        }
        let app_name = window
            .app_name()
            .unwrap_or_else(|_| crate::ui_text("应用", "App").into());
        let include_cursor = state.settings.lock().include_cursor;
        let area = match (window.x(), window.y(), window.width(), window.height()) {
            (Ok(x), Ok(y), Ok(width), Ok(height)) => Some(Area {
                x,
                y,
                width,
                height,
            }),
            _ => None,
        };
        trace.mark("window_metadata");
        let (image, cursor_degraded) =
            capture_area(include_cursor, area, "窗口", &trace, || {
                window
                    .capture_image()
                    .map_err(|error| format!("截取失败：{error}"))
            })?;
        let app_id = window.pid().ok().and_then(os::app_stable_id);
        finalize_capture(
            &app,
            &state,
            image,
            &app_name,
            app_id,
            cursor_degraded,
            trace,
        )
        .map(|capture| capture.message)
    }
}

/// 一块屏幕区域（窗口或显示器）在屏幕上的位置与逻辑尺寸
pub(crate) struct Area {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: u32,
    /// 只有 Linux 让 ffmpeg 按矩形抓时要用；Windows/macOS 合成光标只需宽度换算缩放
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) height: u32,
}

/// 截一块区域；开了「包含光标」就交给平台把光标带上。
///
/// 各平台带光标的办法不同（Windows/macOS 截完再按热点合成，Linux 让 ffmpeg 直接带光标抓），
/// 但失败了都退回不带光标的截图，并把原因拼进成功提示，不让用户以为开关生效了。
fn capture_area(
    include_cursor: bool,
    area: Option<Area>,
    what: &str,
    trace: &CaptureTrace,
    capture: impl FnOnce() -> Result<RgbaImage, String>,
) -> Result<(RgbaImage, Option<String>), String> {
    if !include_cursor {
        let image = capture()?;
        trace.mark("engine_capture");
        return Ok((image, None));
    }
    let Some(area) = area else {
        let note = cursor_degrade_note(&format!("无法读取{what}几何，已回退无光标截图"));
        let image = capture()?;
        trace.mark("engine_capture");
        return Ok((image, Some(note)));
    };
    let (image, failure) = os::capture_with_cursor(&area, capture)?;
    trace.mark("engine_capture_with_cursor");
    Ok((image, failure.map(|error| cursor_degrade_note(&error))))
}

/// 把光标合成失败的原因压成短中文，附在截图成功 toast 后。
fn cursor_degrade_note(error: &str) -> String {
    if interface_is_english() {
        return " The pointer couldn’t be included.".into();
    }
    let head = error.split(" / ").next().unwrap_or(error).trim();
    let short: String = head.chars().take(48).collect();
    let ellipsis = if head.chars().count() > 48 { "…" } else { "" };
    format!("（未能包含鼠标光标：{short}{ellipsis}）")
}

pub(crate) struct Captured {
    pub(crate) message: String,
    pub(crate) snapshot_id: Option<String>,
}

/// 统一收尾：存入历史、放进剪贴板，并给出闪烁/音效提示。
/// `cursor_degraded`：Linux 带光标静帧失败后回退时的说明，会拼进成功文案。
pub(crate) fn finalize_capture(
    app: &AppHandle,
    state: &AppState,
    image: RgbaImage,
    app_name: &str,
    app_id: Option<String>,
    cursor_degraded: Option<String>,
    trace: CaptureTrace,
) -> Result<Captured, String> {
    if image.width() == 0 || image.height() == 0 {
        return Err("截取结果为空图像".into());
    }
    let settings = state.settings.lock().clone();

    // 原图已经成功拿到，立即通知主窗口播放快门反馈，不等待编码、历史或剪贴板。
    let _ = app.emit_to(
        "main",
        "capture-shot",
        json!({
            "shotId": trace.shot_id(),
            "startedAtMs": trace.started_at_ms(),
            "sentAtMs": now_millis(),
            "trace": trace.enabled(),
            "shutterSound": settings.shutter_sound,
            "customSoundPath": settings.custom_sound_path,
        }),
    );
    trace.mark_capture_ready();

    // Borrow the original pixels. Even if copying fails, always attempt the archive.
    #[cfg(feature = "lite")]
    let copied = clipboard::copy_image(&image);
    #[cfg(not(feature = "lite"))]
    let copied = clipboard_history::copy_snapshot_to_clipboard(&image);
    trace.mark("clipboard");
    let snapshot_id =
        match snapshots::store_snapshot_traced(app, state, &image, app_name, app_id, &trace) {
            Ok(record) => {
                let _ = app.emit("snapshots-changed", &record);
                Some(record.id)
            }
            Err(error) => {
                eprintln!("snapshot: could not save snapshot for {app_name}: {error}");
                #[cfg(not(feature = "lite"))]
                if copied.is_ok() && os::clipboard_history_supported() {
                    clipboard_history::record_unarchived(app, state, image);
                }
                None
            }
        };
    copied?;
    let _ = app.emit("pet-event", "capture.success");
    let suffix = cursor_degraded.unwrap_or_default();
    let message = match (interface_is_english(), snapshot_id.is_some()) {
        (true, true) => format!("Copied {app_name} and saved it to History.{suffix}"),
        (true, false) => format!("Copied {app_name}, but couldn’t save it to History.{suffix}"),
        (false, true) => format!("已复制 {app_name} 并存入历史{suffix}"),
        (false, false) => format!("已复制 {app_name}（未能存入历史）{suffix}"),
    };
    Ok(Captured {
        message,
        snapshot_id,
    })
}

pub(crate) struct AnnotateSession {
    id: u64,
    source: snapshots::SnapshotSource,
    closing_after_save: bool,
}

fn next_annotate_session_id() -> u64 {
    static SEQUENCE: AtomicU64 = AtomicU64::new(1);
    SEQUENCE.fetch_add(1, Ordering::Relaxed)
}

fn editor_to_focus(
    current: &Option<AnnotateSession>,
    replacing: Option<u64>,
) -> Result<Option<&AnnotateSession>, String> {
    if let Some(id) = replacing {
        active_session(current, id)?;
        return Ok(None);
    }
    // A successful save is followed by a short confirmation animation. An
    // external reopen needs a fresh URL and ID before the old close arrives.
    Ok(current
        .as_ref()
        .filter(|session| !session.closing_after_save))
}

pub(crate) fn open_annotate_window(
    app: &AppHandle,
    state: &AppState,
    source: snapshots::SnapshotSource,
    replacing: Option<u64>,
) -> Result<(), String> {
    let window = configured_window(app, "annotate")?;
    let (width_px, height_px) = (source.record.width, source.record.height);
    let (session_id, previous) = {
        let mut current = state.annotate_session.lock();
        if let Some(existing) = editor_to_focus(&current, replacing)? {
            let changed = existing.source.record.id != source.record.id;
            drop(current);
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
            if changed {
                window
                    .emit("markup-request", &source.record.id)
                    .map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        let id = next_annotate_session_id();
        let previous = current.replace(AnnotateSession {
            id,
            source,
            closing_after_save: false,
        });
        (id, previous)
    };
    let monitor = annotate_target_monitor(app, &window, replacing.is_some());
    let scale = monitor
        .as_ref()
        .map(|monitor| monitor.scale_factor())
        .unwrap_or_else(|| window.scale_factor().unwrap_or(1.0))
        .max(0.1);
    let work_area = monitor.as_ref().map(|monitor| monitor.work_area().size);
    let (width, height) = annotate_window_logical_size(
        width_px,
        height_px,
        scale,
        work_area.map_or(1200, |size| size.width),
        work_area.map_or(800, |size| size.height),
    );
    let _ = window.unminimize();
    let _ = window.unmaximize();
    if let Some(monitor) = monitor {
        let area = monitor.work_area();
        #[cfg(target_os = "windows")]
        {
            let _ = os::place_decorated_window(
                &window,
                (
                    area.position.x,
                    area.position.y,
                    area.size.width,
                    area.size.height,
                ),
                width,
                height,
                scale,
            );
        }
        #[cfg(target_os = "macos")]
        {
            let (x, y) = centered_work_area_origin(
                (
                    area.position.x,
                    area.position.y,
                    area.size.width,
                    area.size.height,
                ),
                (
                    (width * scale).round().max(1.0) as u32,
                    (height * scale).round().max(1.0) as u32,
                ),
            );
            // AppKit NSWindow 以左下角为 frame 原点：先定逻辑尺寸再设定顶左逻辑坐标，
            // 否则后调 set_size 会保持底边不动而导致顶边竖直偏移。
            let _ = window.set_size(LogicalSize::new(width, height));
            let _ = window.set_position(tauri::LogicalPosition::new(
                (f64::from(x) / scale).round(),
                (f64::from(y) / scale).round(),
            ));
        }
        #[cfg(target_os = "linux")]
        {
            let (x, y) = centered_work_area_origin(
                (
                    area.position.x,
                    area.position.y,
                    area.size.width,
                    area.size.height,
                ),
                (
                    (width * scale).round().max(1.0) as u32,
                    (height * scale).round().max(1.0) as u32,
                ),
            );
            if os::global_coordinates_available() {
                let _ = window.set_position(tauri::LogicalPosition::new(
                    (f64::from(x) / scale).round(),
                    (f64::from(y) / scale).round(),
                ));
            }
            let _ = window.set_size(LogicalSize::new(width, height));
        }
    } else {
        let _ = window.set_size(LogicalSize::new(width, height));
        let _ = window.center();
    }
    if let Err(error) = window.show().and_then(|()| window.set_focus()) {
        let mut current = state.annotate_session.lock();
        if current.as_ref().map(|s| s.id) == Some(session_id) {
            *current = previous;
        }
        return Err(error.to_string());
    }
    // The editor reads its replacement session on command completion. Only
    // an externally opened document needs to wake the window with an event.
    if replacing.is_none() {
        let _ = window.emit("annotate-ready", ());
    }
    Ok(())
}

pub(crate) fn centered_work_area_origin(
    (work_x, work_y, work_width, work_height): (i32, i32, u32, u32),
    (outer_width, outer_height): (u32, u32),
) -> (i32, i32) {
    let dx = (i64::from(work_width) - i64::from(outer_width)).max(0) / 2;
    let dy = (i64::from(work_height) - i64::from(outer_height)).max(0) / 2;
    (
        (i64::from(work_x) + dx).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        (i64::from(work_y) + dy).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
    )
}

fn cursor_monitor(app: &AppHandle, window: &tauri::WebviewWindow) -> Option<tauri::Monitor> {
    #[cfg(target_os = "macos")]
    let point = os::cursor_position()?;
    #[cfg(not(target_os = "macos"))]
    let point = actions::native_cursor_position(app)?;

    let monitors = window.available_monitors().unwrap_or_default();
    #[cfg(target_os = "macos")]
    let rects: Vec<(f64, f64, f64, f64)> = monitors
        .iter()
        .map(|m| {
            let scale = m.scale_factor().max(0.1);
            let pos = m.position().to_logical::<f64>(scale);
            let size = m.size().to_logical::<f64>(scale);
            (pos.x, pos.y, size.width, size.height)
        })
        .collect();
    #[cfg(not(target_os = "macos"))]
    let rects: Vec<(f64, f64, f64, f64)> = monitors
        .iter()
        .map(actions::physical_monitor_rect)
        .collect();
    actions::nearest_monitor_index(&rects, point.0, point.1)
        .and_then(|index| monitors.into_iter().nth(index))
        .or_else(|| app.monitor_from_point(point.0, point.1).ok().flatten())
}

fn annotate_target_monitor(
    app: &AppHandle,
    window: &tauri::WebviewWindow,
    keep_current: bool,
) -> Option<tauri::Monitor> {
    if keep_current {
        window
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| cursor_monitor(app, window))
            .or_else(|| window.primary_monitor().ok().flatten())
    } else {
        cursor_monitor(app, window)
            .or_else(|| window.current_monitor().ok().flatten())
            .or_else(|| window.primary_monitor().ok().flatten())
    }
}

/// 截图尺寸是物理像素，窗口尺寸是逻辑像素。按 DPI 换算后再限制到工作区，
/// 否则高分屏上大图会把工具栏推到屏幕外。放不下时按图片比例整体缩小，
/// 窗口和画布同比例，不会一边贴紧、另一边留出大片空白。
/// 前端：52px 工具栏（macOS 上红黄绿叠在里面）+ 画布四周各 16px。
fn annotate_window_logical_size(
    image_width: u32,
    image_height: u32,
    scale: f64,
    work_width: u32,
    work_height: u32,
) -> (f64, f64) {
    const MIN_WIDTH: f64 = 720.0; // 工具栏（工具、颜色、撤销、导出）一行放得下
    const MIN_HEIGHT: f64 = 320.0;
    const MAX_WIDTH: f64 = 1280.0;
    const MAX_HEIGHT: f64 = 900.0;
    const SCREEN_MARGIN: f64 = 24.0;
    const PADDING: f64 = 16.0;
    const TOOLBAR_HEIGHT: f64 = 52.0;

    let scale = scale.max(0.1);
    let max_width = (work_width as f64 / scale - SCREEN_MARGIN * 2.0).clamp(MIN_WIDTH, MAX_WIDTH);
    let max_height =
        (work_height as f64 / scale - SCREEN_MARGIN * 2.0).clamp(MIN_HEIGHT, MAX_HEIGHT);
    let chrome_width = PADDING * 2.0;
    let chrome_height = TOOLBAR_HEIGHT + PADDING * 2.0;
    let image_width = (image_width as f64 / scale).max(1.0);
    let image_height = (image_height as f64 / scale).max(1.0);
    let fit = ((max_width - chrome_width) / image_width)
        .min((max_height - chrome_height) / image_height)
        .min(1.0);
    (
        (image_width * fit + chrome_width)
            .round()
            .clamp(MIN_WIDTH, max_width),
        (image_height * fit + chrome_height)
            .round()
            .clamp(MIN_HEIGHT, max_height),
    )
}

pub(crate) fn markup_source(state: &AppState, id: &str) -> Result<(&'static str, Vec<u8>), String> {
    let path = {
        let current = state.annotate_session.lock();
        let source = &active_session(&current, id.parse().map_err(|_| "找不到这条快照")?)?.source;
        trash::checked_file(&source.directory, &source.record.file_name)?
    };
    let mime = snapshots::mime_for_snapshot_file(
        path.file_name().and_then(OsStr::to_str).unwrap_or_default(),
    );
    Ok((mime, fs::read(path).map_err(|_| "快照文件已被移动或删除")?))
}

#[tauri::command]
pub(crate) fn get_annotate_session(state: State<'_, AppState>) -> Option<Value> {
    state.annotate_session.lock().as_ref().map(|session| {
        json!({
            "id": session.id,
            "title": session.source.record.app_name,

        })
    })
}

fn active_session(session: &Option<AnnotateSession>, id: u64) -> Result<&AnnotateSession, String> {
    session
        .as_ref()
        .filter(|s| s.id == id)
        .ok_or_else(|| "待标注的截图已更换，请重新打开标注".to_string())
}

/// Receive a binary PNG only if the image actually changed. Never encode the
/// source a second time just to display it in a WebView.
#[tauri::command]
pub(crate) async fn commit_markup(
    app: AppHandle,
    request: tauri::ipc::Request<'_>,
) -> Result<Option<String>, String> {
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok());
    let id = header("x-session")
        .and_then(|v| v.parse().ok())
        .ok_or("待标注的截图已更换，请重新打开标注")?;
    let (save, copy) = match header("x-action") {
        Some("save") => (true, false),
        Some("copy") => (false, true),
        Some("both") => (true, true),
        _ => return Err("未知快捷键动作".into()),
    };
    let data = match request.body() {
        tauri::ipc::InvokeBody::Raw(data) => data.clone(),
        _ => return Err("截图尚未加载完成".into()),
    };
    on_worker(app, move |app, state| {
        let mut current = state.annotate_session.lock();
        active_session(&current, id)?;
        let session = current.as_mut().unwrap();
        let changed = !data.is_empty();
        if !changed && !copy {
            session.closing_after_save = true;
            return Ok(None);
        }
        let image = if changed {
            image::load_from_memory_with_format(&data, ImageFormat::Png)
        } else {
            image::open(trash::checked_file(
                &session.source.directory,
                &session.source.record.file_name,
            )?)
        }
        .map_err(|e| format!("标注图解析失败：{e}"))?
        .into_rgba8();
        if save && changed {
            let edited = snapshots::replace_snapshot(state, &session.source, &image, &data)?;
            let _ = app.emit("trash-added", ());
            overlay::dismiss_pin(app, &session.source.record.id);
            recognition::add(app, state, &session.source.directory, &edited);
            session.source.record = edited;
            let _ = app.emit("snapshots-changed", ());
        }
        if copy {
            let result = if save || !changed {
                clipboard::copy_snapshot_to_clipboard(&image)
            } else {
                clipboard::copy_image(&image)
            };
            if let Err(error) = result {
                if !save || !changed {
                    return Err(error);
                }
                // The saved image needs a fresh media URL. Leave the editor
                // active so a clipboard retry never archives it a second time.
                session.id = next_annotate_session_id();
                return Ok(Some(error));
            }
        }
        session.closing_after_save = save;
        Ok(None)
    })
    .await
}

#[tauri::command]
pub(crate) fn annotate_close(app: AppHandle, state: State<'_, AppState>, session_id: Option<u64>) {
    let mut current = state.annotate_session.lock();
    match (&*current, session_id) {
        (Some(active), Some(id)) if active.id == id => *current = None,
        (None, _) => {}
        _ => return,
    }
    drop(current);
    if let Some(window) = app.get_webview_window("annotate") {
        let _ = window.hide();
    }
}

pub(crate) fn capture_monitor_image(
    monitor: Monitor,
    include_cursor: bool,
    trace: &CaptureTrace,
) -> Result<(RgbaImage, Option<String>), String> {
    let area = match (monitor.x(), monitor.y(), monitor.width(), monitor.height()) {
        (Ok(x), Ok(y), Ok(width), Ok(height)) => Some(Area {
            x,
            y,
            width,
            height,
        }),
        _ => None,
    };
    capture_area(include_cursor, area, "显示器", trace, || {
        monitor
            .capture_image()
            .map_err(|error| format!("截取失败：{error}"))
    })
}

/// 按 alpha 把光标叠到截图上，落在画布外的像素直接丢弃。
///
/// Windows 与 macOS 都是「截完再合成光标」，合成这一步与平台无关，放在这里共用；
/// Linux 由 ffmpeg 直接带光标抓，用不上。
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub(crate) fn blend_cursor(canvas: &mut RgbaImage, cursor: &RgbaImage, left: i64, top: i64) {
    for (x, y, pixel) in cursor.enumerate_pixels() {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            continue;
        }
        let target_x = left + i64::from(x);
        let target_y = top + i64::from(y);
        if target_x < 0
            || target_y < 0
            || target_x >= i64::from(canvas.width())
            || target_y >= i64::from(canvas.height())
        {
            continue;
        }
        let base = *canvas.get_pixel(target_x as u32, target_y as u32);
        let mix = |over: u8, under: u8| -> u8 {
            ((u32::from(over) * alpha + u32::from(under) * (255 - alpha)) / 255) as u8
        };
        canvas.put_pixel(
            target_x as u32,
            target_y as u32,
            image::Rgba([
                mix(pixel[0], base[0]),
                mix(pixel[1], base[1]),
                mix(pixel[2], base[2]),
                base[3].max(pixel[3]),
            ]),
        );
    }
}

#[cfg(all(test, any(target_os = "windows", target_os = "macos")))]
mod blend_tests {
    use super::blend_cursor;
    use image::{Rgba, RgbaImage};

    #[test]
    fn respects_alpha_and_clips_out_of_bounds() {
        let mut canvas = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 255]));
        let overlay = RgbaImage::from_pixel(2, 2, Rgba([255, 255, 255, 255]));
        blend_cursor(&mut canvas, &overlay, 3, 3); // 只有左上角那个像素落在画布内
        assert_eq!(canvas.get_pixel(3, 3).0, [255, 255, 255, 255]);
        assert_eq!(canvas.get_pixel(0, 0).0, [0, 0, 0, 255]);
    }

    #[test]
    fn fully_transparent_cursor_changes_nothing() {
        let mut canvas = RgbaImage::from_pixel(2, 2, Rgba([10, 20, 30, 255]));
        let overlay = RgbaImage::from_pixel(2, 2, Rgba([255, 255, 255, 0]));
        blend_cursor(&mut canvas, &overlay, 0, 0);
        assert_eq!(canvas.get_pixel(0, 0).0, [10, 20, 30, 255]);
    }

    #[test]
    fn half_alpha_blends_halfway() {
        let mut canvas = RgbaImage::from_pixel(1, 1, Rgba([0, 0, 0, 255]));
        let overlay = RgbaImage::from_pixel(1, 1, Rgba([255, 255, 255, 128]));
        blend_cursor(&mut canvas, &overlay, 0, 0);
        let value = canvas.get_pixel(0, 0).0[0];
        assert!((127..=129).contains(&value), "got {value}");
    }
}

#[cfg(test)]
mod annotate_window_tests {
    use super::{annotate_window_logical_size, centered_work_area_origin};

    #[test]
    fn reopening_a_saved_image_does_not_refocus_the_closing_session() {
        use super::{editor_to_focus, next_annotate_session_id, snapshots, AnnotateSession};
        let id = next_annotate_session_id();
        let mut current = Some(AnnotateSession {
            id,
            closing_after_save: false,
            source: snapshots::SnapshotSource {
                directory: "history".into(),
                record: serde_json::from_value(serde_json::json!({
                    "id": "a", "fileName": "a.png", "appName": "Editor",
                    "width": 100, "height": 80, "sizeBytes": 128, "createdAt": 1
                }))
                .unwrap(),
            },
        });
        assert_eq!(editor_to_focus(&current, None).unwrap().unwrap().id, id);
        current.as_mut().unwrap().closing_after_save = true;
        assert!(editor_to_focus(&current, None).unwrap().is_none());
        assert!(editor_to_focus(&current, Some(id)).unwrap().is_none());
        current.as_mut().unwrap().id = next_annotate_session_id();
        assert!(editor_to_focus(&current, Some(id)).is_err());
        assert!(editor_to_focus(&None, Some(id)).is_err());
    }

    #[test]
    fn high_dpi_large_capture_stays_inside_the_work_area() {
        // 复现 175% 缩放下 2558×1599 的截图：旧逻辑开出的高度会超过工作区。
        let scale = 1.75;
        let work = (2560, 1515);
        let (width, height) = annotate_window_logical_size(2558, 1599, scale, work.0, work.1);
        assert!(width * scale <= work.0 as f64 - 40.0);
        assert!(height * scale <= work.1 as f64 - 40.0);
        assert!(height < 900.0, "工具栏必须留在屏幕内");
    }

    #[test]
    fn ordinary_capture_keeps_room_for_the_toolbar_and_small_images_are_compact() {
        // 1:1 放得下：图片 + 四周 16px + 52px 工具栏，不多留空
        let (width, height) = annotate_window_logical_size(1200, 700, 1.0, 1920, 1040);
        assert_eq!(width, 1232.0);
        assert_eq!(height, 784.0);
        // Retina 截图按逻辑像素算
        assert_eq!(
            annotate_window_logical_size(1292, 836, 2.0, 2940, 1840),
            (720.0, 502.0)
        );
        assert_eq!(
            annotate_window_logical_size(1600, 1000, 2.0, 2940, 1840),
            (832.0, 584.0)
        );

        assert_eq!(
            annotate_window_logical_size(100, 80, 1.0, 1920, 1040),
            (720.0, 320.0)
        );
    }

    #[test]
    fn oversized_capture_shrinks_with_its_own_aspect_ratio() {
        // 3:1 的宽图放不下 1280 宽：整体缩小，窗口高度跟着变矮，而不是撑满 900 高再留白
        let (width, height) = annotate_window_logical_size(3000, 1000, 1.0, 2560, 1440);
        assert_eq!(width, 1280.0);
        let image_height = height - 52.0 - 32.0;
        assert!(
            (((width - 32.0) / image_height) - 3.0).abs() < 0.02,
            "画布比例应保持 3:1"
        );
        // 很窄的竖长图：高度到顶，宽度只留到工具栏放得下的最小宽度
        assert_eq!(
            annotate_window_logical_size(800, 2400, 1.0, 2560, 1440),
            (720.0, 900.0)
        );
    }

    #[test]
    fn centered_work_area_origin_accounts_for_decorated_outer_frame_without_taskbar_overlap() {
        // Tall capture on 1920x920 work area (1.0x): client height is 872, Win32 decorated outer height is 872 + 39 = 911.
        // Centering by outer size keeps bottom at 4 + 911 = 915 <= 920 (above taskbar), instead of 24 + 911 = 935.
        let (client_w, client_h) = annotate_window_logical_size(1600, 1200, 1.0, 1920, 920);
        let outer = (client_w as u32 + 16, client_h as u32 + 39);
        let (x, y) = centered_work_area_origin((-1920, 0, 1920, 920), outer);
        assert!(x >= -1920 && x + outer.0 as i32 <= 0);
        assert!(y >= 0 && y + outer.1 as i32 <= 920);

        // Even if custom OS chrome makes outer height exceed a tiny work area, top y never slips above work_y.
        assert_eq!(
            centered_work_area_origin((3840, 40, 1366, 700), (1400, 760)),
            (3840, 40)
        );
    }
}
