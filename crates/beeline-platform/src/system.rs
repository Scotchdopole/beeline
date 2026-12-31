//! User preferences and basic host details read from Windows.

use windows::UI::ViewManagement::UISettings;
use windows::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows_core::PWSTR;

#[derive(Clone, Copy, Debug)]
pub struct SystemPreferences {
    /// Settings › Accessibility › Visual effects › Animation effects.
    pub animations: bool,
    /// Settings › Personalization › Colors › Transparency effects.
    pub transparency: bool,
}

/// Reads the current preferences. If Windows can't be asked, animations stay on
/// and transparency is treated as off (the solid panel always works).
pub fn system_preferences() -> SystemPreferences {
    let mut animations = windows_core::BOOL(1);
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to the pointer given,
    // which points to a local that outlives the call.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut animations).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    let transparency = UISettings::new().and_then(|settings| settings.AdvancedEffectsEnabled()).unwrap_or(false);
    SystemPreferences { animations: read.is_err() || animations.as_bool(), transparency }
}

/// The name of this PC (its DNS hostname).
pub fn computer_name() -> Option<String> {
    let mut size = 0u32;
    // SAFETY: passing `None` asks `GetComputerNameExW` for the required UTF-16 buffer length.
    let _ = unsafe { GetComputerNameExW(ComputerNameDnsHostname, None, &mut size) };
    if size == 0 {
        return None;
    }
    let mut buffer = vec![0u16; size as usize];
    // SAFETY: `buffer` has `size` UTF-16 elements, matching the count passed in `nsize`.
    unsafe { GetComputerNameExW(ComputerNameDnsHostname, Some(PWSTR(buffer.as_mut_ptr())), &mut size) }.ok()?;
    let name = String::from_utf16(buffer.get(..size as usize)?).ok()?;
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_computer_name() {
        let Some(name) = computer_name() else {
            panic!("computer name should be readable");
        };
        assert!(!name.is_empty());
        assert!(!name.contains('\0'));
    }
}
