//! 无感窗口截图：ScreenCaptureKit 经现有 Swift sidecar 采集，不激活或还原目标窗口。

use super::recorder::recorder_program;
use crate::tracker::{content_window_area_from_size, is_own_title, TrackedWindow};
use core_foundation::{
    array::{CFArray, CFArrayRef},
    base::{CFType, TCFType},
    dictionary::{CFDictionary, CFDictionaryRef},
    number::CFNumber,
    string::CFString,
};
use image::{ImageFormat, RgbaImage};
use objc2_foundation::NSRect;
use serde::Deserialize;
use std::{
    io::Read,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

const ON_SCREEN_ONLY: u32 = 1 << 0;
const EXCLUDE_DESKTOP: u32 = 1 << 4;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> CFArrayRef;
    fn CGWindowListCreateDescriptionFromArray(ids: CFArrayRef) -> CFArrayRef;
    fn CGRectMakeWithDictionaryRepresentation(dict: CFDictionaryRef, rect: *mut NSRect) -> bool;
}

type WindowInfo = CFDictionary<CFString, CFType>;

fn window_info(id: Option<u32>) -> Option<CFArray<WindowInfo>> {
    let raw = if let Some(id) = id {
        // IncludingWindow 只返回屏幕上的窗口。按编号查询才能区分最小化和关闭。
        // SAFETY: CoreGraphics expects unboxed CGWindowIDs in pointer-sized slots.
        let ids = CFArray::from_copyable(&[id as usize]);
        unsafe { CGWindowListCreateDescriptionFromArray(ids.as_concrete_TypeRef()) }
    } else {
        unsafe { CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0) }
    };
    // SAFETY: Both calls return a retained array of window dictionaries or null.
    (!raw.is_null()).then(|| unsafe { TCFType::wrap_under_create_rule(raw) })
}

fn number(info: &WindowInfo, key: &'static str) -> Option<u32> {
    let value = info.find(CFString::from_static_string(key))?;
    value.downcast::<CFNumber>()?.to_i64()?.try_into().ok()
}

fn text(info: &WindowInfo, key: &'static str) -> Option<String> {
    let value = info.find(CFString::from_static_string(key))?;
    Some(value.downcast::<CFString>()?.to_string())
}

fn content_area(info: &WindowInfo) -> Option<u64> {
    let bounds = info
        .find(CFString::from_static_string("kCGWindowBounds"))?
        .downcast::<CFDictionary>()?;
    let mut rect = NSRect::default();
    // SAFETY: bounds is a live CFDictionary and NSRect is CGRect on macOS.
    if !unsafe { CGRectMakeWithDictionaryRepresentation(bounds.as_concrete_TypeRef(), &mut rect) } {
        return None;
    }
    content_window_area_from_size(rect.size.width as u32, rect.size.height as u32)
}

pub(crate) enum WindowSample {
    Focused(TrackedWindow),
    PreviousVisible,
    PreviousOffscreen(u32, u32),
    PreviousClosed(u32),
}

/// xcap 在 macOS 每取一个字段都会重查整张窗口表。一次读取后只解析前台应用和已有目标。
pub(crate) fn sample_windows(
    frontmost: Option<u32>,
    previous: Option<(u32, u32)>,
) -> Option<WindowSample> {
    let windows = window_info(None)?;
    if let Some(sample) = visible_target(&windows, frontmost, previous) {
        return Some(sample);
    }
    let (id, pid) = previous?;
    Some(if window_server_has_window(id, pid)? {
        WindowSample::PreviousOffscreen(id, pid)
    } else {
        WindowSample::PreviousClosed(id)
    })
}

fn visible_target(
    windows: &CFArray<WindowInfo>,
    frontmost: Option<u32>,
    previous: Option<(u32, u32)>,
) -> Option<WindowSample> {
    let mut focused = None;
    let mut largest = 0;
    let mut visible = false;
    for info in windows.iter() {
        let Some(pid) = number(&info, "kCGWindowOwnerPID") else {
            continue;
        };
        if Some(pid) != frontmost && previous.is_none_or(|(_, owner)| owner != pid) {
            continue;
        }
        let Some(id) = number(&info, "kCGWindowNumber") else {
            continue;
        };
        let Some(area) = content_area(&info) else {
            continue;
        };
        if !matches!(number(&info, "kCGWindowSharingState"), Some(1..)) {
            continue;
        }
        let (Some(title), Some(app_name)) = (
            text(&info, "kCGWindowName"),
            text(&info, "kCGWindowOwnerName"),
        ) else {
            continue;
        };
        if app_name == "Window Server" && title == "StatusIndicator" {
            continue;
        }
        visible |= previous == Some((id, pid));
        if Some(pid) != frontmost || area < largest || is_own_title(&title) {
            continue;
        }
        largest = area;
        focused = Some(TrackedWindow {
            id,
            pid,
            title,
            app_name,
        });
    }
    focused
        .map(WindowSample::Focused)
        .or_else(|| visible.then_some(WindowSample::PreviousVisible))
}

/// WindowServer 暂不可用时保留目标；编号被另一进程复用则视为已关闭。
fn window_server_has_window(id: u32, pid: u32) -> Option<bool> {
    if id == 0 || pid == 0 {
        return Some(false);
    }
    let windows = window_info(Some(id))?;
    Some(
        windows
            .iter()
            .any(|info| number(&info, "kCGWindowOwnerPID") == Some(pid)),
    )
}

const CAPTURE_TIMEOUT: &str = "无感窗口采集超时，请检查屏幕录制权限或先还原最小化窗口";
const INVALID_RESPONSE: &str = "无感窗口采集组件返回了无效图像";
const MAX_OUTPUT_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CaptureMetadata {
    app_name: String,
    width: u32,
    height: u32,
    #[serde(default)]
    bundle_id: Option<String>,
    #[serde(default)]
    pid: Option<u32>,
}

#[derive(Debug)]
pub(crate) struct CapturedWindow {
    pub(crate) image: RgbaImage,
    pub(crate) app_name: String,
    pub(crate) bundle_id: Option<String>,
    pub(crate) pid: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ListedWindow {
    pub(crate) id: u32,
    pub(crate) pid: u32,
    pub(crate) app_name: String,
    pub(crate) title: String,
    pub(crate) area: u64,
    /// 从前到后的叠放顺序（0 = 最前）。旧版组件没有这个字段时按面积排。
    #[serde(default)]
    pub(crate) order: Option<u32>,
    /// 最小化到程序坞的窗口（组件经辅助功能确认）；截取时组件会临时还原再最小化回去。
    #[serde(default)]
    pub(crate) minimized: bool,
}

/// 与截图使用同一份 ScreenCaptureKit 窗口列表，包括台前调度侧栏、其它空间的窗口。
pub(crate) fn list_windows() -> Result<Vec<ListedWindow>, String> {
    let mut command = Command::new(recorder_program());
    command.arg("--list-windows");
    let output = run_helper(command, Duration::from_secs(15))?;
    decode_window_list_output(output)
}

fn decode_window_list_output(output: Output) -> Result<Vec<ListedWindow>, String> {
    check_helper_status(&output)?;
    let mut windows: Vec<ListedWindow> = serde_json::from_slice(&output.stdout)
        .map_err(|_| "无感窗口采集组件返回了无效窗口列表".to_string())?;
    sort_front_to_back(&mut windows);
    Ok(windows)
}

/// macOS 的窗口选择习惯：最前面（最近用过）的窗口在上面。
/// 没有叠放顺序的（旧版组件）排在后面，按应用名、再按面积从大到小。
fn sort_front_to_back(windows: &mut [ListedWindow]) {
    windows.sort_by(|left, right| {
        left.order
            .unwrap_or(u32::MAX)
            .cmp(&right.order.unwrap_or(u32::MAX))
            .then_with(|| left.app_name.cmp(&right.app_name))
            .then_with(|| right.area.cmp(&left.area))
            .then_with(|| left.title.cmp(&right.title))
    });
}

pub(crate) fn capture_window_image(
    id: u32,
    include_cursor: bool,
) -> Result<CapturedWindow, String> {
    let mut command = Command::new(recorder_program());
    command
        .arg("--screenshot")
        .arg("--window-id")
        .arg(id.to_string());
    if include_cursor {
        command.arg("--include-cursor");
    }
    let output = run_helper(command, Duration::from_secs(15))?;
    decode_capture_output(output)
}

fn run_helper(mut command: Command, timeout: Duration) -> Result<Output, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("无法启动无感窗口采集组件：{error}"))?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    // PNG 可能超过管道容量，必须在等退出的同时排空；两路输出都有内存上限。
    let stdout = thread::spawn(move || read_bounded(stdout, MAX_OUTPUT_BYTES));
    let stderr = thread::spawn(move || read_bounded(stderr, 64 * 1024));
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(match result {
                    Err(error) => format!("等待无感窗口采集失败：{error}"),
                    _ => CAPTURE_TIMEOUT.into(),
                });
            }
        }
    };
    let stdout = stdout.join().map_err(|_| INVALID_RESPONSE.to_string())?;
    let stderr = stderr.join().map_err(|_| INVALID_RESPONSE.to_string())?;
    Ok(Output {
        status: status?,
        stdout: stdout?,
        stderr: stderr?,
    })
}

fn read_bounded(reader: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("读取无感窗口采集结果失败：{error}"))?;
    if bytes.len() as u64 > limit {
        return Err(INVALID_RESPONSE.into());
    }
    Ok(bytes)
}

fn check_helper_status(output: &Output) -> Result<(), String> {
    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        if let Some(message) = stdout.lines().find_map(|line| line.strip_prefix("ERROR ")) {
            return Err(message.to_string());
        }
        return Err("无感窗口采集失败，请检查屏幕录制权限后重试".into());
    }
    Ok(())
}

fn decode_capture_output(output: Output) -> Result<CapturedWindow, String> {
    check_helper_status(&output)?;
    let newline = output
        .stdout
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or(INVALID_RESPONSE)?;
    let metadata: CaptureMetadata =
        serde_json::from_slice(&output.stdout[..newline]).map_err(|_| INVALID_RESPONSE)?;
    if metadata.width == 0
        || metadata.height == 0
        || metadata.width > 16_384
        || metadata.height > 16_384
        || u64::from(metadata.width) * u64::from(metadata.height) > 100_000_000
    {
        return Err(INVALID_RESPONSE.into());
    }
    let image =
        image::load_from_memory_with_format(&output.stdout[newline + 1..], ImageFormat::Png)
            .map_err(|_| INVALID_RESPONSE)?
            .to_rgba8();
    if image.dimensions() != (metadata.width, metadata.height)
        || !image.pixels().any(|pixel| pixel.0[3] > 0)
    {
        // 全透明结果不是成功截图；纯黑但不透明的正常窗口则允许保存。
        return Err(INVALID_RESPONSE.into());
    }
    Ok(CapturedWindow {
        image,
        app_name: metadata.app_name,
        bundle_id: metadata.bundle_id.filter(|id| !id.trim().is_empty()),
        pid: metadata.pid.filter(|pid| *pid > 0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use std::{io::Cursor, os::unix::process::ExitStatusExt, process::ExitStatus};

    #[test]
    fn one_window_list_selects_the_largest_shareable_content_and_finds_the_previous_target() {
        let window = |id: i32, pid: i32, title: &str, side: i32, sharing: i32| {
            let bounds = CFDictionary::from_CFType_pairs(&[
                (CFString::new("X"), CFNumber::from(0)),
                (CFString::new("Y"), CFNumber::from(0)),
                (CFString::new("Width"), CFNumber::from(side)),
                (CFString::new("Height"), CFNumber::from(side)),
            ]);
            WindowInfo::from_CFType_pairs(&[
                (
                    CFString::new("kCGWindowNumber"),
                    CFNumber::from(id).as_CFType(),
                ),
                (
                    CFString::new("kCGWindowOwnerPID"),
                    CFNumber::from(pid).as_CFType(),
                ),
                (
                    CFString::new("kCGWindowOwnerName"),
                    CFString::new("Editor").as_CFType(),
                ),
                (
                    CFString::new("kCGWindowName"),
                    CFString::new(title).as_CFType(),
                ),
                (CFString::new("kCGWindowBounds"), bounds.as_CFType()),
                (
                    CFString::new("kCGWindowSharingState"),
                    CFNumber::from(sharing).as_CFType(),
                ),
            ])
        };
        let windows = CFArray::from_CFTypes(&[
            window(1, 10, "Other app", 900, 1),
            window(2, 20, "文稿", 600, 1),
            window(3, 20, "Tools", 300, 1),
            window(4, 20, "Protected", 800, 0),
            window(5, 20, "Quick Menu", 750, 1),
            window(6, 30, "Menu", 24, 1),
        ]);
        let Some(WindowSample::Focused(focused)) =
            visible_target(&windows, Some(20), Some((1, 10)))
        else {
            panic!("missing foreground window");
        };
        assert_eq!((focused.id, focused.pid), (2, 20));
        assert_eq!(focused.app_name, "Editor");
        assert_eq!(focused.title, "文稿");
        assert!(matches!(
            visible_target(&windows, Some(30), Some((2, 20))),
            Some(WindowSample::PreviousVisible)
        ));
        assert!(visible_target(&windows, None, Some((2, 10))).is_none());
        assert!(visible_target(&windows, None, Some((4, 20))).is_none());
        assert!(visible_target(&windows, Some(30), None).is_none());
    }

    fn output(image: RgbaImage, width: u32, height: u32) -> Output {
        let mut stdout = serde_json::to_vec(&serde_json::json!({
            "appName": "Code\n测试",
            "bundleId": "com.microsoft.VSCode",
            "pid": 59230,
            "width": width,
            "height": height,
        }))
        .unwrap();
        stdout.push(b'\n');
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, ImageFormat::Png).unwrap();
        stdout.extend(png.into_inner());
        Output {
            status: ExitStatus::from_raw(0),
            stdout,
            stderr: Vec::new(),
        }
    }

    #[test]
    fn background_window_list_preserves_native_identifiers_and_metadata() {
        let output = Output {
            status: ExitStatus::from_raw(0),
            stdout: serde_json::to_vec(&serde_json::json!([{
                "id": 7046, "pid": 59230, "appName": "Code",
                "title": "测试\n— experiment5", "area": 23_345,
            }]))
            .unwrap(),
            stderr: Vec::new(),
        };
        let windows = decode_window_list_output(output).unwrap();
        assert_eq!(windows.len(), 1);
        let window = &windows[0];
        assert_eq!((window.id, window.pid, window.area), (7046, 59230, 23_345));
        assert_eq!(window.app_name, "Code");
        assert_eq!(window.title, "测试\n— experiment5");
        // 旧组件没有 minimized 字段时按未最小化处理
        assert!(!window.minimized);
    }

    #[test]
    fn minimized_flag_from_the_helper_is_preserved() {
        let output = Output {
            status: ExitStatus::from_raw(0),
            stdout: br#"[{"id":5,"pid":6,"appName":"TextEdit","title":"a.txt","area":100,"order":1000040,"minimized":true}]"#.to_vec(),
            stderr: Vec::new(),
        };
        assert!(decode_window_list_output(output).unwrap()[0].minimized);
    }

    #[test]
    fn window_list_is_ordered_front_to_back_with_legacy_entries_last() {
        let output = Output {
            status: ExitStatus::from_raw(0),
            stdout: r#"[
                {"id":3,"pid":1,"appName":"访达","title":"max","area":19691,"order":182},
                {"id":1,"pid":2,"appName":"Grok Bot","title":"Grok Bot","area":681200,"order":30},
                {"id":9,"pid":3,"appName":"Code","title":"旧组件","area":10},
                {"id":2,"pid":4,"appName":"Code","title":"test2.cpp","area":23230,"order":138}
            ]"#
            .as_bytes()
            .to_vec(),
            stderr: Vec::new(),
        };
        let ids: Vec<u32> = decode_window_list_output(output)
            .unwrap()
            .iter()
            .map(|window| window.id)
            .collect();
        assert_eq!(ids, vec![1, 2, 3, 9]);
    }

    #[test]
    fn empty_window_lists_are_valid_but_errors_and_invalid_lists_are_not_empty_successes() {
        let output = |success, stdout: &[u8]| Output {
            status: ExitStatus::from_raw(if success { 0 } else { 256 }),
            stdout: stdout.to_vec(),
            stderr: Vec::new(),
        };
        assert!(decode_window_list_output(output(true, b"[]"))
            .unwrap()
            .is_empty());
        for invalid in [b"".as_slice(), b"{}", b"[{}]", b"[", b"ERROR failed\n"] {
            assert!(decode_window_list_output(output(true, invalid)).is_err());
        }
        assert_eq!(
            decode_window_list_output(output(false, "ERROR 需要屏幕录制权限\n".as_bytes()))
                .unwrap_err(),
            "需要屏幕录制权限"
        );
    }

    #[test]
    fn png_and_metadata_round_trip_without_temporary_files() {
        let image = RgbaImage::from_pixel(12, 8, Rgba([7, 11, 23, 255]));
        let captured = decode_capture_output(output(image.clone(), 12, 8)).unwrap();
        assert_eq!(image, captured.image);
        assert_eq!(captured.app_name, "Code\n测试");
        assert_eq!(captured.bundle_id.as_deref(), Some("com.microsoft.VSCode"));
        assert_eq!(captured.pid, Some(59230));
    }

    #[test]
    fn transparent_captures_are_errors_but_opaque_black_windows_are_valid() {
        for (alpha, valid) in [(0, false), (255, true)] {
            let image = RgbaImage::from_pixel(4, 3, Rgba([0, 0, 0, alpha]));
            assert_eq!(decode_capture_output(output(image, 4, 3)).is_ok(), valid);
        }
    }

    #[test]
    fn incomplete_and_mismatched_responses_are_not_successful_captures() {
        let image = RgbaImage::from_pixel(4, 3, Rgba([0, 0, 0, 255]));
        for (width, height) in [(0, 3), (5, 3), (20_000, 3), (16_384, 16_384)] {
            assert!(decode_capture_output(output(image.clone(), width, height)).is_err());
        }
        let mut bad = output(image, 4, 3);
        bad.stdout.truncate(8);
        assert!(decode_capture_output(bad).is_err());
    }

    #[test]
    fn actionable_sidecar_errors_are_preserved() {
        let result = decode_capture_output(Output {
            status: ExitStatus::from_raw(256),
            stdout: "ERROR 目标窗口已经关闭\n".as_bytes().to_vec(),
            stderr: Vec::new(),
        });
        assert_eq!(result.unwrap_err(), "目标窗口已经关闭");
    }

    #[test]
    fn helper_pipes_are_drained_while_waiting_for_exit() {
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "head -c 200000 /dev/zero; head -c 60000 /dev/zero >&2",
        ]);
        let output = run_helper(command, Duration::from_secs(5)).unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout.len(), 200_000);
        assert_eq!(output.stderr.len(), 60_000);
    }

    #[test]
    fn stalled_helpers_are_killed_and_reaped_without_activating_any_window() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "exec sleep 20"]);
        let start = Instant::now();
        assert_eq!(
            run_helper(command, Duration::from_millis(40)).unwrap_err(),
            CAPTURE_TIMEOUT
        );
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn helper_output_is_bounded() {
        assert_eq!(read_bounded(Cursor::new(b"12345"), 5).unwrap(), b"12345");
        assert!(read_bounded(Cursor::new(b"123456"), 5).is_err());
    }

    #[test]
    fn window_server_probe_rejects_missing_windows_or_mismatched_owners() {
        assert_eq!(window_server_has_window(0, std::process::id()), Some(false));
        assert_eq!(window_server_has_window(1, 0), Some(false));
        assert_ne!(window_server_has_window(1, u32::MAX), Some(true));
        assert_ne!(
            window_server_has_window(u32::MAX, std::process::id()),
            Some(true)
        );
    }
}
