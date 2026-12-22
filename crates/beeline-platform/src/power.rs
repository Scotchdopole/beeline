//! Shutting down and restarting the PC, the way the Start menu does: Windows asks
//! every app to close first, and an app with unsaved work can hold it up.

use windows::Win32::Foundation::{CloseHandle, ERROR_NOT_ALL_ASSIGNED, ERROR_SUCCESS, GetLastError, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Shutdown::{
    InitiateShutdownW, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER, SHTDN_REASON_MINOR_OTHER, SHUTDOWN_HYBRID,
    SHUTDOWN_POWEROFF, SHUTDOWN_RESTART,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_core::PCWSTR;

use crate::PlatformError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerAction {
    ShutDown,
    Restart,
}

/// Starts shutting down or restarting. Never forced: apps can still ask to save, and
/// Windows refuses while someone else is signed in. Returns once it has accepted.
pub fn power(action: PowerAction) -> Result<(), PlatformError> {
    allow_shutdown()?;
    let flags = match action {
        // As the Start menu: with fast startup when it is turned on in Windows.
        PowerAction::ShutDown => SHUTDOWN_POWEROFF | SHUTDOWN_HYBRID,
        PowerAction::Restart => SHUTDOWN_RESTART,
    };
    let reason = SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_MINOR_OTHER | SHTDN_REASON_FLAG_PLANNED;
    // SAFETY: null names mean this PC and no message; the privilege it needs was just enabled.
    let result = unsafe { InitiateShutdownW(PCWSTR::null(), PCWSTR::null(), 0, flags, reason) };
    if result == ERROR_SUCCESS.0 { Ok(()) } else { Err(PlatformError::Settings) }
}

/// Every user may shut the PC down, but a program has to turn that right on for itself first.
fn allow_shutdown() -> Result<(), PlatformError> {
    let mut token = HANDLE::default();
    // SAFETY: opens this process' own token into a local; closed below.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) }
        .map_err(|_| PlatformError::Settings)?;
    let mut luid = LUID::default();
    // SAFETY: a constant name and a local out-parameter.
    let mut result = unsafe { LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &mut luid) };
    if result.is_ok() {
        let privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
        };
        // SAFETY: `privileges` holds exactly the one entry it announces.
        result = unsafe { AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None) };
    }
    // The call also succeeds when the account lacks the right; only this tells.
    // SAFETY: reads this thread's last error, then closes the token opened above once.
    let missing = unsafe {
        let missing = GetLastError() == ERROR_NOT_ALL_ASSIGNED;
        let _ = CloseHandle(token);
        missing
    };
    if result.is_ok() && !missing { Ok(()) } else { Err(PlatformError::Settings) }
}

#[cfg(test)]
mod tests {
    /// Everything up to the call that would really shut down.
    #[test]
    fn the_right_to_shut_down_can_be_turned_on() {
        assert!(super::allow_shutdown().is_ok());
    }
}
