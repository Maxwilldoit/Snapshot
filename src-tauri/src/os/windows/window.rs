//! 窗口操作：还原最小化的窗口。

use std::{
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Duration,
};
#[cfg(not(feature = "lite"))]
use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, SetWindowRgn};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{DwmFlush, DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED},
    UI::WindowsAndMessaging::{
        IsIconic, IsWindowVisible, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
        SWP_NOSIZE, SWP_NOZORDER, SW_RESTORE,
    },
};

/// xcap 在 Windows 上的窗口 id 就是 HWND。
pub(crate) fn restore_minimized(id: u32) -> Result<(), String> {
    let handle: HWND = id as usize as *mut _;
    unsafe {
        // ShowWindow 的返回值是「调用前窗口是否可见」，不是成败，据此判断会误报成功。
        let _ = ShowWindow(handle, SW_RESTORE);
    }
    thread::sleep(Duration::from_millis(220));
    // 真正的成败只能事后问：仍是最小化就说明系统或目标应用没有接受这次还原。
    if unsafe { IsIconic(handle) } != 0 {
        return Err("目标窗口仍处于最小化，未能还原".into());
    }
    Ok(())
}

/// 隐藏动画会在窗口已经不可见后继续合成菜单，污染区域截图的冻结帧。
pub(crate) fn disable_menu_transitions(window: &tauri::WebviewWindow) -> Result<(), String> {
    let handle = window.hwnd().map_err(|error| error.to_string())?.0;
    let disabled = 1i32;
    let result = unsafe {
        DwmSetWindowAttribute(
            handle,
            DWMWA_TRANSITIONS_FORCEDISABLED as u32,
            std::ptr::from_ref(&disabled).cast(),
            size_of_val(&disabled) as u32,
        )
    };
    if result < 0 {
        return Err(format!("DwmSetWindowAttribute failed (0x{result:08X})"));
    }
    Ok(())
}

/// 快捷菜单隐藏后等到 DWM 完成一次合成。`ShowWindow(SW_HIDE)` 返回时窗口的
/// 可见位已经清掉，但桌面/屏幕抓取仍可能拿到上一帧，因此再用 DwmFlush 作为
/// 有明确系统同步点的栅栏。调用方在失败时保留短时安全回退。
pub(crate) fn wait_until_hidden(window: &tauri::WebviewWindow) -> Result<(), String> {
    let handle = window.hwnd().map_err(|error| error.to_string())?.0;

    // hide() 通常会同步清除 WS_VISIBLE。这里只做两次极短的有界确认，不轮询。
    for _ in 0..2 {
        if unsafe { IsWindowVisible(handle) } == 0 {
            // DwmFlush 没有超时参数。放到独立线程里等最多 64ms，避免显卡/DWM
            // 异常时截图命令无限期挂住；正常一次合成通常只需要一个刷新周期。
            let (sender, receiver) = mpsc::channel();
            thread::spawn(move || {
                let result = unsafe { DwmFlush() };
                let _ = sender.send(result);
            });
            return match receiver.recv_timeout(Duration::from_millis(64)) {
                Ok(result) if result >= 0 => Ok(()),
                Ok(result) => Err(format!("DwmFlush 失败：0x{result:08X}")),
                Err(RecvTimeoutError::Timeout) => Err("DwmFlush 超时".into()),
                Err(RecvTimeoutError::Disconnected) => Err("DwmFlush 线程退出".into()),
            };
        }
        thread::sleep(Duration::from_millis(8));
    }

    Err("快捷菜单仍被 Windows 标记为可见".into())
}

/// 原生矩形窗口仍可透明；把窗口区域收成桌宠画面实际占用的一块，
/// 区域外的点击会直接落到下面的应用。全零表示恢复完整窗口。
#[cfg(not(feature = "lite"))]
pub(crate) fn set_window_region(
    hwnd: isize,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<(), String> {
    let handle: HWND = hwnd as usize as *mut _;
    if width <= 0 || height <= 0 {
        let ok = unsafe { SetWindowRgn(handle, std::ptr::null_mut(), 1) };
        return if ok != 0 {
            Ok(())
        } else {
            Err("恢复桌宠窗口区域失败".into())
        };
    }

    let region = unsafe { CreateRectRgn(x, y, x.saturating_add(width), y.saturating_add(height)) };
    if region.is_null() {
        return Err("创建桌宠点击区域失败".into());
    }
    let ok = unsafe { SetWindowRgn(handle, region, 1) };
    if ok == 0 {
        // SetWindowRgn 成功时由系统接管区域；失败时仍由调用方释放。
        unsafe { DeleteObject(region) };
        return Err("设置桌宠点击区域失败".into());
    }
    Ok(())
}

fn run_on_window_thread<T: Send + 'static>(
    window: &tauri::WebviewWindow,
    f: impl FnOnce(&tauri::WebviewWindow) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let target = window.clone();
    window
        .run_on_main_thread(move || {
            let _ = sender.send(f(&target));
        })
        .map_err(|error| error.to_string())?;
    receiver.recv().map_err(|error| error.to_string())?
}

/// 在拥有 HWND 的主线程上原子更新无边框窗口的物理位置与物理尺寸，避免后台线程跨线程同步 `SendMessage`。
/// 若跨混合 DPI 显示器移动在 `SetWindowPos` 内同步触发了 `WM_DPICHANGED`，
/// Tao 会按新旧 DPI 比例再次缩放窗口；此时窗口已切到目标显示器 DPI，
/// 立即补一次目标物理矩形即可消除缩放偏差，而同屏/同 DPI 切换仍只调用一次 `SetWindowPos`。
pub(crate) fn set_window_bounds(
    window: &tauri::WebviewWindow,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> Result<(), String> {
    run_on_window_thread(window, move |window| {
        let handle = window.hwnd().map_err(|error| error.to_string())?.0;
        let width = width.clamp(1, i32::MAX as u32);
        let height = height.clamp(1, i32::MAX as u32);
        let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOZORDER;
        let scale_before = window.scale_factor().ok();
        let apply = || unsafe {
            SetWindowPos(
                handle,
                std::ptr::null_mut(),
                x,
                y,
                width as i32,
                height as i32,
                flags,
            )
        };
        if apply() == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let rescaled = window.scale_factor().ok() != scale_before
            || window
                .outer_size()
                .ok()
                .is_some_and(|size| size.width != width || size.height != height)
            || window
                .outer_position()
                .ok()
                .is_some_and(|pos| pos.x != x || pos.y != y);
        if rescaled && apply() == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    })
}

/// 将带标题栏与最小尺寸约束的窗口放入目标显示器工作区居中。
/// 先在主线程把窗口移入目标工作区内部以同步完成 `WM_DPICHANGED`，
/// 使 `AdjustWindowRectExForDpi` 与 `WM_GETMINMAXINFO` 均切到目标屏 DPI，
/// 再设定精确客户区逻辑尺寸并按包含标题栏/边框的实际外框居中。
pub(crate) fn place_decorated_window(
    window: &tauri::WebviewWindow,
    work_area: (i32, i32, u32, u32),
    logical_width: f64,
    logical_height: f64,
    target_scale: f64,
) -> Result<(), String> {
    let (work_x, work_y, work_width, work_height) = work_area;
    run_on_window_thread(window, move |window| {
        let handle = window.hwnd().map_err(|error| error.to_string())?.0;
        let scale = target_scale.max(0.1);
        let prelim_w = ((logical_width * scale).round().max(1.0) as u32)
            .min(work_width.max(1))
            .min(i32::MAX as u32) as i32;
        let prelim_h = ((logical_height * scale).round().max(1.0) as u32)
            .min(work_height.max(1))
            .min(i32::MAX as u32) as i32;
        let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOZORDER;
        if unsafe {
            SetWindowPos(
                handle,
                std::ptr::null_mut(),
                work_x,
                work_y,
                prelim_w,
                prelim_h,
                flags,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
        window
            .set_size(tauri::LogicalSize::new(logical_width, logical_height))
            .map_err(|error| error.to_string())?;
        let outer = window.outer_size().map_err(|error| error.to_string())?;
        let (x, y) = crate::capture::centered_work_area_origin(
            (work_x, work_y, work_width, work_height),
            (outer.width, outer.height),
        );
        if unsafe { SetWindowPos(handle, std::ptr::null_mut(), x, y, 0, 0, flags | SWP_NOSIZE) }
            == 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    })
}
