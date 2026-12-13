use super::*;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PreviousApp {
    id: Option<u32>,
    /// 图标由页面按需经 media://icon/<pid>/<边长> 取，这里只给 pid
    pid: Option<u32>,
    name: String,
    title: String,
}

impl Default for PreviousApp {
    fn default() -> Self {
        Self {
            id: None,
            pid: None,
            name: crate::ui_text("等待切换应用", "Waiting for another app").into(),
            title: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CapturableWindow {
    id: u32,
    pid: u32,
    app_name: String,
    title: String,
    minimized: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrackedWindow {
    pub(crate) id: u32,
    pub(crate) pid: u32,
    pub(crate) app_name: String,
    pub(crate) title: String,
}

#[derive(Default)]
pub(crate) struct TrackerState {
    pub(crate) previous: Option<TrackedWindow>,
    /// macOS 离屏窗口（最小化 / 其它桌面空间）已通过 ScreenCaptureKit 确认存活的标记，
    /// 避免窗口持续最小化期间每 500ms 重复拉起采集组件。
    #[cfg(any(target_os = "macos", test))]
    offscreen_verified: Option<(u32, Option<u32>)>,
}

impl TrackerState {
    fn previous_view(&self) -> PreviousApp {
        let Some(window) = &self.previous else {
            return PreviousApp::default();
        };
        PreviousApp {
            id: Some(window.id),
            pid: Some(window.pid),
            name: window.app_name.clone(),
            title: window.title.clone(),
        }
    }
}

#[tauri::command]
pub(crate) fn get_previous_app(state: State<'_, AppState>) -> PreviousApp {
    state.tracker.lock().previous_view()
}

/// 菜单栏图标、状态项和其它辅助窗口也会出现在系统窗口列表里。
/// 它们通常只有几十像素，选中后录制出来的就只有应用图标。
const MIN_CONTENT_WINDOW_EDGE: u32 = 80;

pub(crate) fn content_window_area_from_size(width: u32, height: u32) -> Option<u64> {
    if width < MIN_CONTENT_WINDOW_EDGE || height < MIN_CONTENT_WINDOW_EDGE {
        return None;
    }
    Some(u64::from(width) * u64::from(height))
}

#[cfg(not(target_os = "macos"))]
fn content_window_area(window: &Window) -> Option<u64> {
    let width = window.width().ok()?;
    let height = window.height().ok()?;
    content_window_area_from_size(width, height)
}

/// 最小化窗口在 Windows 上会报告成任务栏条目大小的矩形，不能套用内容窗口的
/// 80 像素下限；它仍然是可以还原并录制/截图的目标。
#[cfg(any(not(target_os = "macos"), test))]
fn capturable_window_area_from(area: Option<u64>, minimized: bool) -> Option<u64> {
    if minimized {
        Some(u64::MAX)
    } else {
        area
    }
}

struct MainCaptureWindow {
    id: Option<u32>,
    pid: u32,
    title: String,
}

impl MainCaptureWindow {
    fn matches(&self, id: u32, pid: u32, title: &str) -> bool {
        match self.id {
            Some(main_id) => id == main_id,
            None => pid == self.pid && title == self.title,
        }
    }
}

fn main_capture_window(app: &AppHandle) -> Option<MainCaptureWindow> {
    let main = app.get_webview_window("main")?;
    // Windows 用原生 HWND 精确匹配，主窗口改名或 WebView2 子进程都不影响识别。
    #[cfg(target_os = "windows")]
    let id = Some(main.hwnd().ok()?.0 as usize as u32);
    #[cfg(not(target_os = "windows"))]
    let id = None;
    Some(MainCaptureWindow {
        id,
        pid: std::process::id(),
        title: main.title().unwrap_or_default(),
    })
}

#[cfg(target_os = "windows")]
pub(crate) fn own_main_window(app: &AppHandle, id: u32) -> Option<tauri::WebviewWindow> {
    let main = app.get_webview_window("main")?;
    let main_id = main.hwnd().ok()?.0 as usize as u32;
    (main_id == id).then_some(main)
}

#[cfg(target_os = "windows")]
fn native_main_capture_window(app: &AppHandle) -> Option<(u64, CapturableWindow)> {
    let main = app.get_webview_window("main")?;
    if !main.is_visible().ok()? {
        return None;
    }
    let id = main.hwnd().ok()?.0 as usize as u32;
    let size = main.outer_size().ok()?;
    let minimized = main.is_minimized().ok()?;
    let area = capturable_window_area_from(
        content_window_area_from_size(size.width, size.height),
        minimized,
    )?;
    Some((
        area,
        CapturableWindow {
            id,
            pid: std::process::id(),
            app_name: "snapshot".into(),
            title: main.title().ok()?,
            minimized,
        },
    ))
}

#[tauri::command]
pub(crate) async fn list_capturable_windows(
    app: AppHandle,
) -> Result<Vec<CapturableWindow>, WindowListError> {
    // 自有窗口的元数据查询可能需要主线程处理消息，不能从同步 IPC 阻塞窗口消息循环。
    tauri::async_runtime::spawn_blocking(move || enumerate_capturable_windows(&app))
        .await
        .map_err(|error| WindowListError::Enumeration(error.to_string()))?
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub(crate) enum WindowListError {
    #[cfg(target_os = "macos")]
    ScreenCapturePermission(String),
    Enumeration(String),
}

fn enumerate_capturable_windows(app: &AppHandle) -> Result<Vec<CapturableWindow>, WindowListError> {
    #[cfg(target_os = "macos")]
    os::require_screen_capture_access().map_err(WindowListError::ScreenCapturePermission)?;
    let main = main_capture_window(app);
    // macOS 上 list_windows 已按从前到后排好（最近用过的在上面），这里保持那个顺序。
    #[cfg(target_os = "macos")]
    #[allow(unused_mut)]
    let mut result = os::list_windows()
        .map_err(WindowListError::Enumeration)?
        .into_iter()
        .filter(|window| {
            window.pid != std::process::id()
                || main
                    .as_ref()
                    .is_some_and(|main| main.matches(window.id, window.pid, &window.title))
        })
        .map(|window| {
            (
                window.area,
                CapturableWindow {
                    id: window.id,
                    pid: window.pid,
                    app_name: window.app_name,
                    title: window.title,
                    // 只信组件经辅助功能确认的最小化；off-screen 还包括台前调度/其它空间。
                    minimized: window.minimized,
                },
            )
        })
        .collect::<Vec<_>>();
    // xcap 的 macOS 枚举及其每个元数据 getter 都限定为 on-screen，
    // 无法靠在它返回的列表上追加过滤找回后台窗口。Windows/Linux 保持原实现。
    #[cfg(not(target_os = "macos"))]
    if !os::can_enumerate_windows() {
        return Ok(Vec::new());
    }
    #[cfg(not(target_os = "macos"))]
    let mut result = Window::all()
        .map_err(|error| WindowListError::Enumeration(error.to_string()))?
        .into_iter()
        .filter_map(|window| {
            let id = window.id().ok()?;
            let pid = window.pid().ok()?;
            let title = window.title().ok()?;
            // 显式选择截图/录制目标时允许主窗口；自动“上一个应用”追踪仍跳过自身。
            if is_own_window(&window)
                && !main
                    .as_ref()
                    .is_some_and(|main| main.matches(id, pid, &title))
            {
                return None;
            }
            let area = capturable_window_area_from(
                content_window_area(&window),
                window.is_minimized().unwrap_or(false),
            )?;
            if title.trim().is_empty() {
                return None;
            }
            Some((
                area,
                CapturableWindow {
                    id,
                    pid,
                    app_name: window
                        .app_name()
                        .unwrap_or_else(|_| crate::ui_text("应用", "App").into()),
                    title,
                    minimized: window.is_minimized().unwrap_or(false),
                },
            ))
        })
        .collect::<Vec<_>>();
    // xcap 0.9.8 的 Windows 枚举在底层排除了整个当前进程；只补上可见的 main。
    #[cfg(target_os = "windows")]
    if let Some(main) = native_main_capture_window(app) {
        if !result.iter().any(|(_, window)| window.id == main.1.id) {
            result.push(main);
        }
    }
    #[cfg(not(target_os = "macos"))]
    result.sort_by(|(left_area, left), (right_area, right)| {
        left.app_name
            .cmp(&right.app_name)
            // 同一应用有多个窗口时，先放最可能是主内容的大窗口。
            .then(right_area.cmp(left_area))
            .then(left.title.cmp(&right.title))
    });
    Ok(result.into_iter().map(|(_, window)| window).collect())
}

/// 判断某个窗口是不是本应用自己的窗口（桌宠、快捷菜单、主窗口）。
/// 追踪"上一个应用"时必须跳过它们，否则点击桌宠托盘
/// 后桌宠自己会被记成"上一个应用"，图标随后变成终端一类的业务应用。
#[cfg(not(target_os = "macos"))]
fn is_own_window(window: &Window) -> bool {
    if let Ok(pid) = window.pid() {
        if pid == std::process::id() {
            return true;
        }
    }
    // WebView2 用独立子进程渲染，pid 不等于主进程，只能靠标题兜底。
    // 三个窗口标题都在 tauri.conf.json 里：snapshot / 桌宠 / 快速操作。
    is_own_title(&window.title().unwrap_or_default())
}

pub(crate) fn is_own_title(title: &str) -> bool {
    // 英文界面下这两个窗口的标题会换成英文，也要认得。
    matches!(
        title.trim(),
        "snapshot" | "桌宠" | "快速操作" | "Pet" | "Quick Menu"
    )
}

fn update_tracked_window(state: &mut TrackerState, next: TrackedWindow) -> bool {
    #[cfg(any(target_os = "macos", test))]
    {
        state.offscreen_verified = None;
    }
    if state.previous.as_ref() == Some(&next) {
        return false;
    }
    state.previous = Some(next);
    true
}

fn clear_tracked_window(state: &mut TrackerState) -> bool {
    #[cfg(any(target_os = "macos", test))]
    {
        state.offscreen_verified = None;
    }
    state.previous.take().is_some()
}

/// 当已记录的「上一个应用」窗口确认已关闭时清空追踪状态并通知前端刷新悬浮图标。
pub(crate) fn evict_closed_window(app: &AppHandle, tracker: &Mutex<TrackerState>, closed_id: u32) {
    let next_view = {
        let mut state = tracker.lock();
        if state.previous.as_ref().map(|window| window.id) != Some(closed_id) {
            return;
        }
        clear_tracked_window(&mut state).then(|| state.previous_view())
    };
    if let Some(view) = next_view {
        let _ = app.emit("previous-app-changed", &view);
    }
}

fn track_window(app: &AppHandle, tracker: &Mutex<TrackerState>, next: TrackedWindow) {
    let next_view = {
        let mut state = tracker.lock();
        update_tracked_window(&mut state, next).then(|| state.previous_view())
    };
    if let Some(view) = next_view {
        let _ = app.emit("previous-app-changed", &view);
    }
}

#[cfg(not(target_os = "macos"))]
fn poll_focused_window(app: &AppHandle, tracker: &Mutex<TrackerState>) {
    if !os::can_enumerate_windows() {
        return;
    }
    let Ok(windows) = Window::all() else {
        return;
    };
    let focused = windows
        .iter()
        .filter(|window| window.is_focused().unwrap_or(false) && !is_own_window(window))
        .filter_map(|window| content_window_area(window).map(|area| (area, window)))
        .max_by_key(|(area, _)| *area)
        .map(|(_, window)| window);

    if let Some(focused) = focused {
        if let (Ok(id), Ok(pid)) = (focused.id(), focused.pid()) {
            track_window(
                app,
                tracker,
                TrackedWindow {
                    id,
                    pid,
                    app_name: focused
                        .app_name()
                        .unwrap_or_else(|_| crate::ui_text("应用", "App").into()),
                    title: focused.title().unwrap_or_default(),
                },
            );
            return;
        }
    }
    let previous = tracker.lock().previous.as_ref().map(|window| window.id);
    let Some(id) = previous else { return };
    let still_alive = windows.iter().any(|window| {
        window.id().ok() == Some(id)
            && capturable_window_area_from(
                content_window_area(window),
                window.is_minimized().unwrap_or(false),
            )
            .is_some()
    });
    if !still_alive {
        evict_closed_window(app, tracker, id);
    }
}

#[cfg(target_os = "macos")]
fn poll_focused_window(app: &AppHandle, tracker: &Mutex<TrackerState>) {
    let frontmost = os::frontmost_pid().filter(|&pid| pid != std::process::id());
    let previous = tracker.lock().previous.as_ref().map(|w| (w.id, w.pid));
    if frontmost.is_none() && previous.is_none() {
        return;
    }

    // CGWindowListCopyWindowInfo 会同步当前进程的窗口事务。与 AppKit 移窗串行执行，
    // 否则后台线程持锁等待事务时，主线程提交桌宠位置会被挡住约半秒。
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    if app
        .run_on_main_thread(move || {
            let _ = send.send(os::sample_windows(frontmost, previous));
        })
        .is_err()
    {
        return;
    }
    let Ok(Some(sample)) = receive.recv() else {
        return;
    };
    let (id, pid) = match sample {
        os::WindowSample::Focused(window) => return track_window(app, tracker, window),
        os::WindowSample::PreviousVisible => {
            tracker.lock().offscreen_verified = None;
            return;
        }
        os::WindowSample::PreviousClosed(id) => return evict_closed_window(app, tracker, id),
        os::WindowSample::PreviousOffscreen(id, pid) => (id, pid),
    };

    // 最小化 / 其它空间的目标仍在后台用 ScreenCaptureKit 确认，避免阻塞界面。
    if tracker.lock().offscreen_verified == Some((id, frontmost)) {
        return;
    }
    if os::require_screen_capture_access().is_ok() {
        let Ok(listed) = os::list_windows() else {
            return;
        };
        if listed
            .iter()
            .any(|window| window.id == id && window.pid == pid)
        {
            let mut state = tracker.lock();
            if state
                .previous
                .as_ref()
                .is_some_and(|w| w.id == id && w.pid == pid)
            {
                state.offscreen_verified = Some((id, frontmost));
            }
            return;
        }
    }
    evict_closed_window(app, tracker, id);
}

pub(crate) fn start_tracker(app: AppHandle, tracker: Arc<Mutex<TrackerState>>) {
    thread::spawn(move || loop {
        #[cfg(target_os = "macos")]
        objc2::rc::autoreleasepool(|_| poll_focused_window(&app, &tracker));
        #[cfg(not(target_os = "macos"))]
        poll_focused_window(&app, &tracker);
        thread::sleep(Duration::from_millis(500));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn permission_failure_is_distinguishable_from_an_enumeration_failure() {
        assert_eq!(
            serde_json::to_value(WindowListError::ScreenCapturePermission("授权提示".into()))
                .unwrap(),
            json!({ "kind": "screenCapturePermission", "message": "授权提示" })
        );
        assert_eq!(
            serde_json::to_value(WindowListError::Enumeration("读取失败".into())).unwrap(),
            json!({ "kind": "enumeration", "message": "读取失败" })
        );
    }

    #[test]
    fn main_window_capture_uses_its_handle_instead_of_a_shared_process_or_title() {
        let main = MainCaptureWindow {
            id: Some(42),
            pid: 100,
            title: "应用快照".into(),
        };
        assert!(main.matches(42, 100, "应用快照"));
        assert!(main.matches(42, 200, "Snapshot"));
        for title in ["桌宠", "快速操作", "启动台", "标注截图", "应用快照"] {
            assert!(!main.matches(43, 100, title));
        }
    }

    #[test]
    fn main_window_title_fallback_also_requires_the_owning_process() {
        let main = MainCaptureWindow {
            id: None,
            pid: 100,
            title: "应用快照".into(),
        };
        assert!(main.matches(42, 100, "应用快照"));
        assert!(!main.matches(42, 200, "应用快照"));
        assert!(!main.matches(43, 100, "桌宠"));
    }

    #[test]
    fn menu_bar_items_are_not_treated_as_content_windows() {
        // Shadowrocket 在本机暴露的 Item-0 是 34×24，真正主窗口是 1024×655。
        assert_eq!(content_window_area_from_size(34, 24), None);
        assert_eq!(content_window_area_from_size(79, 600), None);
        assert_eq!(content_window_area_from_size(1024, 655), Some(670_720));
    }

    #[test]
    fn minimized_windows_bypass_the_small_tray_window_filter() {
        assert_eq!(capturable_window_area_from(None, true), Some(u64::MAX));
        assert_eq!(
            capturable_window_area_from(Some(1234), true),
            Some(u64::MAX)
        );
        assert_eq!(capturable_window_area_from(None, false), None);
        assert_eq!(capturable_window_area_from(Some(1234), false), Some(1234));
    }

    #[test]
    fn tracked_window_always_points_to_most_recent_external_window() {
        let mut state = TrackerState::default();
        let finder = TrackedWindow {
            id: 10,
            pid: 100,
            app_name: "Finder".into(),
            title: "Downloads".into(),
        };
        assert!(update_tracked_window(&mut state, finder.clone()));
        assert_eq!(state.previous.as_ref().map(|w| w.id), Some(10));
        assert_eq!(state.previous_view().id, Some(10));
        assert_eq!(state.previous_view().name, "Finder");
        assert!(!update_tracked_window(&mut state, finder));

        // 切换到另一个外部应用时，previous 应立即指向该最新外部应用，而不是停留在上一个应用
        let browser = TrackedWindow {
            id: 20,
            pid: 200,
            app_name: "Safari".into(),
            title: "Docs".into(),
        };
        assert!(update_tracked_window(&mut state, browser));
        assert_eq!(state.previous.as_ref().map(|w| w.id), Some(20));
        assert_eq!(state.previous.as_ref().map(|w| w.pid), Some(200));
        assert_eq!(state.previous_view().id, Some(20));
        assert_eq!(state.previous_view().name, "Safari");

        // 同一应用内切换窗口或标签页标题时，也应同步更新 previous_view
        let browser_tab2 = TrackedWindow {
            id: 21,
            pid: 200,
            app_name: "Safari".into(),
            title: "Release Notes".into(),
        };
        assert!(update_tracked_window(&mut state, browser_tab2));
        assert_eq!(state.previous.as_ref().map(|w| w.id), Some(21));
        assert_eq!(state.previous_view().id, Some(21));
        assert_eq!(state.previous_view().title, "Release Notes");

        // 关闭上一个应用窗口后立即清空 previous 与悬浮图标状态，重复清空不再发重复变更
        state.offscreen_verified = Some((21, Some(200)));
        assert!(clear_tracked_window(&mut state));
        assert!(state.previous.is_none());
        assert!(state.offscreen_verified.is_none());
        assert_eq!(state.previous_view().id, None);
        assert_eq!(state.previous_view().pid, None);
        assert!(!clear_tracked_window(&mut state));
    }
}
