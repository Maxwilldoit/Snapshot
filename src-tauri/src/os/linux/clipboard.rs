//! 订阅 X11 CLIPBOARD 选择事件；仅在变化时用 arboard 读取内容并按哈希去重。

use crate::clipboard_history::{hash_bytes, ClipboardPrivacy, RawClipboardImage, Sample};
use arboard::Clipboard;
use std::{cell::RefCell, process::Command, sync::OnceLock};
use x11rb::{
    connection::Connection,
    protocol::{
        xfixes::{ConnectionExt as _, SelectionEventMask},
        xproto::ConnectionExt as _,
        Event,
    },
    rust_connection::RustConnection,
};

pub(crate) struct ClipboardChanges(RustConnection);

impl ClipboardChanges {
    pub(crate) fn subscribe() -> Option<Self> {
        let (conn, screen) = RustConnection::connect(None).ok()?;
        conn.xfixes_query_version(1, 0).ok()?.reply().ok()?;
        let selection = conn
            .intern_atom(false, b"CLIPBOARD")
            .ok()?
            .reply()
            .ok()?
            .atom;
        conn.xfixes_select_selection_input(
            conn.setup().roots[screen].root,
            selection,
            SelectionEventMask::SET_SELECTION_OWNER,
        )
        .ok()?
        .check()
        .ok()?;
        Some(Self(conn))
    }

    /// 同一窗口重复复制也会设置选择所有者，不能仅按窗口 ID 去重。
    pub(crate) fn wait(&self) -> bool {
        while let Ok(event) = self.0.wait_for_event() {
            match event {
                Event::XfixesSelectionNotify(change) if change.owner != 0 => return true,
                Event::Error(_) => break,
                _ => {}
            }
        }
        false
    }
}

thread_local! {
    static THREAD_CLIPBOARD: RefCell<Option<Clipboard>> = const { RefCell::new(None) };
}

/// 当前构建未启用 wayland-data-control，仅在存在 X11 / XWayland DISPLAY 时可用。
pub(crate) fn supported() -> bool {
    static XCLIP: OnceLock<bool> = OnceLock::new();
    super::session::x11_display().is_some()
        && *XCLIP.get_or_init(|| {
            std::env::var_os("PATH").is_some_and(|paths| {
                std::env::split_paths(&paths).any(|p| p.join("xclip").is_file())
            })
        })
}

/// Linux X11 无全局变更计数；写回剪贴板后依赖表头哈希跳过重复采集，无需额外读取剪贴板。
pub(crate) fn current_marker() -> Option<String> {
    None
}

fn contains_secret_mime(list: &str) -> bool {
    list.lines().any(|line| {
        let mime = line.trim();
        mime.eq_ignore_ascii_case("x-kde-passwordManagerHint")
            || mime.eq_ignore_ascii_case("application/x-kde-passwordManagerHint")
            || mime.eq_ignore_ascii_case("org.nspasteboard.ConcealedType")
            || mime.eq_ignore_ascii_case("x-gnome-privacy")
    })
}

/// 仅在检测到新复制内容（marker 变化）时执行一次：查询剪贴板 TARGETS / MIME 列表，
/// 识别 1Password / KeePassXC / Bitwarden 等密码管理器写入的敏感标记。
fn is_selection_concealed() -> bool {
    if super::session::is_wayland_session() {
        if let Ok(output) = Command::new("wl-paste").arg("--list-types").output() {
            if output.status.success()
                && contains_secret_mime(&String::from_utf8_lossy(&output.stdout))
            {
                return true;
            }
        }
    }
    // arboard reads the X11 selection. An unavailable TARGETS list is not proof of safety.
    match Command::new("xclip")
        .args(["-selection", "clipboard", "-t", "TARGETS", "-o"])
        .output()
    {
        Ok(output) if output.status.success() && !output.stdout.is_empty() => {
            contains_secret_mime(&String::from_utf8_lossy(&output.stdout))
        }
        _ => true,
    }
}

// XRes can resolve even a toolkit's invisible selection window. Fall back
// to the EWMH property for older servers or a remote X client.
fn selection_source() -> Option<(RustConnection, u32, u32)> {
    use x11rb::protocol::{
        res::{ClientIdMask, ClientIdSpec, ConnectionExt as _},
        xproto::AtomEnum,
    };
    let (conn, _) = RustConnection::connect(None).ok()?;
    let atom = conn
        .intern_atom(false, b"CLIPBOARD")
        .ok()?
        .reply()
        .ok()?
        .atom;
    let owner = conn.get_selection_owner(atom).ok()?.reply().ok()?.owner;
    let specs = [ClientIdSpec {
        client: owner,
        mask: ClientIdMask::LOCAL_CLIENT_PID,
    }];
    let pid = conn
        .res_query_client_ids(&specs)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|reply| reply.ids.first()?.value.first().copied())
        .or_else(|| {
            let pid_atom = conn
                .intern_atom(true, b"_NET_WM_PID")
                .ok()?
                .reply()
                .ok()?
                .atom;
            let property = conn
                .get_property(false, owner, pid_atom, AtomEnum::CARDINAL, 0, 1)
                .ok()?
                .reply()
                .ok()?;
            let mut pids = property.value32()?;
            pids.next()
        })?;
    Some((conn, owner, pid))
}

pub(crate) fn sample(last_marker: &str, privacy: &ClipboardPrivacy) -> Option<Sample> {
    super::session::x11_display()?;
    let source = if privacy.excluded_apps.is_empty() {
        None
    } else {
        selection_source()
    };
    let excluded = source
        .as_ref()
        .and_then(|(_, _, pid)| super::app_stable_id(*pid))
        .is_some_and(|id| privacy.excludes(&id));
    let sample = THREAD_CLIPBOARD.with(|slot| {
        let mut borrow = slot.borrow_mut();
        if borrow.is_none() {
            *borrow = Clipboard::new().ok();
        }
        let clipboard = borrow.as_mut()?;

        // 先检查 TARGETS，再读取正文或像素；敏感标记内容不进入本进程内存。
        if excluded || is_selection_concealed() {
            let marker = "concealed".to_string();
            if marker == last_marker {
                return None;
            }
            return Some(Sample {
                marker,
                concealed: true,
                text: None,
                image: None,
            });
        }

        if let Ok(text) = clipboard.get_text() {
            if !text.trim().is_empty() {
                let marker = format!("t:{}", hash_bytes(text.as_bytes()));
                if marker == last_marker {
                    return None;
                }
                return Some(Sample {
                    marker,
                    concealed: false,
                    text: Some(text),
                    image: None,
                });
            }
        }

        if let Ok(image) = clipboard.get_image() {
            let width = u32::try_from(image.width).ok()?;
            let height = u32::try_from(image.height).ok()?;
            let marker = format!("i:{}", hash_bytes(&image.bytes));
            if marker == last_marker {
                return None;
            }
            return Some(Sample {
                marker,
                concealed: false,
                text: None,
                image: Some(RawClipboardImage::Rgba {
                    width,
                    height,
                    bytes: image.bytes.into_owned(),
                }),
            });
        }

        None
    })?;
    if let Some((conn, owner, _)) = source {
        let atom = conn
            .intern_atom(false, b"CLIPBOARD")
            .ok()?
            .reply()
            .ok()?
            .atom;
        if conn.get_selection_owner(atom).ok()?.reply().ok()?.owner != owner {
            return None;
        }
    }
    Some(sample)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an isolated X server and a test selection owned by xclip"]
    fn isolated_x11_app_exclusion() {
        use crate::clipboard_history::ExcludedApp;
        assert_eq!(
            std::env::var("SNAPSHOT_TEST_X11").as_deref(),
            Ok("isolated")
        );
        let (_, _, pid) = selection_source().unwrap();
        let id = super::super::app_stable_id(pid).unwrap();
        assert!(id.ends_with("/xclip"));
        let mut privacy = ClipboardPrivacy::default();
        let allowed = sample("", &privacy).unwrap();
        assert_eq!(allowed.text.as_deref(), Some("snapshot test selection"));
        privacy.excluded_apps.push(ExcludedApp {
            id,
            name: "xclip".into(),
        });
        let blocked = sample("", &privacy).unwrap();
        assert!(blocked.concealed && blocked.text.is_none() && blocked.image.is_none());
        privacy.excluded_apps[0].id.push_str("-other");
        assert_eq!(sample("", &privacy).unwrap().text, allowed.text);
    }

    #[test]
    fn sensitive_targets_are_recognized_in_mixed_lists() {
        for hint in [
            "x-kde-passwordManagerHint",
            "application/x-kde-passwordManagerHint",
            "org.nspasteboard.ConcealedType",
            "X-GNOME-PRIVACY",
        ] {
            assert!(contains_secret_mime(&format!(
                "TARGETS\n {hint} \nUTF8_STRING"
            )));
        }
        assert!(!contains_secret_mime("TARGETS\nUTF8_STRING\nimage/png"));
    }
}
