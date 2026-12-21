//! One Beeline per user session: a second copy asks the first to show its
//! panel and then exits.

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LPARAM, WPARAM};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW,
};
use windows_core::{PCWSTR, w};

use crate::listener::{CLASS_NAME, WM_BEELINE_SHOW};

/// Held by the running copy for its whole life.
pub struct SingleInstance(HANDLE);

impl SingleInstance {
    /// `Some` for the first copy in this session; `None` when Beeline already runs.
    pub fn acquire() -> Option<Self> {
        // SAFETY: creates (or opens) a named mutex local to this session; the
        // handle is closed in `Drop` or right here.
        unsafe {
            let mutex = CreateMutexW(None, false, w!("Local\\Beeline.SingleInstance")).ok()?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(mutex);
                return None;
            }
            Some(Self(mutex))
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // SAFETY: the handle from `acquire`, closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Asks the running copy to show its panel. Returns `false` if it can't be found
/// (for example, it is still starting).
pub fn show_running_instance() -> bool {
    // SAFETY: finds the running copy's hidden window by its class, lets that
    // process take the foreground (we hold it now, the user just started us) and
    // posts it a message.
    unsafe {
        let Ok(window) = FindWindowW(CLASS_NAME, PCWSTR::null()) else { return false };
        let mut process = 0u32;
        GetWindowThreadProcessId(window, Some(&mut process));
        if process != 0 {
            let _ = AllowSetForegroundWindow(process);
        }
        PostMessageW(Some(window), WM_BEELINE_SHOW, WPARAM(0), LPARAM(0)).is_ok()
    }
}
