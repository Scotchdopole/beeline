//! All Windows interop for Beeline. This is the only crate that contains
//! `unsafe` code; every `unsafe` block states why it is sound.

mod apps;
mod autostart;
mod backdrop;
mod clipboard;
mod http;
mod installed_apps;
mod instance;
mod launch;
mod listener;
mod media;
mod mixer;
mod panel;
mod power;
mod region;
mod secrets;
mod setup;
mod sound;
mod speakers;
mod speed_test;
mod start_menu;
mod system;
mod time_zones;
mod watch;
mod window;

pub use apps::{ComApartment, IconPixels, InstalledApp, SETTINGS_APP_ID, app_icon, installed_apps};
pub use autostart::{autostart_enabled, set_autostart};
pub use http::{HttpAnswer, HttpClient, HttpError, HttpVerb, https_get};
pub use installed_apps::{add_to_installed_apps, remove_from_installed_apps};
pub use instance::{SingleInstance, show_running_instance};
pub use launch::{LaunchError, open_app, open_settings, open_spotify};
pub use listener::{Listener, ListenerStatus, TrayText, Trigger, ms_since_trigger};
pub use media::{Cover, MediaKey, MediaPlayers, MediaSource, NowPlaying, Repeat, Timeline, decode_picture, is_spotify};
pub use mixer::{Channel, Mixer, MixerApp, MixerLevels};
pub use panel::{Motion, PanelGeometry, PanelHost, window_available};
pub use power::{PowerAction, power};
pub use region::{NumberSeparators, number_separators, twelve_hour_clock};
pub use secrets::{protect, random_bytes, sha256, unprotect};
pub use setup::{Dialog, InstallPaths, create_shortcut, message, open_github_page, quit_running_instance};
pub use sound::play_alarm;
pub use speakers::{Speakers, Volume};
pub use speed_test::{SpeedError, SpeedPhase, SpeedProgress, SpeedServer, SpeedTest};
pub use system::{SystemPreferences, computer_name, system_preferences};
pub use time_zones::TimeZones;
pub use watch::AppWatcher;

/// Errors from the platform layer.
#[derive(Debug)]
pub enum PlatformError {
    /// The UI window has no Win32 handle (not created yet, or not a Win32 window).
    NoWindow,
    /// A COM or shell call failed.
    Com,
    /// A background thread or its Windows resources couldn't be created.
    Thread,
    /// A Windows setting (the sign-in entry) couldn't be read or changed.
    Settings,
}

impl std::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoWindow => f.write_str("the window isn't available"),
            Self::Com => f.write_str("Windows couldn't list the apps"),
            Self::Thread => f.write_str("a background task couldn't start"),
            Self::Settings => f.write_str("Windows didn't accept the change"),
        }
    }
}

impl std::error::Error for PlatformError {}
