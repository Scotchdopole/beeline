//! Every word Beeline shows, in one place (English only).

use beeline_platform::TrayText;

pub const TRAY: TrayText = TrayText {
    tooltip: "Beeline",
    open: "Open Beeline",
    settings: "Settings",
    pause: "Pause Windows key",
    quit: "Quit Beeline",
    hotkey_taken: ("Alt+Space is taken", "Another app uses Alt+Space. Beeline still opens with the Windows key."),
    winkey_unavailable: ("Windows key unavailable", "Beeline couldn't watch the Windows key. Use Alt+Space instead."),
    update_available: ("A new version of Beeline is out", "Open Beeline settings to get it."),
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

/// Under the rate line: where the rates come from and their date (`19 Dec 2026`).
pub fn rate_source(date: &str, offline: bool) -> String {
    if offline {
        format!("Offline. Using saved rates from {date}.")
    } else {
        format!("European Central Bank rate from {date}")
    }
}

/// While the first rates download, if it takes a moment.
pub const RATES_LOADING: &str = "Loading rates";
/// No rates saved yet and no connection.
pub const RATES_UNAVAILABLE: &str = "Exchange rates aren\u{2019}t available yet";
pub const RATES_UNAVAILABLE_DETAIL: &str = "Connect to the internet and Beeline loads them automatically.";

/// Second line of the "Beeline settings" result.
pub const BEELINE_DETAIL: &str = "Beeline";
/// Settings view footer, when the sign-in entry couldn't be changed.
pub const AUTOSTART_FAILED: &str = "Windows didn\u{2019}t accept the change. Try again, or check Startup apps in Settings.";

pub const UNINSTALL_TITLE: &str = "Uninstall Beeline";
pub const UNINSTALL_CONFIRM: &str =
    "Remove Beeline from this PC?\n\nIts settings, search history and saved exchange rates are removed too.";
pub const UNINSTALLED: &str = "Beeline was removed.";
pub const UNINSTALL_FAILED: &str =
    "Beeline couldn\u{2019}t be removed completely. Close Beeline from its tray icon and try again.";
