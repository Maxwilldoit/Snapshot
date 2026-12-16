use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_updater::UpdaterExt;

static INSTALLING: AtomicBool = AtomicBool::new(false);

const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

struct InstallGuard;

impl InstallGuard {
    fn acquire() -> Option<Self> {
        INSTALLING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for InstallGuard {
    fn drop(&mut self) {
        INSTALLING.store(false, Ordering::Release);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum TrayUpdatePhase {
    #[default]
    Idle,
    Checking,
    Available {
        version: String,
        notes: Option<String>,
    },
    Downloading {
        version: String,
        notes: Option<String>,
        percent: Option<u8>,
    },
    Installing {
        version: String,
        notes: Option<String>,
    },
}

#[derive(Default)]
pub(crate) struct TrayUpdater {
    inner: Mutex<TrayUpdaterInner>,
}

#[derive(Default)]
struct TrayUpdaterInner {
    app_version: String,
    version_item: Option<MenuItem<tauri::Wry>>,
    action_item: Option<MenuItem<tauri::Wry>>,
    phase: TrayUpdatePhase,
}

struct RemoteUpdate {
    version: String,
    notes: Option<String>,
}

enum TrayClickDisposition {
    StartManualCheck,
    PromptAvailable {
        current_version: String,
        version: String,
        notes: Option<String>,
    },
    Busy,
}

fn clean_notes(raw: Option<String>) -> Option<String> {
    raw.and_then(|text| {
        let trimmed = text.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    })
}

fn format_version_label(current_version: &str, english: bool) -> String {
    if english {
        format!("Version {current_version}")
    } else {
        format!("版本 {current_version}")
    }
}

fn format_action_item(phase: &TrayUpdatePhase, english: bool) -> (String, bool) {
    match phase {
        TrayUpdatePhase::Idle => (
            if english {
                "Check for Updates…".into()
            } else {
                "检查更新…".into()
            },
            true,
        ),
        TrayUpdatePhase::Checking => (
            if english {
                "Checking for Updates…".into()
            } else {
                "正在检查更新…".into()
            },
            false,
        ),
        TrayUpdatePhase::Available { version, .. } => (
            if english {
                format!("Update to v{version}…")
            } else {
                format!("更新到 v{version}…")
            },
            true,
        ),
        TrayUpdatePhase::Downloading {
            percent: Some(percent),
            ..
        } => (
            if english {
                format!("Downloading Update ({percent}%)…")
            } else {
                format!("正在下载更新 ({percent}%)…")
            },
            false,
        ),
        TrayUpdatePhase::Downloading { percent: None, .. } => (
            if english {
                "Downloading Update…".into()
            } else {
                "正在下载更新…".into()
            },
            false,
        ),
        TrayUpdatePhase::Installing { .. } => (
            if english {
                "Installing & Restarting…".into()
            } else {
                "正在安装并重启…".into()
            },
            false,
        ),
    }
}

fn format_available_dialog_body(
    current_version: &str,
    notes: Option<&str>,
    english: bool,
) -> String {
    let lead = if english {
        format!(
            "You’re currently using v{current_version}. Snapshot will download the update and restart automatically."
        )
    } else {
        format!("当前版本为 v{current_version}，下载完成后将自动替换并重启应用。")
    };
    match notes.map(str::trim).filter(|text| !text.is_empty()) {
        Some(body) => {
            let excerpt = truncate(body, 600);
            if english {
                format!("{lead}\n\nRelease Notes:\n{excerpt}")
            } else {
                format!("{lead}\n\n更新说明：\n{excerpt}")
            }
        }
        None => lead,
    }
}

fn format_failure_detail(
    zh_prefix: &str,
    en_prefix: &str,
    detail: &impl std::fmt::Display,
) -> String {
    if interface_is_english() {
        format!("{en_prefix} {detail}")
    } else {
        format!("{zh_prefix}：{detail}")
    }
}

pub(crate) fn init_tray_items(
    app: &tauri::App,
    state: &AppState,
) -> tauri::Result<(MenuItem<tauri::Wry>, MenuItem<tauri::Wry>)> {
    let app_version = app.package_info().version.to_string();
    let english = interface_is_english();
    let phase = state.tray_updater.inner.lock().phase.clone();
    let (action_label, action_enabled) = format_action_item(&phase, english);

    let version_item = MenuItem::with_id(
        app,
        "app-version",
        format_version_label(&app_version, english),
        false,
        None::<&str>,
    )?;
    let action_item = MenuItem::with_id(
        app,
        "check-update",
        action_label,
        action_enabled,
        None::<&str>,
    )?;

    let mut inner = state.tray_updater.inner.lock();
    inner.app_version = app_version;
    inner.version_item = Some(version_item.clone());
    inner.action_item = Some(action_item.clone());
    Ok((version_item, action_item))
}

pub(crate) fn sync_tray_texts(state: &AppState) -> Result<(), String> {
    let (app_version, phase, version_item, action_item) = {
        let inner = state.tray_updater.inner.lock();
        (
            inner.app_version.clone(),
            inner.phase.clone(),
            inner.version_item.clone(),
            inner.action_item.clone(),
        )
    };
    let english = interface_is_english();
    if let Some(item) = version_item {
        item.set_text(format_version_label(&app_version, english))
            .map_err(|error| error.to_string())?;
    }
    if let Some(item) = action_item {
        let (text, enabled) = format_action_item(&phase, english);
        item.set_text(text).map_err(|error| error.to_string())?;
        item.set_enabled(enabled)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn set_phase(state: &AppState, next: TrayUpdatePhase) {
    state.tray_updater.inner.lock().phase = next;
    let _ = sync_tray_texts(state);
}

async fn probe_remote_update(app: &AppHandle) -> Result<Option<RemoteUpdate>, String> {
    let updater = match app.updater_builder().timeout(CHECK_TIMEOUT).build() {
        Ok(updater) => updater,
        Err(error) => {
            return Err(format_failure_detail(
                "检查更新失败",
                "Couldn’t check for updates.",
                &error,
            ));
        }
    };

    match updater.check().await {
        Ok(Some(update)) => Ok(Some(RemoteUpdate {
            version: update.version,
            notes: clean_notes(update.body),
        })),
        Ok(None) | Err(tauri_plugin_updater::Error::ReleaseNotFound) => Ok(None),
        Err(error) => Err(format_failure_detail(
            "检查更新失败",
            "Couldn’t check for updates.",
            &error,
        )),
    }
}

/// 启动后在后台静默检查一次新版本（包括开机静默驻留托盘时）；有新版本就把托盘项切换为「更新到 vX.Y.Z…」。
pub(crate) fn preload(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let Ok(Some(found)) = probe_remote_update(&app).await else {
            return;
        };
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        let changed = {
            let mut inner = state.tray_updater.inner.lock();
            if matches!(inner.phase, TrayUpdatePhase::Idle) {
                inner.phase = TrayUpdatePhase::Available {
                    version: found.version,
                    notes: found.notes,
                };
                true
            } else {
                false
            }
        };
        if changed {
            let _ = sync_tray_texts(&state);
        }
    });
}

pub(crate) fn handle_tray_click(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let disposition = {
        let mut inner = state.tray_updater.inner.lock();
        match &inner.phase {
            TrayUpdatePhase::Idle => {
                inner.phase = TrayUpdatePhase::Checking;
                TrayClickDisposition::StartManualCheck
            }
            TrayUpdatePhase::Available { version, notes } => {
                TrayClickDisposition::PromptAvailable {
                    current_version: inner.app_version.clone(),
                    version: version.clone(),
                    notes: notes.clone(),
                }
            }
            TrayUpdatePhase::Checking
            | TrayUpdatePhase::Downloading { .. }
            | TrayUpdatePhase::Installing { .. } => TrayClickDisposition::Busy,
        }
    };

    match disposition {
        TrayClickDisposition::StartManualCheck => {
            let _ = sync_tray_texts(&state);
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let result = probe_remote_update(&app).await;
                let Some(state) = app.try_state::<AppState>() else {
                    return;
                };
                let current_version = app.package_info().version.to_string();
                match result {
                    Ok(Some(found)) => {
                        set_phase(
                            &state,
                            TrayUpdatePhase::Available {
                                version: found.version.clone(),
                                notes: found.notes.clone(),
                            },
                        );
                        prompt_install_dialog(
                            &app,
                            &current_version,
                            &found.version,
                            found.notes.as_deref(),
                        );
                    }
                    Ok(None) => {
                        set_phase(&state, TrayUpdatePhase::Idle);
                        show_up_to_date_dialog(&app, &current_version);
                    }
                    Err(detail) => {
                        set_phase(&state, TrayUpdatePhase::Idle);
                        show_error_dialog(
                            &app,
                            ui_text("无法检查更新", "Couldn’t Check for Updates"),
                            detail,
                        );
                    }
                }
            });
        }
        TrayClickDisposition::PromptAvailable {
            current_version,
            version,
            notes,
        } => {
            prompt_install_dialog(app, &current_version, &version, notes.as_deref());
        }
        TrayClickDisposition::Busy => {}
    }
}

fn show_up_to_date_dialog(app: &AppHandle, current_version: &str) {
    let message = if interface_is_english() {
        format!("Snapshot v{current_version} is currently the newest version available.")
    } else {
        format!("当前运行的 v{current_version} 已是最新版本。")
    };
    app.dialog()
        .message(message)
        .title(ui_text("当前已是最新版本", "Snapshot is Up to Date"))
        .kind(MessageDialogKind::Info)
        .show(|_| {});
}

fn show_recording_busy_dialog(app: &AppHandle) {
    app.dialog()
        .message(ui_text(
            "请先结束当前录像后再更新。",
            "Stop the current recording before updating.",
        ))
        .title(ui_text(
            "无法在录制期间更新",
            "Can’t Update While Recording",
        ))
        .kind(MessageDialogKind::Warning)
        .show(|_| {});
}

fn show_error_dialog(app: &AppHandle, title: &str, message: impl Into<String>) {
    app.dialog()
        .message(message)
        .title(title)
        .kind(MessageDialogKind::Error)
        .show(|_| {});
}

fn prompt_install_dialog(
    app: &AppHandle,
    current_version: &str,
    new_version: &str,
    notes: Option<&str>,
) {
    let english = interface_is_english();
    let title = if english {
        format!("Snapshot v{new_version} is Available")
    } else {
        format!("发现新版本 v{new_version}")
    };
    let message = format_available_dialog_body(current_version, notes, english);
    let install_app = app.clone();
    app.dialog()
        .message(message)
        .title(title)
        .kind(MessageDialogKind::Info)
        .buttons(MessageDialogButtons::OkCancelCustom(
            ui_text("立即更新", "Update Now").into(),
            ui_text("稍后", "Later").into(),
        ))
        .show(move |confirmed| {
            if confirmed {
                start_download_and_install(install_app);
            }
        });
}

fn start_download_and_install(app: AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    if !state.recorder.lock().can_pick_window() {
        show_recording_busy_dialog(&app);
        return;
    }
    let Some(guard) = InstallGuard::acquire() else {
        return;
    };
    let (fallback_version, fallback_notes) = {
        let inner = state.tray_updater.inner.lock();
        match &inner.phase {
            TrayUpdatePhase::Available { version, notes }
            | TrayUpdatePhase::Downloading { version, notes, .. }
            | TrayUpdatePhase::Installing { version, notes } => (version.clone(), notes.clone()),
            TrayUpdatePhase::Idle | TrayUpdatePhase::Checking => {
                (app.package_info().version.to_string(), None)
            }
        }
    };
    set_phase(
        &state,
        TrayUpdatePhase::Downloading {
            version: fallback_version.clone(),
            notes: fallback_notes.clone(),
            percent: None,
        },
    );

    let task_app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _guard = guard;
        let builder = task_app.updater_builder().timeout(DOWNLOAD_TIMEOUT);
        #[cfg(windows)]
        let builder = {
            let exit_handle = task_app.clone();
            builder.on_before_exit(move || {
                if let Some(app_state) = exit_handle.try_state::<AppState>() {
                    recording::stop_for_quit(&app_state);
                }
            })
        };

        let updater = match builder.build() {
            Ok(updater) => updater,
            Err(error) => {
                if let Some(state) = task_app.try_state::<AppState>() {
                    set_phase(
                        &state,
                        TrayUpdatePhase::Available {
                            version: fallback_version,
                            notes: fallback_notes,
                        },
                    );
                }
                show_error_dialog(
                    &task_app,
                    ui_text("安装更新失败", "Couldn’t Install Update"),
                    format_failure_detail("安装更新失败", "Couldn’t install the update.", &error),
                );
                return;
            }
        };

        let update = match updater.check().await {
            Ok(Some(update)) => update,
            Ok(None) | Err(tauri_plugin_updater::Error::ReleaseNotFound) => {
                let current_version = task_app.package_info().version.to_string();
                if let Some(state) = task_app.try_state::<AppState>() {
                    set_phase(&state, TrayUpdatePhase::Idle);
                }
                show_up_to_date_dialog(&task_app, &current_version);
                return;
            }
            Err(error) => {
                if let Some(state) = task_app.try_state::<AppState>() {
                    set_phase(
                        &state,
                        TrayUpdatePhase::Available {
                            version: fallback_version,
                            notes: fallback_notes,
                        },
                    );
                }
                show_error_dialog(
                    &task_app,
                    ui_text("下载更新失败", "Couldn’t Download Update"),
                    format_failure_detail("检查更新失败", "Couldn’t check for updates.", &error),
                );
                return;
            }
        };

        let version = update.version.clone();
        let notes = clean_notes(update.body.clone()).or(fallback_notes);
        let progress_app = task_app.clone();
        let progress_version = version.clone();
        let progress_notes = notes.clone();
        let mut downloaded: u64 = 0;
        let mut last_percent: Option<u8> = None;

        let bytes = match update
            .download(
                |chunk_length, total_bytes| {
                    downloaded = downloaded.saturating_add(chunk_length as u64);
                    if let Some(total) = total_bytes.filter(|&t| t > 0) {
                        let percent = ((downloaded.saturating_mul(100)) / total).min(100) as u8;
                        if last_percent != Some(percent) {
                            last_percent = Some(percent);
                            if let Some(state) = progress_app.try_state::<AppState>() {
                                set_phase(
                                    &state,
                                    TrayUpdatePhase::Downloading {
                                        version: progress_version.clone(),
                                        notes: progress_notes.clone(),
                                        percent: Some(percent),
                                    },
                                );
                            }
                        }
                    }
                },
                || {},
            )
            .await
        {
            Ok(bytes) => bytes,
            Err(error) => {
                if let Some(state) = task_app.try_state::<AppState>() {
                    set_phase(&state, TrayUpdatePhase::Available { version, notes });
                }
                show_error_dialog(
                    &task_app,
                    ui_text("下载更新失败", "Couldn’t Download Update"),
                    format_failure_detail("下载更新失败", "Couldn’t download the update.", &error),
                );
                return;
            }
        };

        let Some(state) = task_app.try_state::<AppState>() else {
            return;
        };
        if !state.recorder.lock().can_pick_window() {
            set_phase(&state, TrayUpdatePhase::Available { version, notes });
            show_recording_busy_dialog(&task_app);
            return;
        }

        set_phase(
            &state,
            TrayUpdatePhase::Installing {
                version: version.clone(),
                notes: notes.clone(),
            },
        );

        #[cfg(target_os = "macos")]
        let bundle_path = std::env::current_exe()
            .ok()
            .and_then(|exe| macos_bundle_path_from_exe(&exe));
        #[cfg(target_os = "macos")]
        let identifier = task_app.config().identifier.clone();

        let install_result = tauri::async_runtime::spawn_blocking(move || {
            update.install(&bytes)?;
            #[cfg(target_os = "macos")]
            if let Some(bundle) = bundle_path.as_deref() {
                reset_stale_adhoc_screen_capture_tcc(bundle, &identifier);
            }
            Ok::<(), tauri_plugin_updater::Error>(())
        })
        .await;

        match install_result {
            Ok(Ok(())) => {
                recording::stop_for_quit(&state);
                task_app.restart();
            }
            Ok(Err(error)) => {
                set_phase(&state, TrayUpdatePhase::Available { version, notes });
                show_error_dialog(
                    &task_app,
                    ui_text("安装更新失败", "Couldn’t Install Update"),
                    format_failure_detail("安装更新失败", "Couldn’t install the update.", &error),
                );
            }
            Err(error) => {
                set_phase(&state, TrayUpdatePhase::Available { version, notes });
                show_error_dialog(
                    &task_app,
                    ui_text("安装更新失败", "Couldn’t Install Update"),
                    format_failure_detail("安装更新失败", "Couldn’t install the update.", &error),
                );
            }
        }
    });
}

#[cfg(any(target_os = "macos", test))]
fn macos_bundle_path_from_exe(exe: &Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    if macos_dir.file_name() != Some(OsStr::new("MacOS")) {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name() != Some(OsStr::new("Contents")) {
        return None;
    }
    let bundle_dir = contents_dir.parent()?;
    if bundle_dir.extension() != Some(OsStr::new("app")) {
        return None;
    }
    Some(bundle_dir.to_path_buf())
}

#[cfg(any(target_os = "macos", test))]
fn is_adhoc_codesign_output(stderr: &str) -> bool {
    stderr.lines().any(|line| line.trim() == "Signature=adhoc")
}

/// 无付费 Developer ID 证书时，云端更新包采用 ad-hoc 签名，替换后旧二进制哈希对应的 TCC 记录
/// 会在系统设置里残留为“看似已勾选、实则失效”。仅当检测确认新包确为 ad-hoc 签名时清理旧哈希记录，
/// 让重启后用户点「授权」能直接唤出系统原生授权框；证书签名包绝不触碰现有授权。
#[cfg(target_os = "macos")]
fn reset_stale_adhoc_screen_capture_tcc(bundle_path: &Path, identifier: &str) {
    use std::process::Command;

    let Ok(output) = Command::new("/usr/bin/codesign")
        .arg("-dv")
        .arg(bundle_path)
        .output()
    else {
        return;
    };
    let stderr = String::from_utf8_lossy(&output.stderr);
    if is_adhoc_codesign_output(&stderr) {
        let _ = Command::new("/usr/bin/tccutil")
            .args(["reset", "ScreenCapture", identifier])
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_guard_rejects_concurrent_install_and_releases_on_drop() {
        let guard = InstallGuard::acquire().expect("first guard");
        assert!(InstallGuard::acquire().is_none());
        drop(guard);
        assert!(InstallGuard::acquire().is_some());
    }

    #[test]
    fn tray_labels_reflect_every_update_phase_in_chinese_and_english() {
        assert_eq!(format_version_label("0.4.2", false), "版本 0.4.2");
        assert_eq!(format_version_label("0.4.2", true), "Version 0.4.2");

        assert_eq!(
            format_action_item(&TrayUpdatePhase::Idle, false),
            ("检查更新…".into(), true)
        );
        assert_eq!(
            format_action_item(&TrayUpdatePhase::Idle, true),
            ("Check for Updates…".into(), true)
        );

        assert_eq!(
            format_action_item(&TrayUpdatePhase::Checking, false),
            ("正在检查更新…".into(), false)
        );
        assert_eq!(
            format_action_item(&TrayUpdatePhase::Checking, true),
            ("Checking for Updates…".into(), false)
        );

        let available = TrayUpdatePhase::Available {
            version: "0.5.0".into(),
            notes: Some("性能优化".into()),
        };
        assert_eq!(
            format_action_item(&available, false),
            ("更新到 v0.5.0…".into(), true)
        );
        assert_eq!(
            format_action_item(&available, true),
            ("Update to v0.5.0…".into(), true)
        );

        let downloading_indeterminate = TrayUpdatePhase::Downloading {
            version: "0.5.0".into(),
            notes: None,
            percent: None,
        };
        assert_eq!(
            format_action_item(&downloading_indeterminate, false),
            ("正在下载更新…".into(), false)
        );
        assert_eq!(
            format_action_item(&downloading_indeterminate, true),
            ("Downloading Update…".into(), false)
        );

        let downloading_pct = TrayUpdatePhase::Downloading {
            version: "0.5.0".into(),
            notes: None,
            percent: Some(42),
        };
        assert_eq!(
            format_action_item(&downloading_pct, false),
            ("正在下载更新 (42%)…".into(), false)
        );
        assert_eq!(
            format_action_item(&downloading_pct, true),
            ("Downloading Update (42%)…".into(), false)
        );

        let installing = TrayUpdatePhase::Installing {
            version: "0.5.0".into(),
            notes: None,
        };
        assert_eq!(
            format_action_item(&installing, false),
            ("正在安装并重启…".into(), false)
        );
        assert_eq!(
            format_action_item(&installing, true),
            ("Installing & Restarting…".into(), false)
        );
    }

    #[test]
    fn available_dialog_body_includes_trimmed_notes_when_present() {
        let without_notes = format_available_dialog_body("0.4.2", Some("   "), false);
        assert_eq!(
            without_notes,
            "当前版本为 v0.4.2，下载完成后将自动替换并重启应用。"
        );

        let with_notes =
            format_available_dialog_body("0.4.2", Some("  - 修复视频桌宠比例  "), true);
        assert!(with_notes.contains("You’re currently using v0.4.2."));
        assert!(with_notes.contains("Release Notes:\n- 修复视频桌宠比例"));
    }

    #[test]
    fn extracts_macos_app_bundle_root_only_from_packaged_executable() {
        assert_eq!(
            macos_bundle_path_from_exe(Path::new(
                "/Applications/snapshot.app/Contents/MacOS/snapshot"
            )),
            Some(PathBuf::from("/Applications/snapshot.app"))
        );
        assert_eq!(
            macos_bundle_path_from_exe(Path::new("/tmp/target/debug/snapshot")),
            None
        );
    }

    #[test]
    fn detects_adhoc_signature_without_matching_certificate_builds() {
        let adhoc = "Executable=/Applications/snapshot.app/Contents/MacOS/snapshot\nIdentifier=com.appsnapshot.snapshot\nSignature=adhoc\nTeamIdentifier=not set\n";
        let cert = "Executable=/Applications/snapshot.app/Contents/MacOS/snapshot\nSignature size=4784\nAuthority=Apple Development: test@example.com\nTeamIdentifier=ABC1234567\n";
        assert!(is_adhoc_codesign_output(adhoc));
        assert!(!is_adhoc_codesign_output(cert));
    }
}
