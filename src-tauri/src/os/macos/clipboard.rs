//! 系统剪贴板采样：NSPasteboard.changeCount 判断有没有新复制；
//! 未变化时立即返回 None（零解码、零分配），并包裹在 autoreleasepool 中防止后台线程泄漏临时对象。
//! 密码管理器写入的 Concealed / Transient 类型标记为敏感，跳过不读。

use crate::clipboard_history::{ClipboardPrivacy, RawClipboardImage, Sample};
use objc2::rc::autoreleasepool;
use objc2_app_kit::{
    NSApplicationActivationPolicy, NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString,
    NSPasteboardTypeTIFF, NSWorkspace,
};
use objc2_foundation::NSString;

/// 原始图像字节保护上限（256 MB），防止异常超大剪贴板对象一次性拷入堆内存。
const MAX_RAW_IMAGE_BYTES: usize = 256 * 1024 * 1024;

pub(crate) fn supported() -> bool {
    true
}

pub(crate) fn current_marker() -> Option<String> {
    autoreleasepool(|_| Some(NSPasteboard::generalPasteboard().changeCount().to_string()))
}

pub(crate) fn apps() -> Vec<crate::clipboard_history::ExcludedApp> {
    autoreleasepool(|_| {
        NSWorkspace::sharedWorkspace()
            .runningApplications()
            .iter()
            .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
            .filter_map(|app| {
                let id = super::app_stable_id(app.processIdentifier().try_into().ok()?)?;
                let name = app.localizedName()?.to_string();
                Some(crate::clipboard_history::ExcludedApp { id, name })
            })
            .collect()
    })
}

pub(crate) fn sample(last_marker: &str, privacy: &ClipboardPrivacy) -> Option<Sample> {
    // 裸线程没有 CFRunLoop 自动清理池，每轮采样显式包裹 autoreleasepool 释放 AppKit 临时对象。
    autoreleasepool(|_| {
        let sample =
            unsafe { read_sample(&NSPasteboard::generalPasteboard(), last_marker, privacy) }?;
        (current_marker()? == sample.marker).then_some(sample)
    })
}

unsafe fn read_sample(
    pasteboard: &NSPasteboard,
    last_marker: &str,
    privacy: &ClipboardPrivacy,
) -> Option<Sample> {
    let marker = pasteboard.changeCount().to_string();
    if marker == last_marker {
        return None;
    }
    let types = pasteboard.types()?;
    let concealed = types.containsObject(&NSString::from_str("org.nspasteboard.ConcealedType"))
        || types.containsObject(&NSString::from_str("org.nspasteboard.TransientType"));
    let excluded = || {
        // Clipboard managers may supply the original bundle ID. A foreground
        // application is only a best-effort fallback when no source is supplied.
        let source = NSString::from_str("org.nspasteboard.source");
        let id = types
            .containsObject(&source)
            .then(|| pasteboard.stringForType(&source))
            .flatten()
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| super::frontmost_pid().and_then(super::app_stable_id));
        id.is_some_and(|id| privacy.excludes(&id))
    };
    if concealed || (!privacy.excluded_apps.is_empty() && excluded()) {
        return Some(Sample {
            marker,
            concealed: true,
            text: None,
            image: None,
        });
    }
    if types.containsObject(NSPasteboardTypeString) {
        if let Some(raw) = pasteboard.stringForType(NSPasteboardTypeString) {
            let text = raw.to_string();
            if !text.trim().is_empty() {
                return Some(Sample {
                    marker,
                    concealed: false,
                    text: Some(text),
                    image: None,
                });
            }
        }
    }
    let encoded = if types.containsObject(NSPasteboardTypePNG) {
        let data = pasteboard.dataForType(NSPasteboardTypePNG)?;
        if data.len() > MAX_RAW_IMAGE_BYTES {
            return Some(Sample {
                marker,
                concealed: false,
                text: None,
                image: None,
            });
        }
        data.to_vec()
    } else if types.containsObject(NSPasteboardTypeTIFF) {
        let data = pasteboard.dataForType(NSPasteboardTypeTIFF)?;
        if data.len() > MAX_RAW_IMAGE_BYTES {
            return Some(Sample {
                marker,
                concealed: false,
                text: None,
                image: None,
            });
        }
        data.to_vec()
    } else {
        return Some(Sample {
            marker,
            concealed: false,
            text: None,
            image: None,
        });
    };
    Some(Sample {
        marker,
        concealed: false,
        text: None,
        image: Some(RawClipboardImage::Encoded(encoded)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard_history::ExcludedApp;

    #[test]
    fn private_pasteboard_skips_excluded_source_and_concealed_text() {
        autoreleasepool(|_| unsafe {
            let board = NSPasteboard::pasteboardWithUniqueName();
            board.clearContents();
            let source = NSString::from_str("org.nspasteboard.source");
            let text = NSString::from_str("synthetic test");
            assert!(board.setString_forType(&text, NSPasteboardTypeString));
            assert!(board.setString_forType(&NSString::from_str("test.vault"), &source));
            let mut privacy = ClipboardPrivacy::default();
            let baseline = read_sample(&board, "", &privacy).unwrap();
            assert_eq!(baseline.text.as_deref(), Some("synthetic test"));
            assert!(read_sample(&board, &baseline.marker, &privacy).is_none());
            privacy.excluded_apps.push(ExcludedApp {
                id: "test.vault".into(),
                name: "Vault".into(),
            });
            let blocked = read_sample(&board, "", &privacy).unwrap();
            assert!(blocked.concealed && blocked.text.is_none());
            privacy.excluded_apps.clear();
            assert!(board
                .setString_forType(&text, &NSString::from_str("org.nspasteboard.ConcealedType")));
            let blocked = read_sample(&board, "", &privacy).unwrap();
            assert!(blocked.concealed && blocked.text.is_none());
            board.clearContents();
        });
    }
}
