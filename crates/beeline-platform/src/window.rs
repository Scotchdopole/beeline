//! Styling, placement and focus of the content (Slint) window.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    CreateRectRgn, DeleteObject, GetMonitorInfoW, HGDIOBJ, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, SetWindowRgn,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_LWIN, VK_RWIN};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, STYLESTRUCT, SW_HIDE, SW_SHOW,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW,
    GetMessageExtraInfo, SetWindowPos, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN, WM_KEYUP, WM_NCACTIVATE, WM_STYLECHANGING,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WS_BORDER, WS_CAPTION, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

use crate::listener::{SELF_MARKER, inject_nothing, inject_start_mask};

/// Sets one documented DWM window attribute; returns whether DWM accepted it.
pub(crate) fn set_dwm_attribute<T: Copy>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: T) -> bool {
    // SAFETY: `value` is a local of exactly the size passed, alive for the call;
    // `hwnd` is a window owned by this process.
    unsafe {
        DwmSetWindowAttribute(hwnd, attribute, (&raw const value).cast(), std::mem::size_of::<T>() as u32).is_ok()
    }
}

/// The content window's style: a frameless popup (no caption, frame or window buttons).
/// A caption, even one winit hides, makes Windows 11 draw a white 1 px line along the top.
fn content_style(style: u32) -> u32 {
    let frame = (WS_CAPTION | WS_BORDER | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_THICKFRAME).0;
    (style & !frame) | WS_POPUP.0
}

/// The content window's extended style: a tool window, never a taskbar or Alt+Tab entry.
fn content_ex_style(style: u32) -> u32 {
    (style & !(WS_EX_APPWINDOW | WS_EX_WINDOWEDGE).0) | WS_EX_TOOLWINDOW.0
}

/// Frameless popup tool window: no caption, no taskbar/Alt+Tab entry, and no
/// DWM corner rounding or border (the panel draws its own 24 px shape).
/// [`ContentSubclass`] keeps these styles when winit later rewrites them.
pub(crate) fn style_content(hwnd: HWND) {
    set_dwm_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, 1i32);
    set_dwm_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND);
    set_dwm_attribute(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
    // SAFETY: style changes on our own window, applied with SWP_FRAMECHANGED.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, content_ex_style(ex) as isize);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        SetWindowLongPtrW(hwnd, GWL_STYLE, content_style(style) as isize);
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

/// Limits where `hwnd` takes mouse clicks (and draws) to its top `width` × `height`
/// physical px; clicks below go to the windows underneath.
pub(crate) fn set_region(hwnd: HWND, width: i32, height: i32) {
    // SAFETY: the region is created here; after a successful SetWindowRgn Windows
    // owns it, otherwise it is deleted here. `hwnd` is a window of this process.
    unsafe {
        let region = CreateRectRgn(0, 0, width, height);
        if region.is_invalid() {
            return;
        }
        if SetWindowRgn(hwnd, Some(region), true) == 0 {
            let _ = DeleteObject(HGDIOBJ(region.0));
        }
    }
}

/// Shows (without changing its styles) or hides the content window.
pub(crate) fn set_visible(hwnd: HWND, visible: bool) {
    // SAFETY: our own live window.
    unsafe {
        let _ = ShowWindow(hwnd, if visible { SW_SHOW } else { SW_HIDE });
    }
}

/// Brings the content window to the foreground so it receives the keyboard.
/// Windows may refuse when another app holds the foreground lock; the result says whether
/// the window really has the keyboard, not just whether Windows accepted the request.
pub(crate) fn activate(hwnd: HWND) -> bool {
    // SAFETY: our own live window, on its own thread; the rest are plain queries.
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() != hwnd {
            inject_nothing();
            let _ = SetForegroundWindow(hwnd);
        }
        if GetForegroundWindow() != hwnd {
            return false;
        }
        if GetFocus() != hwnd {
            let _ = SetFocus(Some(hwnd));
        }
        GetFocus() == hwnd
    }
}

/// Subclass of the content window: keeps its styles (winit rewrites the whole style
/// set, caption and taskbar flag included, whenever Slint updates a window property),
/// stops Windows from painting a title bar on it when the focus changes,
/// calls a closure when the window is deactivated (e.g. a click outside it), and
/// another when the Windows key is tapped while the window has the keyboard.
///
/// The second one is needed because, while one of our windows is in the foreground,
/// Windows doesn't call our low-level keyboard hook (seen on Windows 11 build 26300),
/// so the Windows key reaches the window as ordinary key messages instead.
pub(crate) struct ContentSubclass {
    hwnd: HWND,
    handlers: *mut Handlers,
}

struct Handlers {
    on_deactivate: Box<dyn Fn()>,
    on_win_tap: Box<dyn Fn()>,
    win_down: Cell<bool>,
    other_key: Cell<bool>,
}

const SUBCLASS_ID: usize = 0xBEE1;

impl ContentSubclass {
    pub(crate) fn install(hwnd: HWND, on_deactivate: Box<dyn Fn()>, on_win_tap: Box<dyn Fn()>) -> Option<Self> {
        let handlers = Box::into_raw(Box::new(Handlers {
            on_deactivate,
            on_win_tap,
            win_down: Cell::new(false),
            other_key: Cell::new(false),
        }));
        // SAFETY: `handlers` stays allocated until `Drop` removes the subclass and
        // frees it; the subclass procedure only runs on this (the window's) thread.
        let installed = unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, handlers as usize) };
        if installed.as_bool() {
            Some(Self { hwnd, handlers })
        } else {
            // SAFETY: the subclass was not installed, so nothing else holds the pointer.
            drop(unsafe { Box::from_raw(handlers) });
            None
        }
    }
}

impl Drop for ContentSubclass {
    fn drop(&mut self) {
        // SAFETY: removes the subclass installed in `install`; afterwards no
        // message can reach the handlers, so freeing them is sound.
        unsafe {
            let _ = RemoveWindowSubclass(self.hwnd, Some(subclass_proc), SUBCLASS_ID);
            drop(Box::from_raw(self.handlers));
        }
    }
}

/// Tracks the Windows key in the window's own key messages. On the press it sends
/// the mask key at once, so the Start menu stays closed; a release with no other
/// key in between is a tap. Our own injected input (the hook's and the mask) is ignored.
fn on_key(handlers: &Handlers, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    // SAFETY: reads the extra information of the message being processed.
    let extra = unsafe { GetMessageExtraInfo() }.0 as usize;
    if extra == SELF_MARKER {
        return;
    }
    let vk = wparam.0 as u16;
    let is_win = vk == VK_LWIN.0 || vk == VK_RWIN.0;
    let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    if is_win && down {
        // Bit 30 of lparam: the key was already down (auto-repeat).
        if lparam.0 & (1 << 30) == 0 && !handlers.win_down.replace(true) {
            handlers.other_key.set(false);
            inject_start_mask();
        }
    } else if is_win {
        if handlers.win_down.replace(false) && !handlers.other_key.get() {
            (handlers.on_win_tap)();
        }
    } else if down && handlers.win_down.get() {
        handlers.other_key.set(true);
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
    // SAFETY: `data` is the `Handlers` pointer registered in `install`, kept alive
    // until the subclass is removed.
    let handlers = unsafe { &*(data as *const Handlers) };
    if msg == WM_STYLECHANGING && lparam.0 != 0 {
        // SAFETY: for WM_STYLECHANGING, lparam points to a STYLESTRUCT whose new style
        // the window procedure may change before Windows applies it.
        let change = unsafe { &mut *(lparam.0 as *mut STYLESTRUCT) };
        let which = wparam.0 as i32;
        if which == GWL_STYLE.0 {
            change.styleNew = content_style(change.styleNew);
        } else if which == GWL_EXSTYLE.0 {
            change.styleNew = content_ex_style(change.styleNew);
        }
    }
    if matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP) {
        on_key(handlers, msg, wparam, lparam);
    }
    if msg == WM_ACTIVATE && (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
        handlers.win_down.set(false);
        (handlers.on_deactivate)();
    }
    // Gaining or losing focus, Windows repaints the window's frame, for this window (it has a
    // region) as an old-style light title bar along the top. -1 tells it not to.
    let lparam = if msg == WM_NCACTIVATE { LPARAM(-1) } else { lparam };
    // SAFETY: forwards every message to the original window procedure.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
