//! Every word Beeline shows, in one place (English only).

use beeline_platform::TrayText;

pub const TRAY: TrayText = TrayText {
    tooltip: "Beeline",
    open: "Open Beeline",
    pause: "Pause Windows key",
    quit: "Quit Beeline",
    hotkey_taken: ("Alt+Space is taken", "Another app uses Alt+Space. Beeline still opens with the Windows key."),
    winkey_unavailable: ("Windows key unavailable", "Beeline couldn't watch the Windows key. Use Alt+Space instead."),
};

/// Second line of a Settings page result.
pub const SETTINGS_DETAIL: &str = "Settings";

pub fn no_match(query: &str) -> String {
    format!("No apps or settings match \u{201c}{query}\u{201d}")
}

pub fn launch_failed(name: &str) -> String {
    format!("Couldn\u{2019}t open {name}")
}

pub const LAUNCH_FAILED_DETAIL: &str =
    "It may have been moved or uninstalled. Beeline refreshes its app list in the background.";

/// Shown (stderr / debug builds only) when Beeline can't start at all.
pub const CANT_START: &str = "Beeline couldn't start";

/// Quiet hint for a complete calculation without a result; `None` shows nothing (e.g. `tan(90)`).
pub fn calc_error(error: beeline_calc::CalcError) -> Option<&'static str> {
    use beeline_calc::CalcError;
    match error {
        CalcError::DivideByZero => Some("Can\u{2019}t divide by zero"),
        CalcError::TooLarge => Some("Result is too large"),
        CalcError::NoRealResult => Some("No real result"),
        CalcError::Undefined => None,
    }
}

/// Replaces the inline answer after Enter copied it.
pub const COPIED: &str = "Copied";
