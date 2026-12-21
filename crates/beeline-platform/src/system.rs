//! User preferences set in Windows that change how Beeline looks and moves.

use windows::UI::ViewManagement::UISettings;
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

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
