//! Read only a new clipboard generation. The producer's opt-out is checked before
//! requesting text or pixels and the generation is verified again after decoding.
use crate::clipboard_history::{ClipboardPrivacy, RawClipboardImage, Sample};
use arboard::Clipboard;
use std::sync::OnceLock;
use windows_sys::{
    w,
    Win32::System::{
        DataExchange::*,
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
    },
};

pub(crate) fn supported() -> bool {
    true
}

pub(crate) fn current_marker() -> Option<String> {
    let count = unsafe { GetClipboardSequenceNumber() };
    (count != 0).then(|| count.to_string())
}

fn concealed() -> Option<bool> {
    static FORMATS: OnceLock<(u32, u32)> = OnceLock::new();
    let &(exclude, allow) = FORMATS.get_or_init(|| unsafe {
        (
            RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
            RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
        )
    });
    if exclude == 0 || allow == 0 {
        return None;
    }
    unsafe {
        if IsClipboardFormatAvailable(exclude) != 0 {
            return Some(true);
        }
        if IsClipboardFormatAvailable(allow) == 0 {
            return Some(false);
        }
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(allow);
        let mut skip = true;
        if !handle.is_null() && GlobalSize(handle) >= 4 {
            let data = GlobalLock(handle);
            if !data.is_null() {
                skip = data.cast::<u32>().read_unaligned() != 1;
                GlobalUnlock(handle);
            }
        }
        CloseClipboard();
        Some(skip)
    }
}

fn source_id() -> Option<String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    unsafe {
        let owner = GetClipboardOwner();
        let window = if owner.is_null() {
            GetForegroundWindow()
        } else {
            owner
        };
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        super::app_stable_id(pid)
    }
}

pub(crate) fn sample(last_marker: &str, privacy: &ClipboardPrivacy) -> Option<Sample> {
    let marker = current_marker()?;
    if marker == last_marker {
        return None;
    }
    let mut sample = Sample {
        marker,
        concealed: concealed()?
            || (!privacy.excluded_apps.is_empty()
                && source_id().is_some_and(|id| privacy.excludes(&id))),
        text: None,
        image: None,
    };
    if !sample.concealed {
        let mut clipboard = Clipboard::new().ok()?;
        match clipboard.get_text() {
            Ok(text) if !text.trim().is_empty() => sample.text = Some(text),
            Err(arboard::Error::ClipboardOccupied) => return None,
            _ => match clipboard.get_image() {
                Ok(image) => {
                    sample.image = Some(RawClipboardImage::Rgba {
                        width: image.width.try_into().ok()?,
                        height: image.height.try_into().ok()?,
                        bytes: image.bytes.into_owned(),
                    });
                }
                Err(arboard::Error::ClipboardOccupied) => return None,
                // Non-text/non-image content (for example CF_HDROP file copies) still
                // advances last_marker once so we do not lock OpenClipboard every second.
                Err(_) => {}
            },
        }
    }
    (current_marker()? == sample.marker).then_some(sample)
}
