//! Opening apps and Settings pages, normally or as administrator, through the
//! documented `ShellExecuteEx`. Targets come only from the app list or the built-in
//! Settings list, never from typed text. Elevation always goes through UAC.

use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ILFree, SEE_MASK_FLAG_NO_UI, SEE_MASK_IDLIST, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    SHParseDisplayName, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows_core::{HSTRING, PCWSTR, w};

use crate::apps::ComApartment;

/// Why a launch didn't happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchError {
    /// The user said no to the UAC prompt: nothing to report.
    Cancelled,
    /// Windows couldn't open it (moved, uninstalled, blocked, …).
    Failed,
}

/// Opens an app from the Start menu's list by its id, as administrator when
/// `elevated` (Windows shows its UAC prompt). Blocks until Windows has started it
/// or the UAC prompt was answered, so call it from a worker thread.
pub fn open_app(_com: &ComApartment, id: &str, elevated: bool) -> Result<(), LaunchError> {
    let path = HSTRING::from(format!("shell:AppsFolder\\{id}"));
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: `pidl` is a valid out-pointer; the item ID list is freed below.
    unsafe { SHParseDisplayName(&path, None, &mut pidl, 0, None) }.map_err(|_| LaunchError::Failed)?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        // INVOKEIDLIST runs the item's own context-menu verb: exactly what Start
        // does for "Open" and "Run as administrator".
        fMask: SEE_MASK_IDLIST | SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpVerb: if elevated { w!("runas") } else { PCWSTR::null() },
        lpIDList: pidl.cast(),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    let result = execute(&mut info);
    // SAFETY: frees the list allocated by SHParseDisplayName, exactly once.
    unsafe { ILFree(Some(pidl)) };
    result
}

/// Opens a built-in `ms-settings:` page.
pub fn open_settings(_com: &ComApartment, uri: &str) -> Result<(), LaunchError> {
    if !uri.starts_with("ms-settings:") {
        return Err(LaunchError::Failed);
    }
    let file = HSTRING::from(uri);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    execute(&mut info)
}

fn execute(info: &mut SHELLEXECUTEINFOW) -> Result<(), LaunchError> {
    // SAFETY: lets the app we start take the foreground once (Beeline holds it
    // now); then a fully initialised SHELLEXECUTEINFOW whose pointers outlive the call.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        match ShellExecuteExW(info) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => Err(LaunchError::Cancelled),
            Err(_) => Err(LaunchError::Failed),
        }
    }
}
