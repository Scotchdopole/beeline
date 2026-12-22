//! "Start with Windows": the one registry value Beeline writes, the per-user
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` entry named `Beeline`
//! (see docs/specification.md §8). It is removed when the setting is turned off.

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegDeleteValueW,
    RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows_core::w;

use crate::PlatformError;

const RUN_KEY: windows_core::PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: windows_core::PCWSTR = w!("Beeline");

/// The command Windows runs at sign-in: this executable, without opening the panel.
fn command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" --background", exe.display()))
}

/// Whether the entry exists and starts this copy of Beeline.
pub fn autostart_enabled() -> bool {
    let Some(expected) = command() else { return false };
    let mut buffer = [0u16; 1024];
    let mut bytes = (buffer.len() * 2) as u32;
    // SAFETY: reads a REG_SZ into a local buffer of the size passed.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if read.is_err() {
        return false;
    }
    let chars = (bytes as usize / 2).saturating_sub(1).min(buffer.len());
    String::from_utf16_lossy(&buffer[..chars]).eq_ignore_ascii_case(&expected)
}

/// Adds or removes the entry.
pub fn set_autostart(enabled: bool) -> Result<(), PlatformError> {
    let text = if enabled { Some(command().ok_or(PlatformError::Settings)?) } else { None };
    let access = if enabled { KEY_SET_VALUE } else { KEY_SET_VALUE | KEY_QUERY_VALUE };
    let mut key = HKEY::default();
    // SAFETY: opens an existing per-user key; closed below.
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, access, &mut key) }
        .ok()
        .map_err(|_| PlatformError::Settings)?;
    let result = if let Some(text) = text {
        // REG_SZ data includes the terminating NUL.
        let bytes: Vec<u8> = text.encode_utf16().chain(std::iter::once(0)).flat_map(u16::to_le_bytes).collect();
        // SAFETY: writes a REG_SZ value from a local buffer to the key opened above.
        unsafe { RegSetValueExW(key, VALUE, None, REG_SZ, Some(&bytes)) }.ok().map_err(|_| PlatformError::Settings)
    } else {
        // SAFETY: deletes our own value from the key opened above.
        let deleted = unsafe { RegDeleteValueW(key, VALUE) };
        if deleted.is_ok() || deleted == ERROR_FILE_NOT_FOUND { Ok(()) } else { Err(PlatformError::Settings) }
    };
    // SAFETY: closes the key opened above, once.
    unsafe {
        let _ = RegCloseKey(key);
    }
    result
}
