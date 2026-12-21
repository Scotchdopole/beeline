//! Styling, placement and focus of the content (Slint) window.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SW_HIDE, SW_SHOW, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, ShowWindow, SetWindowLongPtrW, SetWindowPos, WA_INACTIVE,
    WM_ACTIVATE, WS_CAPTION, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
    WS_THICKFRAME,
};

/// Sets one documented DWM window attribute; returns whether DWM accepted it.
pub(crate) fn set_dwm_attribute<T: Copy>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: T) -> bool {
    // SAFETY: `value` is a local of exactly the size passed, alive for the call;
    // `hwnd` is a window owned by this process.
    unsafe {
        DwmSetWindowAttribute(hwnd, attribute, (&raw const value).cast(), std::mem::size_of::<T>() as u32).is_ok()
    }
}

/// Frameless popup tool window: no caption, no taskbar/Alt+Tab entry, and no
/// DWM corner rounding or border (the panel draws its own 24 px shape).
pub(crate) fn style_content(hwnd: HWND) {
    set_dwm_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, 1i32);
    set_dwm_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND);
    set_dwm_attribute(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
    // SAFETY: style changes on our own window, applied with SWP_FRAMECHANGED.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_TOOLWINDOW.0 as isize);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let strip = (WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_THICKFRAME).0 as isize;
        SetWindowLongPtrW(hwnd, GWL_STYLE, (style & !strip) | WS_POPUP.0 as isize);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Top-left corner for a window of `width` physical px whose panel starts
/// `margin` physical px inside it: horizontally centred on the primary monitor's
/// work area, panel top at `top_fraction` of its height.
pub(crate) fn primary_origin(width: i32, margin: i32, top_fraction: f32) -> (i32, i32) {
    // SAFETY: plain monitor queries with a correctly sized MONITORINFO.
    let work = unsafe {
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(monitor, &mut info).as_bool() { Some(info.rcWork) } else { None }
    };
    let work = work.unwrap_or(RECT { left: 0, top: 0, right: 1920, bottom: 1080 });
    let x = work.left + (work.right - work.left - width) / 2;
    let y = work.top + ((work.bottom - work.top) as f32 * top_fraction) as i32 - margin;
    (x, y)
}

/// Moves `hwnd` (keeping its size) and returns its new rectangle.
pub(crate) fn move_to(hwnd: HWND, x: i32, y: i32) -> RECT {
    let mut rect = RECT::default();
    // SAFETY: our own live window; `rect` is a valid out pointer.
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        let _ = GetWindowRect(hwnd, &mut rect);
    }
    rect
}

/// Shows (without changing its styles) or hides the content window.
pub(crate) fn set_visible(hwnd: HWND, visible: bool) {
    // SAFETY: our own live window.
    unsafe {
        let _ = ShowWindow(hwnd, if visible { SW_SHOW } else { SW_HIDE });
    }
}

/// Brings the content window to the foreground so it receives the keyboard.
/// Windows may refuse when another app holds the foreground lock; the result says so.
pub(crate) fn activate(hwnd: HWND) -> bool {
    // SAFETY: our own live window.
    unsafe { SetForegroundWindow(hwnd).as_bool() }
}

/// Calls a closure when the window is deactivated (e.g. a click outside it).
pub(crate) struct DeactivateWatch {
    hwnd: HWND,
    callback: *mut Box<dyn Fn()>,
}

const SUBCLASS_ID: usize = 0xBEE1;

impl DeactivateWatch {
    pub(crate) fn install(hwnd: HWND, callback: Box<dyn Fn()>) -> Option<Self> {
        let callback = Box::into_raw(Box::new(callback));
        // SAFETY: `callback` stays allocated until `Drop` removes the subclass and
        // frees it; the subclass procedure only runs on this (the window's) thread.
        let installed = unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, callback as usize) };
        if installed.as_bool() {
            Some(Self { hwnd, callback })
        } else {
            // SAFETY: the subclass was not installed, so nothing else holds the pointer.
            drop(unsafe { Box::from_raw(callback) });
            None
        }
    }
}

impl Drop for DeactivateWatch {
    fn drop(&mut self) {
        // SAFETY: removes the subclass installed in `install`; afterwards no
        // message can reach the callback, so freeing it is sound.
        unsafe {
            let _ = RemoveWindowSubclass(self.hwnd, Some(subclass_proc), SUBCLASS_ID);
            drop(Box::from_raw(self.callback));
        }
    }
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    if msg == WM_ACTIVATE && (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
        // SAFETY: `data` is the `Box<dyn Fn()>` pointer registered in `install`,
        // kept alive until the subclass is removed.
        let callback = unsafe { &*(data as *const Box<dyn Fn()>) };
        callback();
    }
    // SAFETY: forwards every message to the original window procedure.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
