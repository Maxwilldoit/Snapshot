mod actions;
mod capabilities;
mod capture;
mod capture_timing;
mod clipboard;
#[cfg(not(feature = "lite"))]
mod clipboard_history;
#[cfg(not(any(target_os = "macos", feature = "lite")))]
mod launchpad;
#[cfg(not(any(target_os = "macos", feature = "lite")))]
mod launchpad_cache;
mod library;
mod media;
mod overlay;
#[cfg(not(feature = "lite"))]
mod pet;
#[cfg(not(feature = "lite"))]
mod pet_alpha;
#[cfg(not(feature = "lite"))]
mod pet_catalog;
#[cfg(not(feature = "lite"))]
mod pet_key;
#[cfg(not(feature = "lite"))]
mod pet_layout;
#[cfg(not(feature = "lite"))]
mod pet_position;
#[cfg(not(feature = "lite"))]
mod pet_walk;
#[cfg(not(feature = "lite"))]
mod polish;
#[cfg(not(feature = "lite"))]
mod prompt_history;
#[cfg(not(feature = "lite"))]
mod prompt_library;
mod recognition;
mod recording;
mod settings;
mod shortcuts;
mod snapshots;
mod storage;
mod tracker;
mod trash;
mod updater;

// 三端各一套原生实现（os/windows、os/macos、os/linux），对外提供同名的一组函数：
// 录制、带光标截图、还原最小化、开机自启、取图标、打开文件夹、本机能力。
// 共享代码通过 `os::xxx` 调用原生能力。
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
#[cfg(not(target_os = "macos"))]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::TrayIconBuilder,
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State, WindowEvent,
};
use xcap::Monitor;
#[cfg(not(target_os = "macos"))]
use xcap::Window;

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
    #[cfg(not(feature = "lite"))]
    pets_dir: PathBuf,
    /// 导入时复制进来的自定义快门声（只留当前那一份）
    sounds_dir: PathBuf,
    #[cfg(not(feature = "lite"))]
    prompt_history: Mutex<prompt_history::PromptHistory>,
    #[cfg(not(feature = "lite"))]
    clipboard_history: Mutex<clipboard_history::ClipboardHistory>,
    #[cfg(not(feature = "lite"))]
    saved_prompts: Mutex<prompt_library::PromptLibrary>,
    #[cfg(not(feature = "lite"))]
    pet_catalog_cache: pet_catalog::PetCatalogCache,
    settings: Mutex<settings::Settings>,
    tracker: Arc<Mutex<tracker::TrackerState>>,
    recorder: Mutex<recording::Recorder>,
    /// 移动事件不拿设置锁；停稳后由唯一后台任务保存最新位置。
    #[cfg(not(feature = "lite"))]
    pet_position_persistence: pet_position::PositionPersistence,
    /// 放大去容纳超出基准画布的动作时，窗口左上角相对平时那个方窗的偏移（物理像素）。
    /// 存位置时减掉它，下次启动仍从方窗的位置摆。
    #[cfg(not(feature = "lite"))]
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
    shortcut_capture: Mutex<Option<shortcuts::ShortcutCapture>>,
    shortcut_pause_item: Mutex<Option<CheckMenuItem<tauri::Wry>>>,
    /// 托盘「开机时静默启动」勾选项；系统写不进启动项时把勾选同步回真实状态。
    autostart_item: Mutex<Option<CheckMenuItem<tauri::Wry>>>,
    // 重叠贴图的角落相同时，优先解锁最后锁定的那张。
    locked_pins: Mutex<Vec<String>>,
    unlock_pins_item: Mutex<Option<MenuItem<tauri::Wry>>>,
    tray_open_item: Mutex<Option<MenuItem<tauri::Wry>>>,
    tray_quit_item: Mutex<Option<MenuItem<tauri::Wry>>>,
    tray_updater: updater::TrayUpdater,
    #[cfg(not(any(target_os = "macos", feature = "lite")))]
    launch_catalog: launchpad_cache::CatalogCache,
    #[cfg(not(any(target_os = "macos", feature = "lite")))]
    launch_icons: Mutex<HashMap<String, Vec<u8>>>,
    /// 快照索引的读改写必须原子化；否则并发截图会互相覆盖历史记录。
    snapshot_index_lock: Mutex<()>,
}

static INTERFACE_ENGLISH: AtomicBool = AtomicBool::new(false);
pub(crate) const MEDIA_FOLDER: &str = if cfg!(feature = "lite") {
    "Snapshot Lite"
} else {
    "Snapshot"
};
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

fn should_show_main_window(started_at_login: bool, tray_available: bool) -> bool {
    !started_at_login || !tray_available
}

/// Called from worker threads. A click can arrive while the same view is warming up.
fn configured_window(app: &AppHandle, label: &str) -> Result<tauri::WebviewWindow, String> {
    static BUILD: Mutex<()> = Mutex::new(());
    if let Some(window) = app.get_webview_window(label) {
        return Ok(window);
    }
    let _guard = BUILD.lock();
    if let Some(window) = app.get_webview_window(label) {
        return Ok(window);
    }
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == label)
        .ok_or_else(|| {
            format!(
                "{}: {label}",
                ui_text("缺少窗口配置", "Missing window configuration")
            )
        })?;
    let window = tauri::WebviewWindowBuilder::from_config(app, config)
        .and_then(|builder| builder.build())
        .map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    os::refresh_scroll_bounce(&window);
    Ok(window)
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
    // Filter before Tauri allocates webviews. Lite opens the editor on first use.
    config.app.windows.retain_mut(|window| {
        if cfg!(feature = "lite") {
            match window.label.as_str() {
                "pet" | "pet-catalog" | "launchpad" => return false,
                "annotate" => window.create = false,
                "main" => {
                    window.title = "Snapshot Lite".into();
                    window.width = 740.;
                    window.height = 500.;
                    window.min_width = Some(640.);
                    window.min_height = Some(420.);
                }
                _ => {}
            }
        }
        !cfg!(target_os = "macos") || window.label != "launchpad"
    });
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
    #[cfg(not(feature = "lite"))]
    let pets_dir = data_dir.join("pets");
    let sounds_dir = data_dir.join("sounds");
    let recording_meta_path = data_dir.join("recording-meta.json");
    #[cfg(not(feature = "lite"))]
    let prompt_history_path = data_dir.join("prompt-history.json");
    #[cfg(not(feature = "lite"))]
    let saved_prompts_path = data_dir.join("saved-prompts.json");
    let mut settings = settings::read_settings(&settings_path);
    if settings::adopt_custom_sound(&mut settings, &sounds_dir) {
        match settings::persist_settings(&settings_path, &settings) {
            Ok(()) => {
                if let Some(path) = settings.custom_sound_path.as_deref() {
                    settings::prune_custom_sounds(&sounds_dir, Path::new(path));
                }
            }
            Err(error) => {
                eprintln!("snapshot: could not record the copied custom sound: {error}");
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[cfg(not(feature = "lite"))]
    let can_place_pet = os::global_coordinates_available();
    tauri::Builder::default()
        // 必须第一个注册：WebView2 的用户数据目录是独占锁，
        // 第二个实例抢不到就会静默退出（用户看到的是"双击没反应"）。
        // 交给这个插件拦下来，改成把已有窗口唤到前台。
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            actions::focus_existing_window(app);
        }))
        .plugin(shortcuts::plugin())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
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
            #[cfg(not(feature = "lite"))]
            pets_dir,
            sounds_dir,
            #[cfg(not(feature = "lite"))]
            prompt_history: Mutex::new(prompt_history::PromptHistory::load(prompt_history_path)),
            #[cfg(not(feature = "lite"))]
            clipboard_history: Mutex::new(clipboard_history::ClipboardHistory::load(
                data_dir.join("clipboard-history.json"),
                data_dir.join("clipboard-history"),
            )),
            #[cfg(not(feature = "lite"))]
            saved_prompts: Mutex::new(prompt_library::PromptLibrary::load(saved_prompts_path)),
            #[cfg(not(feature = "lite"))]
            pet_catalog_cache: pet_catalog::PetCatalogCache::new(data_dir.join("pet-catalog.json")),
            settings: Mutex::new(settings),
            tracker: Arc::new(Mutex::new(tracker::TrackerState::default())),
            recorder: Mutex::new(recording::Recorder::default()),
            #[cfg(not(feature = "lite"))]
            pet_position_persistence: pet_position::PositionPersistence::default(),
            #[cfg(not(feature = "lite"))]
            pet_frame_shift: Mutex::new((0, 0)),
            quick_menu_anchor: Mutex::new(None),
            quick_menu_pending_show: AtomicU64::new(0),
            annotate_session: Mutex::new(None),
            app_icons: Mutex::new(HashMap::new()),
            recording_meta_path,
            shortcut_conflicts: Mutex::new(Vec::new()),
            shortcut_registrations: Mutex::new(Vec::new()),
            shortcut_capture: Mutex::new(None),
            shortcut_pause_item: Mutex::new(None),
            autostart_item: Mutex::new(None),
            locked_pins: Mutex::default(),
            unlock_pins_item: Mutex::new(None),
            tray_open_item: Mutex::new(None),
            tray_quit_item: Mutex::new(None),
            tray_updater: updater::TrayUpdater::default(),
            #[cfg(not(any(target_os = "macos", feature = "lite")))]
            launch_catalog: launchpad_cache::CatalogCache::new(
                data_dir.join("launchpad-catalog.json"),
            ),
            #[cfg(not(any(target_os = "macos", feature = "lite")))]
            launch_icons: Mutex::new(HashMap::new()),
            snapshot_index_lock: Mutex::new(()),
        })
        .setup(move |app| {
            clipboard::keep_alive();
            #[cfg(target_os = "windows")]
            if let Some(menu) = app.get_webview_window("quick-menu") {
                if let Err(error) = os::disable_menu_transitions(&menu) {
                    eprintln!("snapshot: {error}");
                }
            }
            #[cfg(not(feature = "lite"))]
            {
                clipboard_history::start(app.handle().clone());
                let ocr_handle = app.handle().clone();
                thread::spawn(move || {
                    recognition::reset(&ocr_handle, &ocr_handle.state::<AppState>());
                });
            }
            INTERFACE_ENGLISH.store(system_locale_is_english(), Ordering::Relaxed);
            let state = app.state::<AppState>();
            recording::recover_interrupted(app.handle(), &state.recording_meta_path);
            let settings = state.settings.lock().clone();
            #[cfg(not(feature = "lite"))]
            {
                if let Some(window) = app.get_webview_window("pet") {
                    if let Some(placement) = pet_position::initial_placement(
                        &window,
                        settings.pet_position.as_ref(),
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
                            if can_place_pet {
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
            }
            // Lite picks a window explicitly. Linux scrolling capture still needs the last focused window.
            if !cfg!(feature = "lite") || cfg!(target_os = "linux") {
                tracker::start_tracker(app.handle().clone(), state.tracker.clone());
            }
            #[cfg(not(feature = "lite"))]
            {
                #[cfg(not(target_os = "macos"))]
                launchpad::preload(app.handle().clone());
                pet_catalog::preload(app.handle().clone());
                overlay::preload(app.handle().clone());
                #[cfg(target_os = "windows")]
                os::start_pet_visibility(app.handle().clone());
            }
            updater::preload(app.handle().clone());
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
            let unlock_pins = MenuItem::with_id(
                app,
                "unlock-pins",
                ui_text("解锁全部贴图", "Unlock Pinned Images"),
                false,
                None::<&str>,
            )?;
            *state.unlock_pins_item.lock() = Some(unlock_pins.clone());
            let quit = MenuItem::with_id(
                app,
                "quit",
                ui_text("退出", "Quit Snapshot"),
                true,
                None::<&str>,
            )?;
            *state.tray_open_item.lock() = Some(open_settings.clone());
            *state.tray_quit_item.lock() = Some(quit.clone());
            let top_sep = PredefinedMenuItem::separator(app)?;
            let mid_sep = PredefinedMenuItem::separator(app)?;
            let bottom_sep = PredefinedMenuItem::separator(app)?;
            let (version_item, update_item) = updater::init_tray_items(app, &state)?;
            // 若 WebView 在 setup 期间抢先调用了 set_app_language，补同步一次确保无中英混排。
            let _ = actions::sync_tray_texts(&state);
            let mut menu_items: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> =
                vec![&open_settings, &unlock_pins, &top_sep, &pause_shortcuts];
            if let Some(item) = launch_on_boot.as_ref() {
                menu_items.push(item);
            }
            menu_items.extend([
                &mid_sep as &dyn tauri::menu::IsMenuItem<tauri::Wry>,
                &version_item,
                &update_item,
                &bottom_sep,
                &quit,
            ]);
            let menu = Menu::with_items(app, &menu_items)?;
            let mut tray = TrayIconBuilder::new()
                .menu(&menu)
                .show_menu_on_left_click(cfg!(target_os = "macos"))
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open-settings" => actions::show_main_window(app.clone()),
                    "unlock-pins" => {
                        if let Err(error) = overlay::toggle_pins(app, true) {
                            use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
                            app.dialog()
                                .message(error)
                                .title(ui_text("无法解锁贴图", "Couldn’t unlock pinned images"))
                                .kind(MessageDialogKind::Error)
                                .show(|_| {});
                        }
                    }
                    "pause-shortcuts" => shortcuts::toggle_from_tray(app),
                    "launch-on-boot" => actions::toggle_autostart_from_tray(app),
                    "check-update" => updater::handle_tray_click(app),
                    "quit" => {
                        if let Some(state) = app.try_state::<AppState>() {
                            recording::stop_for_quit(&state);
                        }
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    // macOS 菜单栏托盘与 Tailscale 一致：左键直接展开下拉菜单，点「打开设置」唤起主窗口；
                    // Windows 托盘左键（或双击）打开主窗口、右键展开菜单。
                    #[cfg(not(target_os = "macos"))]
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
                    #[cfg(target_os = "macos")]
                    let _ = (tray, event);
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
        .on_window_event(move |window, event| {
            if window.label() == "main"
                && matches!(
                    event,
                    WindowEvent::Focused(false)
                        | WindowEvent::CloseRequested { .. }
                        | WindowEvent::Destroyed
                )
            {
                if let Some(state) = window.try_state::<AppState>() {
                    state.shortcut_capture.lock().take();
                }
            }
            // WebKit 可能重建内部滚动视图；聚焦时把弹性回弹再关一次。
            #[cfg(target_os = "macos")]
            if matches!(event, WindowEvent::Focused(true)) {
                if let Some(webview) = window.app_handle().get_webview_window(window.label()) {
                    os::refresh_scroll_bounce(&webview);
                }
            }
            if window.label().starts_with("pin-")
                && matches!(
                    event,
                    WindowEvent::Moved(_)
                        | WindowEvent::Resized(_)
                        | WindowEvent::ScaleFactorChanged { .. }
                )
            {
                overlay::unlock::geometry_changed(window);
            }
            if matches!(event, WindowEvent::Destroyed) {
                if window.label() == overlay::REGION_LABEL {
                    overlay::discard();
                } else if window.label().starts_with("pin-") {
                    overlay::emit_status(window.app_handle(), Some(window.label()));
                }
            }
            if window.label() == overlay::REGION_LABEL {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    overlay::close_picker(window.app_handle());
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
                    #[cfg(not(any(target_os = "macos", feature = "lite")))]
                    launchpad::conceal(window.app_handle());
                }
            } else if window.label() == "annotate" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.emit("markup-request", ());
                }
            } else if window.label() == "pet" {
                #[cfg(not(feature = "lite"))]
                if let WindowEvent::Moved(position) = event {
                    #[cfg(target_os = "linux")]
                    if !can_place_pet {
                        return;
                    }
                    // 边界由前端按可见内容/脚底锚点统一处理。这里若再按整个透明
                    // 方窗的高度限位，会把已落地的角色推离 Dock，并与拖动反复抢位置。
                    let app = window.app_handle().clone();
                    {
                        let Some(state) = app.try_state::<AppState>() else {
                            return;
                        };
                        let (shift_x, shift_y) = *state.pet_frame_shift.lock();
                        let position = settings::PetPosition::new(
                            position.x.saturating_sub(shift_x),
                            position.y.saturating_sub(shift_y),
                        );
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
                            pet_position::NextSave::Save {
                                mut position,
                                revision,
                            } => {
                                // Query the actual display only after movement settles, outside both locks.
                                if let Some(window) = app.get_webview_window("pet") {
                                    position.remember_display(&window);
                                }
                                if !state.pet_position_persistence.is_current(revision) {
                                    continue;
                                }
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
            #[cfg(not(feature = "lite"))]
            polish::save_prompt_settings,
            #[cfg(not(feature = "lite"))]
            polish::clear_api_key,
            #[cfg(not(feature = "lite"))]
            polish::fetch_models,
            #[cfg(not(feature = "lite"))]
            polish::default_prompt,
            #[cfg(not(feature = "lite"))]
            pet::select_pet_appearance,
            #[cfg(not(feature = "lite"))]
            pet::set_pet_frame_shift,
            #[cfg(target_os = "macos")]
            #[cfg(not(feature = "lite"))]
            pet::set_pet_bounds,
            #[cfg(target_os = "windows")]
            #[cfg(not(feature = "lite"))]
            pet::set_pet_hitbox,
            #[cfg(not(feature = "lite"))]
            pet::pet_animation_duration,
            #[cfg(not(feature = "lite"))]
            pet::add_pet_assets,
            #[cfg(not(feature = "lite"))]
            pet_catalog::fetch_pet_catalog,
            #[cfg(not(feature = "lite"))]
            pet_catalog::prepare_pet_catalog,
            #[cfg(not(feature = "lite"))]
            pet_catalog::show_pet_catalog,
            #[cfg(not(feature = "lite"))]
            pet_catalog::install_catalog_pet,
            #[cfg(not(feature = "lite"))]
            prompt_library::show_prompt_library,
            #[cfg(not(feature = "lite"))]
            prompt_library::list_saved_prompts,
            #[cfg(not(feature = "lite"))]
            prompt_library::save_saved_prompt,
            #[cfg(not(feature = "lite"))]
            prompt_library::delete_saved_prompt,
            #[cfg(not(feature = "lite"))]
            pet::hide_pet,
            #[cfg(not(feature = "lite"))]
            pet::delete_pet_asset,
            settings::save_shortcuts,
            shortcuts::set_shortcut_capture,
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
            #[cfg(not(feature = "lite"))]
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
            #[cfg(not(feature = "lite"))]
            prompt_history::list_prompt_history,
            #[cfg(not(feature = "lite"))]
            prompt_history::delete_prompt_history,
            #[cfg(not(feature = "lite"))]
            clipboard_history::list_clipboard_apps,
            #[cfg(not(feature = "lite"))]
            clipboard_history::list_clipboard_history,
            #[cfg(not(feature = "lite"))]
            clipboard_history::delete_clipboard_history,
            #[cfg(not(feature = "lite"))]
            clipboard_history::copy_clipboard_history,
            clipboard::copy_text,
            #[cfg(not(feature = "lite"))]
            clipboard::read_clipboard_text,
            capabilities::platform_capabilities,
            actions::show_quick_menu,
            actions::resize_quick_menu,
            actions::hide_quick_menu,
            actions::run_action,
            #[cfg(not(any(target_os = "macos", feature = "lite")))]
            launchpad::show_launchpad,
            #[cfg(not(any(target_os = "macos", feature = "lite")))]
            launchpad::hide_launchpad,
            #[cfg(not(any(target_os = "macos", feature = "lite")))]
            launchpad::launchpad_state,
            #[cfg(not(any(target_os = "macos", feature = "lite")))]
            launchpad::save_launchpad,
            #[cfg(not(any(target_os = "macos", feature = "lite")))]
            launchpad::launch_app,
            overlay::current_region,
            overlay::cancel_region,
            overlay::finish_region,
            overlay::show_overlay,
            overlay::pin_snapshot,
            overlay::set_pin_locked,
            overlay::overlay_status,
            capture::get_annotate_session,
            capture::commit_markup,
            snapshots::annotate_snapshot,
            capture::annotate_close,
        ])
        .build(context)
        .expect("运行 snapshot 失败")
        .run(|_app, _event| {
            if let tauri::RunEvent::ExitRequested { .. } = _event {
                recording::stop_for_quit(&_app.state::<AppState>());
            }
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                os::reopen_main_window(_app);
            }
        });
}

#[cfg(test)]
mod pet_asset_tests {
    use super::*;

    #[test]
    fn platform_windows_only_create_required_views() {
        let mut config: tauri::Config =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        configure_platform_windows(&mut config);
        let labels: Vec<_> = config
            .app
            .windows
            .iter()
            .map(|window| window.label.as_str())
            .collect();
        let editor = config
            .app
            .windows
            .iter()
            .find(|w| w.label == "annotate")
            .unwrap();
        assert_eq!(editor.create, !cfg!(feature = "lite"));
        if cfg!(feature = "lite") {
            assert_eq!(labels, ["main", "quick-menu", "annotate"]);
            return;
        }
        assert_eq!(labels.contains(&"launchpad"), !cfg!(target_os = "macos"));
        assert!(
            !config
                .app
                .windows
                .iter()
                .find(|w| w.label == "pet-catalog")
                .unwrap()
                .create
        );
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

    #[test]
    #[cfg(not(feature = "lite"))]
    fn old_settings_keep_supported_shortcuts_and_drop_retired_actions() {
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
                {"action":"fullscreen","accelerator":"Alt+Shift+F"},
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
        assert_eq!(
            actions,
            vec![
                "snapshot",
                "record",
                "polish",
                #[cfg(target_os = "linux")]
                "scrolling",
                "region",
                "markup",
                "pin",
                "pins",
                "prompts",
                "palette",
            ]
        );

        // 已绑定的键不能在迁移中丢失
        let snapshot = settings
            .shortcuts
            .iter()
            .find(|item| item.action == "snapshot")
            .unwrap();
        assert_eq!(snapshot.accelerator.as_deref(), Some("Alt+Shift+2"));
        assert!(settings
            .shortcuts
            .iter()
            .any(|item| item.action == "record" && item.accelerator.is_none()));
        // 新补的那条应当是未绑定状态
        let region = settings
            .shortcuts
            .iter()
            .find(|item| item.action == "region")
            .unwrap();
        assert!(region.accelerator.is_none());
        let prompts = settings
            .shortcuts
            .iter()
            .find(|item| item.action == "prompts")
            .unwrap();
        assert!(prompts.accelerator.is_none());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn fresh_settings_use_the_default_shortcuts() {
        let bindings = settings::Settings::default().shortcuts;
        shortcuts::validate(&bindings).unwrap();
        let assigned: std::collections::HashMap<_, _> = bindings
            .iter()
            .filter_map(|binding| Some((binding.action.as_str(), binding.accelerator.as_deref()?)))
            .collect();
        let prefix = if cfg!(target_os = "macos") {
            "Control+"
        } else {
            "Alt+Shift+"
        };
        let expected: std::collections::HashMap<_, _> = [
            ("record", "R"),
            ("snapshot", "1"),
            ("region", "2"),
            ("markup", "3"),
            ("pin", "Q"),
            ("pins", "W"),
            #[cfg(not(feature = "lite"))]
            ("polish", "A"),
            #[cfg(not(feature = "lite"))]
            ("prompts", "S"),
            ("palette", "D"),
        ]
        .into_iter()
        .map(|(action, key)| (action, format!("{prefix}{key}")))
        .collect();
        let expected_refs: std::collections::HashMap<_, _> = expected
            .iter()
            .map(|(&action, value)| (action, value.as_str()))
            .collect();
        assert_eq!(assigned, expected_refs);
    }

    #[test]
    #[cfg(not(feature = "lite"))]
    fn missing_actions_do_not_take_over_an_existing_binding() {
        let path = std::env::temp_dir().join(format!(
            "snapshot-settings-prompt-shortcut-{}.json",
            std::process::id()
        ));
        let prompts_default = if cfg!(target_os = "macos") {
            "Control+S"
        } else {
            "Alt+Shift+S"
        };
        let legacy = format!(
            r#"{{
            "baseUrl":"",
            "model":"",
            "templates":[],
            "activeTemplateId":"builtin-default",
            "shortcuts":[{{"action":"polish","accelerator":"{prompts_default}"}}]
        }}"#
        );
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
        assert_eq!(polish.accelerator.as_deref(), Some(prompts_default));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn login_startup_stays_hidden_when_the_tray_is_available() {
        assert!(should_show_main_window(false, true));
        assert!(!should_show_main_window(true, true));
        assert!(should_show_main_window(false, false));
        assert!(should_show_main_window(true, false));
    }
}
