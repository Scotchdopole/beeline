//! Every word Beeline shows, in one place (English only).

use beeline_platform::{MediaKey, PowerAction, TrayText};
use beeline_spotify::Trouble;

use crate::config::Media;
use crate::spotify::SignInError;

/// The introduction, in the search and in the tray menu.
pub const HOW_TO_USE: &str = "How to use Beeline";

pub const TRAY: TrayText = TrayText {
    tooltip: "Beeline",
    open: "Open Beeline",
    settings: "Settings",
    tour: HOW_TO_USE,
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

/// Second line of "Shut down" and "Restart".
pub const POWER_DETAIL: &str = "Power";
/// What Enter does with the selected result.
pub const OPEN: &str = "Open";
pub const CONTINUE: &str = "Continue";
pub const CONFIRM: &str = "Confirm";

/// What Enter does with a media result.
pub fn media_action(key: MediaKey) -> &'static str {
    match key {
        MediaKey::Previous => "Skip back",
        MediaKey::Play => "Play",
        MediaKey::Pause => "Pause",
        MediaKey::Next => "Skip",
    }
}

pub fn song(title: &str, artist: &str) -> String {
    if artist.is_empty() { title.to_owned() } else { format!("{title}, {artist}") }
}

/// The "Media controls" setting: its value and what it means.
pub fn media_setting(media: Media) -> (&'static str, &'static str) {
    match media {
        Media::System => ("System-wide", "Shows what any app is playing, with pause and skip."),
        Media::Spotify => ("Spotify only", "Shows what the Spotify app is playing, with pause and skip."),
        Media::Off => ("Off", "What is playing isn\u{2019}t shown."),
    }
}

pub const START: &str = "Start";
pub const CANCEL: &str = "Cancel";

/// Under the field for "timer" without a length.
pub const TIMER_HINT: &str = "Type how long, for example timer 10m, 30s or 1h 30m";
pub const TIMER_TOO_LONG: &str = "Timers can run for up to 99 hours";
/// Notification when a timer ends.
pub const TIMER_FINISHED: &str = "Time\u{2019}s up";

pub fn timer_ended(seconds: u64) -> String {
    format!("Your timer for {} has ended.", length(seconds))
}

pub fn timer_name(seconds: u64) -> String {
    format!("Timer for {}", length(seconds))
}

pub fn timer_ends(time: &str) -> String {
    format!("Ends at {time}")
}

/// After the running timers that fit: how many there are besides.
pub fn more_timers(count: usize) -> String {
    format!("and {count} more")
}

pub fn timer_left(countdown: &str) -> String {
    format!("{countdown} left")
}

/// `1 hour 30 minutes`.
fn length(seconds: u64) -> String {
    [(seconds / 3600, "hour"), (seconds / 60 % 60, "minute"), (seconds % 60, "second")]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, unit)| format!("{count} {unit}{}", if count == 1 { "" } else { "s" }))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The introduction: title and explanation of each step.
pub const TOUR: [(&str, &str); 10] = [
    ("Tap the Windows key", "Beeline opens, wherever you are. Another tap or Esc closes it. Shortcuts like Win+E keep working."),
    ("Type a few letters, press Enter", "Opens apps and Windows settings. Ctrl+Shift+Enter opens an app as administrator."),
    ("Calculate as you type", "Enter copies the answer. Tab opens the calculator with its history."),
    ("Convert money, units and time", "Lengths, weights, data, temperatures, time zones, hex and more. Tab swaps the direction."),
    ("Set a timer, restart or shut down", "Type timer to see what is running. Restarting asks for a second Enter first."),
    ("Test your internet", "Type speedtest and it starts by itself: ping, download and upload."),
    ("Control your music", "The song playing in any app shows here. Or type pause, next or play."),
    ("Play songs from Spotify", "Connect it in Beeline settings. Needs Spotify Premium."),
    ("Set the volume of each app", "Type mixer, or middle-click the song. Drag the bars or use the arrows."),
    ("Make it yours", "Start with Windows, home currency and more. For this introduction again, type tutorial."),
];

/// Title and artist in the step about media while nothing plays.
pub const TOUR_SONG: (&str, &str) = ("Your song", "Its artist");

/// What "play" finds in the introduction: name, second line, length.
pub const TOUR_SPOTIFY: [(&str, &str, &str); 3] =
    [("Your song", "Its artist", "3:21"), ("Another song", "Its artist", "2:48"), ("Your playlist", "Playlist, 48 songs", "")];

/// The first step while the Windows key is left to Windows.
pub const TOUR_WITHOUT_WINKEY: (&str, &str) =
    ("Press Alt+Space", "Beeline opens, wherever you are. The same keys or Esc close it.");

pub fn tour_progress(step: usize, steps: usize) -> String {
    format!("{step} of {steps}")
}

/// The speed test, in the search.
pub const SPEED_TEST: &str = "Speed test";
pub const SPEED_AGAIN: &str = "Enter to test again";
pub const SPEED_UNREACHABLE: &str = "The connection failed. Check your internet.";
pub const SPEED_BUSY: &str = "No test server answers right now. Try again later.";

/// `server`: "Prague, Czech Republic (Turris)".
pub fn speed_done(server: &str, bytes: u64) -> String {
    let megabytes = bytes.div_ceil(1_000_000);
    format!("Measured in {server}, using {megabytes} MB of data")
}

/// Spotify, in the search.
pub const SPOTIFY: &str = "Spotify playlists";
pub const PLAY: &str = "Play";
pub const SPOTIFY_SEARCHING: &str = "Searching Spotify";
pub const SPOTIFY_NOTHING: &str = "Spotify found nothing";
pub const NO_PLAYLISTS: &str = "Your playlists appear here once you have some at Spotify.";
/// Under the playlists, once one was chosen.
pub fn starting(name: &str) -> String {
    format!("Starting {name}")
}
pub fn playing(name: &str) -> String {
    format!("Playing {name}")
}
/// Spotify's own words for its plus button.
pub const LIKED: &str = "Added to Liked Songs";
pub const NOT_LIKED: &str = "Removed from Liked Songs";
/// Under the steps that connect Spotify.
pub const SPOTIFY_COPIED: &str = "Copied. Paste it under Redirect URIs.";
pub const SPOTIFY_WRONG_ID: &str = "A Client ID has 32 letters and digits. Copy it from your app at Spotify.";
pub const SPOTIFY_WAITING: &str = "Continue in your browser. Beeline connects once you agree there.";

pub fn sign_in_failed(error: SignInError) -> &'static str {
    match error {
        SignInError::Cancelled => "",
        SignInError::Refused => "Spotify didn\u{2019}t give access. Check the steps and try again.",
        SignInError::TooLate => "That took too long. Try again.",
        SignInError::Offline => "Spotify can\u{2019}t be reached. Check your internet connection.",
        SignInError::Failed => "The browser couldn\u{2019}t be opened. Try again.",
    }
}

/// Title and explanation when Spotify doesn't do what was asked.
pub fn spotify_trouble(trouble: Trouble) -> (&'static str, &'static str) {
    match trouble {
        Trouble::Offline => ("Spotify can\u{2019}t be reached", "Check your internet connection."),
        Trouble::SignedOut => ("Spotify is no longer connected", "Type spotify to connect it again."),
        Trouble::NoPremium => ("Spotify needs Premium for this", "Only Premium accounts can be controlled by other apps."),
        Trouble::NoDevice => ("Spotify isn\u{2019}t ready", "Open Spotify on this PC and try again."),
        Trouble::Busy(_) => ("Spotify asks for a short break", "Too many requests. Try again in a moment."),
        Trouble::Quota => ("Your Spotify app reached its limit", "Spotify allows only so many requests. Try again later."),
        Trouble::Refused => ("Spotify refused", "Check at Spotify that your account may use your app."),
    }
}

pub fn songs(count: u64) -> String {
    if count == 1 { "1 song".to_owned() } else { format!("{count} songs") }
}

pub fn playlist(count: Option<u64>) -> String {
    count.map_or_else(|| "Playlist".to_owned(), |count| format!("Playlist, {}", songs(count)))
}

/// The volume of the PC and of each app, in the search.
pub const MIXER: &str = "Mixer";
/// Its first bar.
pub const SYSTEM: &str = "System";

/// Asks for the second Enter: title and explanation.
pub fn power_question(action: PowerAction) -> (&'static str, &'static str) {
    let title = match action {
        PowerAction::ShutDown => "Press Enter again to shut down",
        PowerAction::Restart => "Press Enter again to restart",
    };
    (title, "Save your work first. Esc cancels.")
}

pub fn power_failed(action: PowerAction) -> &'static str {
    match action {
        PowerAction::ShutDown => "Couldn\u{2019}t shut down",
        PowerAction::Restart => "Couldn\u{2019}t restart",
    }
}
pub const POWER_FAILED_DETAIL: &str = "Windows refused. Try the power button in the Start menu.";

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
