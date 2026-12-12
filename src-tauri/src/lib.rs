mod actions;
mod capabilities;
mod capture;
mod capture_timing;
mod clipboard;
mod clipboard_history;
#[cfg(not(target_os = "macos"))]
mod launchpad;
#[cfg(not(target_os = "macos"))]
mod launchpad_cache;
mod library;
mod media;
mod overlay;
mod pet;
mod pet_alpha;
mod pet_catalog;
mod pet_key;
mod pet_layout;
mod pet_position;
mod pet_walk;
mod polish;
mod prompt_history;
mod prompt_library;
mod recognition;
mod recording;
mod settings;
mod shortcuts;
mod snapshots;
mod storage;
mod tracker;
mod trash;

// 三端各一套原生实现（os/windows、os/macos、os/linux），对外提供同名的一组函数：
// 录制、带光标截图、还原最小化、开机自启、取图标、打开文件夹、本机能力、
// 支持的快捷键动作。共享代码只写 `os::xxx`，不再到处 #[cfg]；
// 某一端少实现了哪个，那一端的编译直接报错，而不是运行时才发现。
#[cfg(target_os = "windows")]
#[path = "os/windows/mod.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "os/macos/mod.rs"]
mod os;
#[cfg(target_os = "linux")]
#[path = "os/linux/mod.rs"]
mod os;
#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
compile_error!("应用快照只支持 Windows、macOS 和 Linux");

use arboard::{Clipboard, ImageData};
use image::{ImageFormat, RgbaImage};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    collections::HashMap,
    ffi::OsStr,
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use storage::{json_backup_path, read_json_with_backup, write_cache_atomic, write_json_atomic};
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State, WindowEvent,
};
use xcap::{Monitor, Window};

struct AppState {
    settings_path: PathBuf,
    snapshots_dir: PathBuf,
    default_recording_dirs: Option<recording::ActiveRecordingDirs>,
    /// 快照缩略图，放在应用数据目录，不往用户选的保存目录里塞东西
    thumbs_dir: PathBuf,
    text_dir: PathBuf,
    text_index: Mutex<recognition::Index>,
    trash_dir: PathBuf,
    trash_lock: Mutex<()>,
    /// 导入时复制进来的伴侣素材与它们的缩略图
    pets_dir: PathBuf,
    /// 导入时复制进来的自定义快门声（只留当前那一份）
    sounds_dir: PathBuf,
    prompt_history: Mutex<prompt_history::PromptHistory>,
    clipboard_history: Mutex<clipboard_history::ClipboardHistory>,
    saved_prompts: Mutex<prompt_library::PromptLibrary>,
    pet_catalog_cache: pet_catalog::PetCatalogCache,
    settings: Mutex<settings::Settings>,
    tracker: Arc<Mutex<tracker::TrackerState>>,
    recorder: Mutex<recording::Recorder>,
    /// 移动事件不拿设置锁；停稳后由唯一后台任务保存最新位置。
    pet_position_persistence: pet_position::PositionPersistence,
    /// 放大去容纳超出基准画布的动作时，窗口左上角相对平时那个方窗的偏移（物理像素）。
    /// 存位置时减掉它，下次启动仍从方窗的位置摆。
    pet_frame_shift: Mutex<(i32, i32)>,
    quick_menu_anchor: Mutex<Option<(f64, f64)>>,
    quick_menu_pending_show: AtomicU64,
    /// 当前标注会话持有来源引用，不常驻整张图片。
    annotate_session: Mutex<Option<capture::AnnotateSession>>,
    /// 历史角标按稳定标识取到的图标缓存（键 `{id}/{size}`）。应用退出后图标不变，
    /// 内存缓存最轻：进程重启再取一次即可，不落盘。
    app_icons: Mutex<HashMap<String, Vec<u8>>>,
    /// 录屏来源应用稳定标识索引（recording-meta.json）。录屏目录就是事实来源、不另建索引，
    /// 但应用标识没法从文件名推出，单独存一份；旧录像没有条目就不显示角标。
    recording_meta_path: PathBuf,
    /// 启动时没能注册上的全局快捷键，等主窗口加载后再提示用户
    shortcut_conflicts: Mutex<Vec<String>>,
    /// 系统里实际注册成功的键；释放失败时保留，供下次操作重试。
    shortcut_registrations: Mutex<Vec<String>>,
    shortcut_pause_item: Mutex<Option<CheckMenuItem<tauri::Wry>>>,
    /// 托盘「开机时静默启动」勾选项；系统写不进启动项时把勾选同步回真实状态。
    autostart_item: Mutex<Option<CheckMenuItem<tauri::Wry>>>,
    tray_open_item: Mutex<Option<MenuItem<tauri::Wry>>>,
    tray_quit_item: Mutex<Option<MenuItem<tauri::Wry>>>,
    #[cfg(not(target_os = "macos"))]
    launch_catalog: launchpad_cache::CatalogCache,
    #[cfg(not(target_os = "macos"))]
    launch_icons: Mutex<HashMap<String, Vec<u8>>>,
    /// 快照索引的读改写必须原子化；否则并发截图会互相覆盖历史记录。
    snapshot_index_lock: Mutex<()>,
}

static INTERFACE_ENGLISH: AtomicBool = AtomicBool::new(false);
pub(crate) const AUTOSTART_ARG: &str = "--autostart";

/// 交给系统去开的辅助进程（open、xdg-open、启动的应用）不用等，但得有人回收，免得留下僵尸进程。
#[cfg(not(target_os = "windows"))]
pub(crate) fn reap_in_background(mut child: std::process::Child) {
    thread::spawn(move || {
        let _ = child.wait();
    });
}

/// 读写大图、文件的命令放到阻塞线程池里跑：同步命令占着主线程，期间整个界面都会卡住。
pub(crate) async fn on_worker<T: Send + 'static>(
    app: AppHandle,
    task: impl FnOnce(&AppHandle, &AppState) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || task(&app, &app.state::<AppState>()))
        .await
        .map_err(|error| error.to_string())?
}

pub(crate) fn interface_is_english() -> bool {
    INTERFACE_ENGLISH.load(Ordering::Relaxed)
}

/// 界面语言只跟随系统：任何 zh 开头的区域（含港澳台）用简体中文，其余用英文。
/// 启动时按系统区域初始化，前端挂载后会再按 WebView 区域确认一次。
#[cfg(target_os = "linux")]
fn system_locale_is_english() -> bool {
    let locale = std::env::var("LC_ALL")
        .or_else(|_| std::env::var("LC_MESSAGES"))
        .or_else(|_| std::env::var("LANG"))
        .unwrap_or_default()
        .to_lowercase();
    !locale.starts_with("zh")
}

#[cfg(target_os = "windows")]
fn system_locale_is_english() -> bool {
    // Windows GUI 进程不设 LANG 环境变量，直接读当前用户 UI 主语言（0x04 = LANG_CHINESE）。
    let lang_id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    (lang_id & 0x3ff) != 0x04
}

#[cfg(target_os = "macos")]
fn system_locale_is_english() -> bool {
    // GUI 启动没有 LANG 环境变量，读系统偏好里的首选语言（如 zh-Hans-CN / en-CN）
    let output = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output();
    let Ok(output) = output else { return true };
    let text = String::from_utf8_lossy(&output.stdout).to_lowercase();
    let first = text
        .lines()
        .map(|line| {
            line.trim()
                .trim_matches(|c| c == '"' || c == '(' || c == ',' || c == ' ')
        })
        .find(|line| !line.is_empty() && *line != ")");
    match first {
        Some(locale) => !locale.starts_with("zh"),
        None => true,
    }
}

pub(crate) fn ui_text(zh: &'static str, en: &'static str) -> &'static str {
    if interface_is_english() {
        en
    } else {
        zh
    }
}

/// 桌宠窗口左上角的 y 上限：窗口底边最多贴到工作区底边，也就是任务栏上沿。
fn pet_top_limit(work_area_bottom: i32, window_height: i32) -> i32 {
    work_area_bottom - window_height.max(0)
}

/// 前端按显示器短边缩放；每个素材的 baseScale 只在 localStorage 中，取其上限 200%。
/// 输入和结果均为物理像素，不再乘显示器的 DPI 缩放系数。
fn max_pet_side(monitor_size: PhysicalSize<u32>, pet_scale: u32) -> i64 {
    (f64::from(monitor_size.width.min(monitor_size.height))
        * 0.19
        * (f64::from(pet_scale) / 100.0)
        * 2.0)
        .ceil() as i64
}

fn can_restore_pet_position(
    saved: &settings::PetPosition,
    monitor_origin: PhysicalPosition<i32>,
    monitor_size: PhysicalSize<u32>,
    window_height: i32,
    pet_scale: u32,
) -> bool {
    // 横向只要求保守最大方窗与屏幕相交，允许可见 body 贴边时透明外圈在屏幕外。
    // 纵向仍要求初始窗口完全在屏幕内；宽整数也避免旧配置的极端坐标相加溢出。
    let x = i64::from(saved.x);
    let y = i64::from(saved.y);
    let left = i64::from(monitor_origin.x);
    let top = i64::from(monitor_origin.y);
    x < left + i64::from(monitor_size.width)
        && x + max_pet_side(monitor_size, pet_scale) > left
        && y >= top
        && y + i64::from(window_height) <= top + i64::from(monitor_size.height)
}

#[derive(Clone, Copy)]
struct PetMonitorGeometry {
    origin: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    work_origin: PhysicalPosition<i32>,
    work_size: PhysicalSize<u32>,
    scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct InitialPetPlacement {
    physical_position: PhysicalPosition<i32>,
    physical_size: PhysicalSize<u32>,
    logical_position: tauri::LogicalPosition<f64>,
}

fn resolve_initial_pet_placement(
    saved: Option<&settings::PetPosition>,
    monitors: &[PetMonitorGeometry],
    primary_index: Option<usize>,
    logical_size: (f64, f64),
    pet_scale: u32,
) -> Option<InitialPetPlacement> {
    let (logical_width, logical_height) = logical_size;
    let build = |x: i32, y: i32, scale: f64| {
        let scale = scale.max(0.1);
        let physical_position = PhysicalPosition::new(x, y);
        let physical_size = PhysicalSize::new(
            (logical_width * scale).round().max(1.0) as u32,
            (logical_height * scale).round().max(1.0) as u32,
        );
        let logical_position = physical_position.to_logical::<f64>(scale);
        InitialPetPlacement {
            physical_position,
            physical_size,
            logical_position,
        }
    };
    if let Some(saved) = saved {
        if let Some(found) = monitors.iter().find_map(|monitor| {
            let scale = monitor.scale.max(0.1);
            let height = (logical_height * scale).round().max(1.0) as i32;
            if !can_restore_pet_position(saved, monitor.origin, monitor.size, height, pet_scale) {
                return None;
            }
            // 旧配置允许存到任务栏下面；启动时先把底边收回到工作区内。
            let bottom = monitor.work_origin.y + monitor.work_size.height as i32;
            Some(build(
                saved.x,
                saved.y.min(pet_top_limit(bottom, height)),
                scale,
            ))
        }) {
            return Some(found);
        }
    }
    let primary = monitors.get(primary_index?)?;
    let scale = primary.scale.max(0.1);
    let width = (logical_width * scale).round().max(1.0) as i32;
    let height = (logical_height * scale).round().max(1.0) as i32;
    let x = primary.origin.x + primary.size.width as i32 - width - 32;
    let y = primary.origin.y + (primary.size.height as i32 - height) / 2;
    Some(build(x, y, scale))
}

fn should_show_main_window(started_at_login: bool, tray_available: bool) -> bool {
    !started_at_login || !tray_available
}

pub(crate) fn truncate(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.into();
    }
    value.chars().take(max).collect::<String>() + "…"
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// WebKitGTK、窗口捕获和托盘会在不同线程里使用 Xlib；未在第一次调用前开启线程支持时，
/// Ubuntu 22.04 的无头启动会在渲染几帧后触发 xcb 的多线程断言。
#[cfg(target_os = "linux")]
fn init_x11_threads() {
    if let Ok(xlib) = x11_dl::xlib::Xlib::open() {
        // SAFETY: XInitThreads only enables the library's global locking and must run first.
        unsafe {
            (xlib.XInitThreads)();
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn init_x11_threads() {}

fn configure_platform_windows(config: &mut tauri::Config) {
    // 配置窗口在 setup 之前创建，必须先过滤，不能创建后再隐藏。
    config
        .app
        .windows
        .retain(|window| !cfg!(target_os = "macos") || window.label != "launchpad");
}

pub fn run() {
    init_x11_threads();
    let started_at_login = std::env::args_os().any(|arg| arg == OsStr::new(AUTOSTART_ARG));
    // 配置文件里定义的窗口在 setup() 之前就已创建并开始加载前端，
    // 若把 manage() 留在 setup() 里，前端可能抢先发出命令并撞上
    // "state not managed"。所以状态提到 Builder 阶段准备好。
    //
    // 路径这里自己算：Tauri 的 app_config_dir()/app_data_dir() 实现就是
    // dirs::config_dir()/dirs::data_dir() 再拼 bundle identifier，
    // 标识符从 context 取，和 tauri.conf.json 保持同源，不会写死漂移。
    let mut context = tauri::generate_context!();
    configure_platform_windows(context.config_mut());
    let identifier = context.config().identifier.clone();
    let dev_isolated = cfg!(debug_assertions);
    let profile_id = if dev_isolated {
        format!("{identifier}.dev")
    } else {
        identifier
    };
    let settings_path = dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(&profile_id)
        .join("settings.json");
    let data_dir = dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(&profile_id);
    let snapshots_dir =
        snapshots::default_history_dir_for_mode(&data_dir.join("snapshots"), dev_isolated);
    let default_recording_dirs =
        recording::default_recording_dirs_for_mode(&data_dir.join("recordings"), dev_isolated);
    let thumbs_dir = data_dir.join("thumbs");
    let pets_dir = data_dir.join("pets");
    let sounds_dir = data_dir.join("sounds");
    let recording_meta_path = data_dir.join("recording-meta.json");
    let prompt_history_path = data_dir.join("prompt-history.json");
    let saved_prompts_path = data_dir.join("saved-prompts.json");
    let mut settings = settings::read_settings(&settings_path);
    if settings::adopt_custom_sound(&mut settings, &sounds_dir) {
        if let Err(error) = settings::persist_settings(&settings_path, &settings) {
            eprintln!("snapshot: could not record the copied custom sound: {error}");
        }
    }

    tauri::Builder::default()
        // 必须第一个注册：WebView2 的用户数据目录是独占锁，
        // 第二个实例抢不到就会静默退出（用户看到的是"双击没反应"）。
        // 交给这个插件拦下来，改成把已有窗口唤到前台。
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            actions::focus_existing_window(app);
        }))
        .plugin(shortcuts::plugin())
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol(media::SCHEME, media::handle)
        .manage(AppState {
            settings_path,
            snapshots_dir,
            default_recording_dirs,
            thumbs_dir,
            text_index: Mutex::default(),
            text_dir: data_dir.join("recognized-text"),
            trash_dir: data_dir.join("trash"),
            trash_lock: Mutex::new(()),
            pets_dir,
            sounds_dir,
            prompt_history: Mutex::new(prompt_history::PromptHistory::load(prompt_history_path)),
            clipboard_history: Mutex::new(clipboard_history::ClipboardHistory::load(
                data_dir.join("clipboard-history.json"),
                data_dir.join("clipboard-history"),
            )),
            saved_prompts: Mutex::new(prompt_library::PromptLibrary::load(saved_prompts_path)),
            pet_catalog_cache: pet_catalog::PetCatalogCache::new(data_dir.join("pet-catalog.json")),
            settings: Mutex::new(settings),
            tracker: Arc::new(Mutex::new(tracker::TrackerState::default())),
            recorder: Mutex::new(recording::Recorder::default()),
            pet_position_persistence: pet_position::PositionPersistence::default(),
            pet_frame_shift: Mutex::new((0, 0)),
            quick_menu_anchor: Mutex::new(None),
            quick_menu_pending_show: AtomicU64::new(0),
            annotate_session: Mutex::new(None),
            app_icons: Mutex::new(HashMap::new()),
            recording_meta_path,
            shortcut_conflicts: Mutex::new(Vec::new()),
            shortcut_registrations: Mutex::new(Vec::new()),
            shortcut_pause_item: Mutex::new(None),
            autostart_item: Mutex::new(None),
            tray_open_item: Mutex::new(None),
            tray_quit_item: Mutex::new(None),
            #[cfg(not(target_os = "macos"))]
            launch_catalog: launchpad_cache::CatalogCache::new(
                data_dir.join("launchpad-catalog.json"),
            ),
            #[cfg(not(target_os = "macos"))]
            launch_icons: Mutex::new(HashMap::new()),
            snapshot_index_lock: Mutex::new(()),
        })
        .setup(move |app| {
            clipboard::keep_alive();
            clipboard_history::start(app.handle().clone());
            if app.state::<AppState>().settings.lock().index_text {
                let handle = app.handle().clone();
                thread::spawn(move || {
                    let _ = recognition::reset(&handle, &handle.state::<AppState>());
                });
            }
            INTERFACE_ENGLISH.store(system_locale_is_english(), Ordering::Relaxed);
            let state = app.state::<AppState>();
            let settings = state.settings.lock().clone();
            let tracker = state.tracker.clone();
            if let Some(window) = app.get_webview_window("pet") {
                let window_scale = window.scale_factor().unwrap_or(1.0).max(0.1);
                let logical_size = window
                    .outer_size()
                    .ok()
                    .filter(|size| size.width > 0 && size.height > 0)
                    .map(|size| {
                        (
                            f64::from(size.width) / window_scale,
                            f64::from(size.height) / window_scale,
                        )
                    })
                    .unwrap_or((80.0, 80.0));
                let to_geom = |m: &tauri::Monitor| {
                    let area = m.work_area();
                    PetMonitorGeometry {
                        origin: *m.position(),
                        size: *m.size(),
                        work_origin: area.position,
                        work_size: area.size,
                        scale: m.scale_factor(),
                    }
                };
                let mut monitors: Vec<PetMonitorGeometry> = window
                    .available_monitors()
                    .unwrap_or_default()
                    .iter()
                    .map(to_geom)
                    .collect();
                let primary_geom = window.primary_monitor().ok().flatten().map(|m| to_geom(&m));
                let primary_index = primary_geom.and_then(|primary| {
                    monitors
                        .iter()
                        .position(|m| m.origin == primary.origin && m.size == primary.size)
                        .or_else(|| {
                            monitors.push(primary);
                            Some(monitors.len() - 1)
                        })
                });
                if let Some(placement) = resolve_initial_pet_placement(
                    settings.pet_position.as_ref(),
                    &monitors,
                    primary_index,
                    logical_size,
                    settings.pet_scale,
                ) {
                    #[cfg(target_os = "windows")]
                    {
                        let _ = placement.logical_position;
                        let _ = os::set_window_bounds(
                            &window,
                            placement.physical_position.x,
                            placement.physical_position.y,
                            placement.physical_size.width,
                            placement.physical_size.height,
                        );
                    }
                    #[cfg(target_os = "macos")]
                    {
                        let _ = (placement.physical_position, placement.physical_size);
                        let _ = window.set_position(placement.logical_position);
                    }
                    #[cfg(target_os = "linux")]
                    {
                        let _ = (placement.physical_position, placement.physical_size);
                        if os::global_coordinates_available() {
                            let _ = window.set_position(placement.logical_position);
                        }
                    }
                }
            }
            // 用户收起过桌宠就保持收起；选任意形象（侧栏圆点）即恢复显示。
            if settings.pet_hidden {
                if let Some(window) = app.get_webview_window("pet") {
                    let _ = window.hide();
                }
            }
            tracker::start_tracker(app.handle().clone(), tracker);
            #[cfg(not(target_os = "macos"))]
            launchpad::preload(app.handle().clone());
            pet_catalog::preload(app.handle().clone());
            #[cfg(target_os = "windows")]
            os::start_pet_visibility(app.handle().clone());

            let failed = shortcuts::register_all(app.handle(), &settings);
            if !failed.is_empty() {
                eprintln!("snapshot: {}", shortcuts::conflict_message(&failed));
                *state.shortcut_conflicts.lock() = failed;
            }

            // 配置里若已勾选自启，启动时把系统启动项与设置对齐（不会默认打开）。
            // 应用被移动过路径时，这一步顺带把启动项里的旧路径刷新掉。
            if settings.launch_on_boot {
                if let Err(error) = os::apply_autostart(true) {
                    eprintln!("snapshot: could not sync autostart entry: {error}");
                }
            }

            let open_settings = MenuItem::with_id(
                app,
                "open-settings",
                ui_text("打开设置", "Settings…"),
                true,
                None::<&str>,
            )?;
            let pause_shortcuts = CheckMenuItem::with_id(
                app,
                "pause-shortcuts",
                ui_text("暂停全局快捷键", "Pause Shortcuts"),
                true,
                settings.shortcuts_paused,
                None::<&str>,
            )?;
            *state.shortcut_pause_item.lock() = Some(pause_shortcuts.clone());
            // 开机启动只在托盘提供；仅做轻量目录检查，不在主线程拉起录制/D-Bus 等重探测。
            let launch_on_boot = if os::autostart_available() {
                let item = CheckMenuItem::with_id(
                    app,
                    "launch-on-boot",
                    ui_text("开机时静默启动", "Open quietly at login"),
                    true,
                    settings.launch_on_boot,
                    None::<&str>,
                )?;
                *state.autostart_item.lock() = Some(item.clone());
                Some(item)
            } else {
                None
            };
            let quit = MenuItem::with_id(
                app,
                "quit",
                ui_text("退出", "Quit Snapshot"),
                true,
                None::<&str>,
            )?;
            *state.tray_open_item.lock() = Some(open_settings.clone());
            *state.tray_quit_item.lock() = Some(quit.clone());
            // 若 WebView 在 setup 期间抢先调用了 set_app_language，补同步一次确保无中英混排。
            let _ = actions::sync_tray_texts(&state);
            let mut menu_items: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> =
                vec![&open_settings, &pause_shortcuts];
            if let Some(item) = launch_on_boot.as_ref() {
                menu_items.push(item);
            }
            menu_items.push(&quit);
            let menu = Menu::with_items(app, &menu_items)?;
            let mut tray = TrayIconBuilder::new()
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open-settings" => actions::show_main_window(app.clone()),
                    "pause-shortcuts" => shortcuts::toggle_from_tray(app),
                    "launch-on-boot" => actions::toggle_autostart_from_tray(app),
                    "quit" => {
                        if let Some(state) = app.try_state::<AppState>() {
                            recording::stop_for_quit(&state);
                        }
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    // Left-click (and Windows double-click) opens the main window where the
                    // tray backend emits click events. Linux tray-icon 0.24 via
                    // libayatana-appindicator has no Activate/click callback — menu only.
                    // Right-click / context menu (打开设置 / 退出) is unchanged.
                    match event {
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                        | TrayIconEvent::DoubleClick {
                            button: MouseButton::Left,
                            ..
                        } => {
                            actions::show_main_window(tray.app_handle().clone());
                        }
                        _ => {}
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            // Linux 上若会话没有 StatusNotifierHost（精简环境 / 无扩展的 GNOME），
            // 托盘会建失败；主窗口与快捷键仍应可用，不能把整个 setup 拖死。
            let tray_available = match tray.build(app) {
                Ok(_) => true,
                Err(error) => {
                    eprintln!(
                        "snapshot: system tray unavailable ({error}); continuing without tray"
                    );
                    false
                }
            };
            // 主窗口在配置里默认隐藏，正常启动时到这里再显示，避免开机自启时闪一下。
            // 没有可用托盘时，自启后仍需保留一个可见入口。
            // macOS：主窗口侧栏用系统 sidebar 材质（毛玻璃），窗口失焦时跟随系统变灰。
            // 窗口本身在配置里是透明的，内容区由前端画成不透明。
            #[cfg(target_os = "macos")]
            if let Some(window) = app.get_webview_window("main") {
                use tauri::window::{Effect, EffectState, EffectsBuilder};
                let _ = window.set_effects(
                    EffectsBuilder::new()
                        .effect(Effect::Sidebar)
                        .state(EffectState::FollowsWindowActiveState)
                        .radius(10.0)
                        .build(),
                );
            }
            // 页面滚动不要橡皮筋：所有非桌宠窗口在创建时关掉 WKWebView 的弹性回弹。
            #[cfg(target_os = "macos")]
            for window in app.webview_windows().values() {
                os::refresh_scroll_bounce(window);
            }
            if should_show_main_window(started_at_login, tray_available) {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // WebKit 可能重建内部滚动视图；聚焦时把弹性回弹再关一次。
            #[cfg(target_os = "macos")]
            if matches!(event, WindowEvent::Focused(true)) {
                if let Some(webview) = window.app_handle().get_webview_window(window.label()) {
                    os::refresh_scroll_bounce(&webview);
                }
            }
            if matches!(event, WindowEvent::Destroyed) {
                if window.label().starts_with("region-") {
                    overlay::discard(window.label());
                } else if window.label().starts_with("pin-") {
                    overlay::emit_status(window.app_handle(), Some(window.label()));
                }
            }
            if matches!(window.label(), "main" | "pet-catalog") {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            } else if window.label() == "launchpad" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    #[cfg(not(target_os = "macos"))]
                    launchpad::conceal(window.app_handle());
                }
            } else if window.label() == "annotate" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.emit("markup-request", ());
                }
            } else if window.label() == "pet" {
                if let WindowEvent::Moved(position) = event {
                    // 边界由前端按可见内容/脚底锚点统一处理。这里若再按整个透明
                    // 方窗的高度限位，会把已落地的角色推离 Dock，并与拖动反复抢位置。
                    let app = window.app_handle().clone();
                    {
                        let Some(state) = app.try_state::<AppState>() else {
                            return;
                        };
                        let (shift_x, shift_y) = *state.pet_frame_shift.lock();
                        let position = settings::PetPosition {
                            x: position.x.saturating_sub(shift_x),
                            y: position.y.saturating_sub(shift_y),
                        };
                        if !state
                            .pet_position_persistence
                            .record(position, std::time::Instant::now())
                        {
                            return;
                        }
                    }
                    thread::spawn(move || loop {
                        let Some(state) = app.try_state::<AppState>() else {
                            return;
                        };
                        match state
                            .pet_position_persistence
                            .next(std::time::Instant::now())
                        {
                            pet_position::NextSave::Wait(delay) => thread::sleep(delay),
                            pet_position::NextSave::Save { position, revision } => {
                                // 全部设置写入仍由同一把锁串行化，避免覆盖同时修改的偏好。
                                // 原生 Moved 只碰内存队列，磁盘同步再慢也不会阻塞下一次移动。
                                {
                                    let mut settings = state.settings.lock();
                                    settings.pet_position = Some(position);
                                    if let Err(error) =
                                        settings::persist_settings(&state.settings_path, &settings)
                                    {
                                        eprintln!("snapshot: could not save pet position: {error}");
                                    }
                                }
                                if state.pet_position_persistence.complete(revision) {
                                    break;
                                }
                            }
                        }
                    });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            actions::set_app_language,
            settings::load_settings,
            polish::save_prompt_settings,
            polish::clear_api_key,
            polish::fetch_models,
            polish::default_prompt,
            pet::select_pet_appearance,
            pet::set_pet_frame_shift,
            #[cfg(target_os = "macos")]
            pet::set_pet_bounds,
            pet::set_pet_hitbox,
            pet::pet_animation_duration,
            pet::add_pet_assets,
            pet_catalog::fetch_pet_catalog,
            pet_catalog::show_pet_catalog,
            pet_catalog::install_catalog_pet,
            prompt_library::show_prompt_library,
            prompt_library::list_saved_prompts,
            prompt_library::save_saved_prompt,
            prompt_library::delete_saved_prompt,
            pet::hide_pet,
            pet::delete_pet_asset,
            settings::save_shortcuts,
            shortcuts::get_shortcut_conflicts,
            settings::save_preferences,
            settings::import_custom_sound,
            tracker::get_previous_app,
            tracker::list_capturable_windows,
            #[cfg(target_os = "macos")]
            os::permissions::authorize_screen_capture,
            recording::get_recording_status,
            recording::start_recording,
            recording::stop_recording,
            polish::polish_text,
            snapshots::list_snapshots,
            recognition::copy_image_text,
            recognition::search_image_text,
            library::set_media_flags,
            library::history_storage,
            library::clear_thumbnails,
            snapshots::open_snapshots_dir,
            snapshots::get_snapshot_dir,
            recording::open_recordings_dir,
            recording::open_recording_location,
            recording::get_recording_dir,
            recording::list_recordings,
            recording::delete_recordings,
            snapshots::delete_snapshots,
            trash::list_trash,
            trash::restore_trash,
            trash::purge_trash,
            snapshots::copy_snapshot,
            prompt_history::list_prompt_history,
            prompt_history::delete_prompt_history,
            clipboard_history::list_clipboard_history,
            clipboard_history::delete_clipboard_history,
            clipboard_history::copy_clipboard_history,
            clipboard::copy_text,
            clipboard::read_clipboard_text,
            capabilities::platform_capabilities,
            actions::show_quick_menu,
            actions::resize_quick_menu,
            actions::hide_quick_menu,
            actions::run_action,
            #[cfg(not(target_os = "macos"))]
            launchpad::show_launchpad,
            #[cfg(not(target_os = "macos"))]
            launchpad::hide_launchpad,
            #[cfg(not(target_os = "macos"))]
            launchpad::launchpad_state,
            #[cfg(not(target_os = "macos"))]
            launchpad::save_launchpad,
            #[cfg(not(target_os = "macos"))]
            launchpad::launch_app,
            overlay::finish_region,
            overlay::show_overlay,
            overlay::pin_snapshot,
            overlay::overlay_status,
            capture::get_annotate_session,
            capture::commit_markup,
            snapshots::annotate_snapshot,
            capture::annotate_close,
        ])
        .run(context)
        .expect("运行 snapshot 失败");
}

#[cfg(test)]
mod pet_asset_tests {
    use super::*;

    #[test]
    fn platform_windows_exclude_launchpad_only_on_macos() {
        let mut config: tauri::Config =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        configure_platform_windows(&mut config);
        let labels: Vec<_> = config
            .app
            .windows
            .iter()
            .map(|window| window.label.as_str())
            .collect();
        assert_eq!(labels.contains(&"launchpad"), !cfg!(target_os = "macos"));
        for label in ["main", "pet", "quick-menu", "annotate", "pet-catalog"] {
            assert!(labels.contains(&label));
        }
    }

    #[test]
    fn content_windows_use_normal_window_level() {
        let config: tauri::Config =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        for label in ["main", "annotate", "pet-catalog"] {
            let window = config
                .app
                .windows
                .iter()
                .find(|window| window.label == label)
                .unwrap_or_else(|| panic!("missing window config: {label}"));
            assert!(
                !window.always_on_top,
                "{label} window should use normal window level"
            );
        }
    }

    /// 老配置含已废弃的录制目录绑定与（Win/mac 上）不支持的滚动长截图：
    /// 移除它们，补出新动作，保留其它已有绑定。
    #[test]
    fn old_settings_migrate_shortcut_actions() {
        let path = std::env::temp_dir().join("snapshot-settings-migration.json");
        let legacy = r#"{
            "baseUrl": "https://api.example.com/v1",
            "model": "demo",
            "templates": [{"id":"builtin-default","name":"内置","content":"x","builtin":true}],
            "activeTemplateId": "builtin-default",
            "selectedAppearanceId": "app-icon",
            "petAssets": [],
            "saveDir": "~/LegacyCaptures",
            "shortcuts": [
                {"action":"snapshot","accelerator":"Alt+Shift+2"},
                {"action":"record","accelerator":null},
                {"action":"recordings","accelerator":"Alt+Shift+R"},
                {"action":"polish","accelerator":null},
                {"action":"scrolling","accelerator":null}
            ]
        }"#;
        fs::write(&path, legacy).expect("写测试配置失败");

        let settings = settings::read_settings(&path);
        let actions: Vec<&str> = settings
            .shortcuts
            .iter()
            .map(|item| item.action.as_str())
            .collect();
        // 平台不支持的动作（如 Win/mac 的 scrolling）不应被迁移补回
        #[cfg(target_os = "linux")]
        assert_eq!(
            actions,
            vec![
                "snapshot",
                "record",
                "polish",
                "scrolling",
                "region",
                "markup",
                "pin",
                "pins",
                "fullscreen",
                "prompts",
                "palette"
            ]
        );
        #[cfg(not(target_os = "linux"))]
        assert_eq!(
            actions,
            vec![
                "snapshot",
                "record",
                "polish",
                "region",
                "markup",
                "pin",
                "pins",
                "fullscreen",
                "prompts",
                "palette"
            ]
        );

        // 已绑定的键不能在迁移中丢失
        let snapshot = settings
            .shortcuts
            .iter()
            .find(|item| item.action == "snapshot")
            .unwrap();
        assert_eq!(snapshot.accelerator.as_deref(), Some("Alt+Shift+2"));
        // 新补的那条应当是未绑定状态
        let fullscreen = settings
            .shortcuts
            .iter()
            .find(|item| item.action == "fullscreen")
            .unwrap();
        assert!(fullscreen.accelerator.is_none());
        let prompts = settings
            .shortcuts
            .iter()
            .find(|item| item.action == "prompts")
            .unwrap();
        assert_eq!(
            prompts.accelerator.as_deref(),
            Some("CommandOrControl+Shift+P")
        );

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn prompt_shortcut_does_not_duplicate_an_existing_binding() {
        let path = std::env::temp_dir().join(format!(
            "snapshot-settings-prompt-shortcut-{}.json",
            std::process::id()
        ));
        let legacy = r#"{
            "baseUrl":"",
            "model":"",
            "templates":[],
            "activeTemplateId":"builtin-default",
            "shortcuts":[{"action":"polish","accelerator":"CommandOrControl+Shift+P"}]
        }"#;
        fs::write(&path, legacy).expect("写测试配置失败");
        let settings = settings::read_settings(&path);
        let prompts = settings
            .shortcuts
            .iter()
            .find(|item| item.action == "prompts")
            .unwrap();
        assert!(prompts.accelerator.is_none());
        let polish = settings
            .shortcuts
            .iter()
            .find(|item| item.action == "polish")
            .unwrap();
        assert_eq!(
            polish.accelerator.as_deref(),
            Some("CommandOrControl+Shift+P")
        );
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn pet_bottom_stops_at_work_area_edge() {
        // 底部任务栏：工作区底边 1040，136px 高的桌宠最多把左上角放到 904。
        assert_eq!(pet_top_limit(1040, 136), 904);
        // 副屏在负坐标时同样按所在屏幕的工作区算。
        assert_eq!(pet_top_limit(-80, 200), -280);
        // 桌宠本身比工作区还高时，也优先守住底边，不让脚落到任务栏下面。
        assert_eq!(pet_top_limit(600, 900), -300);
    }

    #[test]
    fn restores_negative_pet_x_when_maximum_side_overlaps_monitor() {
        let size = PhysicalSize::new(1920, 1080);
        assert_eq!(max_pet_side(size, 100), 411);
        // 初始 80px 方窗完全在屏幕左侧，最终方窗仍可让可见 body 贴住左边。
        assert!(can_restore_pet_position(
            &settings::PetPosition { x: -300, y: 400 },
            PhysicalPosition::new(0, 0),
            size,
            80,
            100,
        ));
    }

    #[test]
    fn restores_pet_x_when_transparent_right_edge_is_offscreen() {
        // x 保持 1900，初始 80px 窗口的右侧超出屏幕也允许恢复。
        assert!(can_restore_pet_position(
            &settings::PetPosition { x: 1900, y: 400 },
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(1920, 1080),
            80,
            100,
        ));
    }

    #[test]
    fn rejects_pet_positions_far_from_every_monitor() {
        let monitors = [
            (PhysicalPosition::new(0, 0), PhysicalSize::new(1920, 1080)),
            (
                PhysicalPosition::new(-2560, 0),
                PhysicalSize::new(2560, 1440),
            ),
        ];
        for (x, y) in [
            (-10000, 400),
            (10000, 400),
            (400, -10000),
            (400, 10000),
            (i32::MIN, 400),
            (i32::MAX, i32::MAX),
        ] {
            let saved = settings::PetPosition { x, y };
            assert!(!monitors.iter().any(|(origin, size)| {
                can_restore_pet_position(&saved, *origin, *size, 80, 100)
            }));
        }
    }

    #[test]
    fn restores_pet_on_negative_origin_high_dpi_monitor_in_physical_pixels() {
        // 200% DPI 的 4K 屏仍使用 3840×2160 物理尺寸，不除以或再乘 DPI。
        let size = PhysicalSize::new(3840, 2160);
        assert_eq!(max_pet_side(size, 100), 821);
        assert_eq!(max_pet_side(size, 150), 1232);
        assert!(can_restore_pet_position(
            &settings::PetPosition { x: -4800, y: -2000 },
            PhysicalPosition::new(-3840, -2160),
            size,
            160,
            150,
        ));
    }

    #[test]
    fn pet_restore_requires_horizontal_overlap_and_keeps_vertical_safety() {
        for (x, y, expected) in [
            (-411, 400, false),
            (-410, 400, true),
            (1920, 400, false),
            (400, -1, false),
            (400, 1000, true),
            (400, 1001, false),
        ] {
            assert_eq!(
                can_restore_pet_position(
                    &settings::PetPosition { x, y },
                    PhysicalPosition::new(0, 0),
                    PhysicalSize::new(1920, 1080),
                    80,
                    100,
                ),
                expected,
                "position ({x}, {y})",
            );
        }
    }

    #[test]
    fn mixed_dpi_secondary_pet_restore_uses_target_monitor_height_and_logical_position() {
        let monitors = [
            PetMonitorGeometry {
                origin: PhysicalPosition::new(0, 0),
                size: PhysicalSize::new(3024, 1964),
                work_origin: PhysicalPosition::new(0, 50),
                work_size: PhysicalSize::new(3024, 1814),
                scale: 2.0,
            },
            PetMonitorGeometry {
                origin: PhysicalPosition::new(1512, 0),
                size: PhysicalSize::new(1920, 1080),
                work_origin: PhysicalPosition::new(1512, 25),
                work_size: PhysicalSize::new(1920, 1015),
                scale: 1.0,
            },
            PetMonitorGeometry {
                origin: PhysicalPosition::new(-1920, 0),
                size: PhysicalSize::new(1920, 1080),
                work_origin: PhysicalPosition::new(-1920, 0),
                work_size: PhysicalSize::new(1920, 1040),
                scale: 1.0,
            },
        ];
        // Pet parked near the bottom of the 1x right secondary monitor (x = 3200, y = 1000, height = 80 -> 1000 + 80 <= 1080).
        // Using the 2x primary outer height (160) would have falsely rejected 1000 + 160 > 1080.
        let saved = settings::PetPosition { x: 3200, y: 1000 };
        let restored =
            resolve_initial_pet_placement(Some(&saved), &monitors, Some(0), (80.0, 80.0), 100)
                .expect("应当在 1x 右副屏恢复");
        // Clamped to work-area bottom (25 + 1015 - 80 = 960), with 1x logical position (3200, 960)
        // rather than being halved by the 2x primary window scale to (1600, 480).
        assert_eq!(restored.physical_position, PhysicalPosition::new(3200, 960));
        assert_eq!(restored.physical_size, PhysicalSize::new(80, 80));
        assert_eq!(
            restored.logical_position,
            tauri::LogicalPosition::new(3200.0, 960.0)
        );

        // Negative-origin 1x left secondary monitor similarly preserves (-1200, 960) logical coords.
        let saved_left = settings::PetPosition { x: -1200, y: 1000 };
        let restored_left =
            resolve_initial_pet_placement(Some(&saved_left), &monitors, Some(0), (80.0, 80.0), 100)
                .expect("应当在 1x 左副屏恢复");
        assert_eq!(
            restored_left.logical_position,
            tauri::LogicalPosition::new(-1200.0, 960.0)
        );
    }

    #[test]
    fn login_startup_stays_hidden_when_the_tray_is_available() {
        assert!(should_show_main_window(false, true));
        assert!(!should_show_main_window(true, true));
        assert!(should_show_main_window(false, false));
        assert!(should_show_main_window(true, false));
    }
}
