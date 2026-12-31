//! The settings file, `%APPDATA%\Beeline\config.toml`: small and human-readable.
//! Only the subset of TOML Beeline writes is read (`key = true`, `key = "text"`),
//! so no TOML library is needed; unknown keys and lines are ignored.
//!
//! "Start with Windows" is not stored here: the sign-in entry itself is the setting.

use std::path::PathBuf;
use std::sync::mpsc;

use beeline_platform::MediaSource;

use crate::data::write_replacing;

/// Whose song shows under the search field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    System,
    Spotify,
    Off,
}

impl Media {
    const ALL: [Media; 3] = [Media::System, Media::Spotify, Media::Off];

    /// As written in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Spotify => "spotify",
            Self::Off => "off",
        }
    }

    pub fn source(self) -> Option<MediaSource> {
        match self {
            Self::System => Some(MediaSource::System),
            Self::Spotify => Some(MediaSource::Spotify),
            Self::Off => None,
        }
    }

    pub fn step(self, delta: i32) -> Self {
        let count = Self::ALL.len() as i32;
        let position = Self::ALL.iter().position(|media| *media == self).unwrap_or(0) as i32;
        Self::ALL.get((position + delta).rem_euclid(count) as usize).copied().unwrap_or(Self::System)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// A lone Windows-key press opens Beeline (off: the tray's "Pause Windows key").
    pub windows_key: bool,
    /// ISO code conversions without a target go to.
    pub home_currency: String,
    /// Which player the media controls follow.
    pub media: Media,
    /// The cover of the song lights up the panel in its colours.
    pub cover_glow: bool,
    /// The played part of the timeline waves with the music.
    pub living_timeline: bool,
    /// The Client ID of the user's own Spotify app; empty: no connection to Spotify. It names the
    /// app and is no secret.
    pub spotify_client: String,
    /// Once a day, ask GitHub whether a newer version is out.
    pub check_updates: bool,
    /// The introduction was shown; `false` shows it on the next start.
    pub tour_seen: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            windows_key: true,
            home_currency: "EUR".into(),
            media: Media::System,
            cover_glow: true,
            living_timeline: true,
            spotify_client: String::new(),
            check_updates: true,
            tour_seen: false,
        }
    }
}

fn path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| PathBuf::from(base).join("Beeline").join("config.toml"))
}

impl Config {
    /// Read once at start (a file of a few bytes, before the panel exists).
    pub fn load() -> Config {
        path().and_then(|path| std::fs::read_to_string(path).ok()).map(|text| Config::parse(&text)).unwrap_or_default()
    }

    pub fn parse(text: &str) -> Config {
        let mut config = Config::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            match key.trim() {
                "windows_key" => match value {
                    "true" => config.windows_key = true,
                    "false" => config.windows_key = false,
                    _ => {}
                },
                "cover_glow" => match value {
                    "true" => config.cover_glow = true,
                    "false" => config.cover_glow = false,
                    _ => {}
                },
                "living_timeline" => match value {
                    "true" => config.living_timeline = true,
                    "false" => config.living_timeline = false,
                    _ => {}
                },
                "check_updates" => match value {
                    "true" => config.check_updates = true,
                    "false" => config.check_updates = false,
                    _ => {}
                },
                "tour_seen" => match value {
                    "true" => config.tour_seen = true,
                    "false" => config.tour_seen = false,
                    _ => {}
                },
                "media" => {
                    let key = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or("");
                    if let Some(media) = Media::ALL.into_iter().find(|media| media.key() == key) {
                        config.media = media;
                    }
                }
                "spotify_client_id" => {
                    let id = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or("");
                    config.spotify_client = beeline_spotify::client_id(id).unwrap_or_default();
                }
                "home_currency" => {
                    let code = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or("");
                    if let Some(currency) = beeline_currency::by_code(code) {
                        config.home_currency = currency.code.to_owned();
                    }
                }
                _ => {}
            }
        }
        config
    }

    pub fn to_text(&self) -> String {
        format!(
            "# Beeline settings. Change them in Beeline (tray menu > Settings) or here while Beeline isn't running.\n\n\
             # A single press of the Windows key opens Beeline. Alt+Space always works.\n\
             windows_key = {}\n\n\
             # Amounts typed without a target currency convert to this one (ISO code, e.g. \"EUR\").\n\
             home_currency = \"{}\"\n\n\
             # Whose song shows under the search field: \"system\" (any app), \"spotify\" or \"off\".\n\
             media = \"{}\"\n\n\
             # The song's cover lights up the search bar in its colours.\n\
             cover_glow = {}\n\n\
             # The played part of the opened song's timeline waves with the music.\n\
             living_timeline = {}\n\n\
             # The Client ID of your own Spotify app, for songs and playlists (empty: not connected).\n\
             spotify_client_id = \"{}\"\n\n\
             # Once a day, ask GitHub whether a newer version of Beeline is out (nothing is downloaded).\n\
             check_updates = {}\n\n\
             # The introduction was shown. false shows it again the next time Beeline opens.\n\
             tour_seen = {}\n",
            self.windows_key,
            self.home_currency,
            self.media.key(),
            self.cover_glow,
            self.living_timeline,
            self.spotify_client,
            self.check_updates,
            self.tour_seen
        )
    }
}

/// Saves the settings on its own thread, newest copy only.
pub struct ConfigWriter {
    jobs: Option<mpsc::Sender<Config>>,
}

impl ConfigWriter {
    pub fn start() -> Self {
        let (jobs, queue) = mpsc::channel::<Config>();
        let started = std::thread::Builder::new()
            .name("beeline-config".into())
            .spawn(move || {
                while let Ok(mut config) = queue.recv() {
                    while let Ok(newer) = queue.try_recv() {
                        config = newer;
                    }
                    if let Some(path) = path() {
                        write_replacing(&path, config.to_text().as_bytes());
                    }
                }
            })
            .is_ok();
        Self { jobs: started.then_some(jobs) }
    }

    pub fn save(&self, config: Config) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(config);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_back_what_it_writes() {
        let config = Config {
            windows_key: false,
            home_currency: "CZK".into(),
            media: Media::Spotify,
            cover_glow: false,
            living_timeline: false,
            spotify_client: "0123456789abcdef0123456789abcdef".into(),
            check_updates: false,
            tour_seen: true,
        };
        assert_eq!(Config::parse(&config.to_text()), config);
        assert_eq!(Config::parse(&Config::default().to_text()), Config::default());
    }

    #[test]
    fn steps_through_the_media_choices() {
        assert_eq!(Media::System.step(1), Media::Spotify);
        assert_eq!(Media::Off.step(1), Media::System);
        assert_eq!(Media::System.step(-1), Media::Off);
    }

    #[test]
    fn tolerates_hand_edits() {
        let text = "  windows_key=false  \nhome_currency = \"usd\"\n# home_currency = \"JPY\"\nunknown = 3\n[section]\n";
        let expected = Config { windows_key: false, home_currency: "USD".into(), ..Config::default() };
        assert_eq!(Config::parse(text), expected);
        // Bad values keep the defaults.
        let text = "windows_key = yes\nmedia = \"radio\"\nhome_currency = \"XYZ\"\nhome_currency = CZK\nspotify_client_id = \"abc\"\n";
        assert_eq!(Config::parse(text), Config::default());
        assert_eq!(Config::parse(""), Config::default());
    }
}
