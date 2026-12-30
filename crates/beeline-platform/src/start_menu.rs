//! The Windows key over a window with administrator rights, such as Task Manager. Windows
//! hides the keys typed there from the keyboard hook, so the Start menu opens. This notices
//! the Start menu coming to the front right after such a window, and asks for the panel,
//! which then takes its place. It only watches which window is in front.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, GA_ROOT, GetAncestor, GetClassNameW, GetCursorPos, GetForegroundWindow,
    GetWindowThreadProcessId, PostMessageW, WINEVENT_OUTOFCONTEXT, WindowFromPoint,
};
use windows_core::PWSTR;

use crate::listener::{WM_BEELINE_SHOW, winkey_held};

/// Another window may be in front for a moment before the Start menu.
const JUST_NOW_MS: u64 = 500;

// Only touched on the listener thread; atomics because the callback has no other state.
static LISTENER: AtomicIsize = AtomicIsize::new(0);
static ELEVATED: AtomicBool = AtomicBool::new(false);
static ELEVATED_LEFT: AtomicU64 = AtomicU64::new(0);

/// Watches until dropped.
pub(crate) struct StartWatch(HWINEVENTHOOK);

impl StartWatch {
    /// Call it on the thread of `listener`, which has to handle messages.
    pub(crate) fn start(listener: HWND) -> Option<Self> {
        LISTENER.store(listener.0 as isize, Ordering::Relaxed);
        // SAFETY: a plain query.
        ELEVATED.store(is_elevated(unsafe { GetForegroundWindow() }), Ordering::Relaxed);
        ELEVATED_LEFT.store(0, Ordering::Relaxed);
        // SAFETY: a static callback, called on this thread while it handles messages (nothing is
        // loaded into other programs); removed on drop.
        let hook = unsafe {
            SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT)
        };
        (!hook.is_invalid()).then_some(Self(hook))
    }
}

impl Drop for StartWatch {
    fn drop(&mut self) {
        // SAFETY: a hook set in `start`, removed once and on the same thread.
        unsafe {
            let _ = UnhookWinEvent(self.0);
        }
    }
}

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, window: HWND, _: i32, _: i32, _: u32, _: u32) {
    // SAFETY: a plain query.
    let now = unsafe { GetTickCount64() };
    if ELEVATED.swap(is_elevated(window), Ordering::Relaxed) {
        ELEVATED_LEFT.store(now, Ordering::Relaxed);
    }
    let left = ELEVATED_LEFT.load(Ordering::Relaxed);
    if left != 0 && now.saturating_sub(left) <= JUST_NOW_MS && is_start_menu(window) && !asked_for_start() {
        ELEVATED_LEFT.store(0, Ordering::Relaxed);
        let listener = HWND(LISTENER.load(Ordering::Relaxed) as *mut _);
        // SAFETY: posts to our own window; if it is already gone the call just fails.
        unsafe {
            let _ = PostMessageW(Some(listener), WM_BEELINE_SHOW, WPARAM(0), LPARAM(0));
        }
    }
}

/// Win+S, Ctrl+Esc or a click on the taskbar: the Start menu or its search is really wanted.
/// A lone Windows key opens it only when released.
fn asked_for_start() -> bool {
    // SAFETY: a plain key state query; negative means the key is down.
    winkey_held() || unsafe { GetAsyncKeyState(i32::from(VK_CONTROL.0)) } < 0 || mouse_on_taskbar()
}

fn mouse_on_taskbar() -> bool {
    let mut at = POINT::default();
    let mut class = [0u16; 32];
    // SAFETY: plain queries with valid out-pointers.
    let length = unsafe {
        if GetCursorPos(&mut at).is_err() {
            return false;
        }
        GetClassNameW(GetAncestor(WindowFromPoint(at), GA_ROOT), &mut class)
    };
    let class = String::from_utf16_lossy(&class[..usize::try_from(length).unwrap_or(0)]);
    class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd"
}

/// A handle closed when dropped.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: a handle opened below, closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn process_of(window: HWND) -> Option<Owned> {
    let mut id = 0;
    // SAFETY: a valid out-pointer; the handle is owned by `Owned`.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut id));
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok().map(Owned)
    }
}

/// Whether the window's program has more rights than Beeline. Programs that can't even be
/// asked have.
fn is_elevated(window: HWND) -> bool {
    if window.is_invalid() {
        return false;
    }
    let Some(process) = process_of(window) else { return true };
    let mut token = HANDLE::default();
    // SAFETY: an open process and a valid out-pointer.
    if unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) }.is_err() {
        return true;
    }
    let token = Owned(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut length = 0;
    // SAFETY: an open token; the out-pointers point to locals of the size passed.
    let read = unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        )
    };
    read.is_err() || elevation.TokenIsElevated != 0
}

fn is_start_menu(window: HWND) -> bool {
    let Some(process) = process_of(window) else { return false };
    let mut path = [0u16; 512];
    let mut length = path.len() as u32;
    // SAFETY: an open process; `length` is the size of `path` in characters.
    let read = unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length) };
    read.is_ok() && is_start_menu_path(&String::from_utf16_lossy(&path[..length as usize]))
}

/// Windows 11 shows the Start menu with one of these, depending on its version.
fn is_start_menu_path(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.contains("\\systemapps\\") && (path.ends_with("\\searchhost.exe") || path.ends_with("\\startmenuexperiencehost.exe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_menu_is_known_by_its_program() {
        for path in [
            r"C:\Windows\SystemApps\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\StartMenuExperienceHost.exe",
            r"C:\WINDOWS\SystemApps\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\SearchHost.exe",
        ] {
            assert!(is_start_menu_path(path), "{path}");
        }
        for path in ["", r"C:\Windows\explorer.exe", r"C:\Tools\SearchHost.exe", r"C:\Windows\System32\Taskmgr.exe"] {
            assert!(!is_start_menu_path(path), "{path}");
        }
    }
}
