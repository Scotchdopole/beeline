//! The settings file, `%APPDATA%\Beeline\config.toml`: small and human-readable.
//! Only the subset of TOML Beeline writes is read (`key = true`, `key = "text"`),
//! so no TOML library is needed; unknown keys and lines are ignored.
//!
//! "Start with Windows" is not stored here: the sign-in entry itself is the setting.

use std::path::PathBuf;
use std::sync::mpsc;

use crate::data::write_replacing;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// A lone Windows-key press opens Beeline (off: the tray's "Pause Windows key").
    pub windows_key: bool,
    /// ISO code conversions without a target go to.
    pub home_currency: String,
    /// Once a day, ask GitHub whether a newer version is out.
    pub check_updates: bool,
    /// The introduction was shown; `false` shows it on the next start.
    pub tour_seen: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { windows_key: true, home_currency: "EUR".into(), check_updates: true, tour_seen: false }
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
             # Once a day, ask GitHub whether a newer version of Beeline is out (nothing is downloaded).\n\
             check_updates = {}\n\n\
             # The introduction was shown. false shows it again the next time Beeline opens.\n\
             tour_seen = {}\n",
            self.windows_key, self.home_currency, self.check_updates, self.tour_seen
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
        let config = Config { windows_key: false, home_currency: "CZK".into(), check_updates: false, tour_seen: true };
        assert_eq!(Config::parse(&config.to_text()), config);
        assert_eq!(Config::parse(&Config::default().to_text()), Config::default());
    }

    #[test]
    fn tolerates_hand_edits() {
        let text = "  windows_key=false  \nhome_currency = \"usd\"\n# home_currency = \"JPY\"\nunknown = 3\n[section]\n";
        let expected = Config { windows_key: false, home_currency: "USD".into(), ..Config::default() };
        assert_eq!(Config::parse(text), expected);
        // Bad values keep the defaults.
        let text = "windows_key = yes\nhome_currency = \"XYZ\"\nhome_currency = CZK\n";
        assert_eq!(Config::parse(text), Config::default());
        assert_eq!(Config::parse(""), Config::default());
    }
}
