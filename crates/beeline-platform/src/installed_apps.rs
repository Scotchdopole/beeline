//! Beeline's entry in Windows Settings > Apps > Installed apps: the per-user key
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Beeline` (see
//! docs/specification.md §9). Setup writes it, the uninstaller deletes it.

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
    RegCreateKeyExW, RegDeleteKeyW, RegSetValueExW,
};
use windows_core::{HSTRING, PCWSTR, w};

use crate::{InstallPaths, PlatformError};

const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Beeline");

/// Adds Beeline to the list, or updates its entry after an upgrade.
pub fn add_to_installed_apps(paths: &InstallPaths, version: &str, size_bytes: usize) -> Result<(), PlatformError> {
    let uninstall = format!("\"{}\" --uninstall", paths.exe.display());
    let quiet = format!("{uninstall} --silent");
    let folder = paths.dir.display().to_string();
    let texts = [
        ("DisplayName", "Beeline"),
        ("DisplayVersion", version),
        ("InstallLocation", &folder),
        ("UninstallString", &uninstall),
        ("QuietUninstallString", &quiet),
    ];
    // No "Modify" or "Repair" button; the size is in KB.
    let kilobytes = u32::try_from(size_bytes / 1024).unwrap_or(u32::MAX);
    let numbers = [("NoModify", 1), ("NoRepair", 1), ("EstimatedSize", kilobytes)];

    let mut key = HKEY::default();
    // SAFETY: creates or opens our own per-user key; closed below.
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            KEY,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
    }
    .ok()
    .map_err(|_| PlatformError::Settings)?;
    let written = texts.iter().all(|(name, text)| {
        // REG_SZ data includes the terminating NUL.
        let bytes: Vec<u8> = text.encode_utf16().chain(std::iter::once(0)).flat_map(u16::to_le_bytes).collect();
        set_value(key, name, REG_SZ, &bytes)
    }) && numbers.iter().all(|(name, number)| set_value(key, name, REG_DWORD, &number.to_le_bytes()));
    // SAFETY: closes the key opened above, once.
    unsafe {
        let _ = RegCloseKey(key);
    }
    if written { Ok(()) } else { Err(PlatformError::Settings) }
}

fn set_value(key: HKEY, name: &str, kind: REG_VALUE_TYPE, bytes: &[u8]) -> bool {
    // SAFETY: `key` is open for writing; name and data outlive the call.
    unsafe { RegSetValueExW(key, &HSTRING::from(name), None, kind, Some(bytes)) }.is_ok()
}

/// Takes Beeline off the list. Fine if it isn't there.
pub fn remove_from_installed_apps() -> Result<(), PlatformError> {
    // SAFETY: deletes exactly our own key (the call refuses a key with subkeys).
    let deleted = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, KEY) };
    if deleted.is_ok() || deleted == ERROR_FILE_NOT_FOUND { Ok(()) } else { Err(PlatformError::Settings) }
}
