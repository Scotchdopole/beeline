//! What can be searched: the installed apps, the built-in Settings pages, Beeline's
//! own settings, the buttons of a media player, and shutting down or restarting the PC.

use beeline_platform::{MediaKey, PowerAction, SETTINGS_APP_ID};
use beeline_search::settings_pages::SETTINGS_PAGES;
use beeline_search::{Index, Item, Kind};

use crate::data::AppRecord;

/// What opening a result does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// An app from the Start menu's list, by its AppUserModelID.
    App { id: String, can_elevate: bool },
    /// A built-in `ms-settings:` page, shown with its Windows pictogram.
    Settings { uri: &'static str, glyph: char },
    /// Beeline's own settings view.
    BeelineSettings,
    /// The introduction shown on the first launch.
    Tour,
    /// The volume of the PC and of each app.
    Mixer,
    /// The speed of the internet connection.
    SpeedTest,
    /// The playlists at Spotify, or the steps to connect it.
    Spotify,
    /// Shuts down or restarts the PC, after a second Enter.
    Power(PowerAction),
    /// A button of the media player; only shown while it can be pressed.
    Media(MediaKey),
}

impl Target {
    pub fn can_elevate(&self) -> bool {
        matches!(self, Self::App { can_elevate: true, .. })
    }

    /// Whose icon the result shows: the app's own, or the Settings app's.
    pub fn icon_id(&self) -> &str {
        match self {
            Self::App { id, .. } => id,
            Self::Settings { .. }
            | Self::BeelineSettings
            | Self::Tour
            | Self::Mixer
            | Self::SpeedTest
            | Self::Spotify
            | Self::Power(_)
            | Self::Media(_) => SETTINGS_APP_ID,
        }
    }
}

/// Named as in the Start menu, with other words people use.
const POWER: &[(&str, &str, &[&str], PowerAction)] = &[
    (
        "power:shutdown",
        "Shut down",
        &["shutdown pc", "shut down pc", "power off", "turn off pc", "turn off computer", "switch off"],
        PowerAction::ShutDown,
    ),
    ("power:restart", "Restart", &["restart pc", "restart computer", "reboot pc", "reboot computer"], PowerAction::Restart),
];

pub const MEDIA: &[(&str, &str, &[&str], MediaKey)] = &[
    ("media:play", "Play", &["resume", "play music"], MediaKey::Play),
    ("media:pause", "Pause", &["pause music", "stop music"], MediaKey::Pause),
    ("media:next", "Next track", &["next", "next song", "skip", "skip song"], MediaKey::Next),
    ("media:previous", "Previous track", &["previous", "previous song", "last song"], MediaKey::Previous),
];

pub struct Catalog {
    pub index: Index,
    /// Same order as `index.items()`.
    pub targets: Vec<Target>,
}

impl Catalog {
    pub fn new(apps: &[AppRecord]) -> Self {
        let mut items = Vec::with_capacity(apps.len() + SETTINGS_PAGES.len());
        let mut targets = Vec::with_capacity(items.capacity());
        for app in apps {
            items.push(Item { id: format!("app:{}", app.id), name: app.name.clone(), keywords: Vec::new(), kind: Kind::App });
            targets.push(Target::App { id: app.id.clone(), can_elevate: app.can_elevate });
        }
        for page in SETTINGS_PAGES {
            items.push(Item {
                id: format!("settings:{}", page.uri),
                name: page.name.to_owned(),
                keywords: page.keywords.iter().map(|k| (*k).to_owned()).collect(),
                kind: Kind::Setting,
            });
            targets.push(Target::Settings { uri: page.uri, glyph: page.glyph });
        }
        items.push(Item {
            id: "beeline:settings".into(),
            name: "Beeline settings".into(),
            keywords: ["beeline", "preferences", "options", "start with windows", "home currency", "windows key", "media controls"]
                .iter()
                .map(|k| (*k).to_owned())
                .collect(),
            kind: Kind::Setting,
        });
        targets.push(Target::BeelineSettings);
        items.push(Item {
            id: "beeline:tour".into(),
            name: crate::text::HOW_TO_USE.into(),
            keywords: ["help", "tutorial", "introduction", "tour", "guide", "beeline help", "getting started"]
                .iter()
                .map(|k| (*k).to_owned())
                .collect(),
            kind: Kind::Setting,
        });
        targets.push(Target::Tour);
        items.push(Item {
            id: "beeline:mixer".into(),
            name: crate::text::MIXER.into(),
            keywords: ["volume", "volume mixer", "app volume", "sound mixer"].iter().map(|k| (*k).to_owned()).collect(),
            kind: Kind::Setting,
        });
        targets.push(Target::Mixer);
        items.push(Item {
            id: "beeline:speedtest".into(),
            name: crate::text::SPEED_TEST.into(),
            keywords: ["speedtest", "internet speed", "network speed"].iter().map(|k| (*k).to_owned()).collect(),
            kind: Kind::Setting,
        });
        targets.push(Target::SpeedTest);
        items.push(Item {
            id: "beeline:spotify".into(),
            name: crate::text::SPOTIFY.into(),
            keywords: ["playlists", "my playlists", "connect spotify"].iter().map(|k| (*k).to_owned()).collect(),
            kind: Kind::Setting,
        });
        targets.push(Target::Spotify);
        for (id, name, keywords, action) in POWER {
            items.push(Item {
                id: (*id).into(),
                name: (*name).into(),
                keywords: keywords.iter().map(|k| (*k).to_owned()).collect(),
                kind: Kind::Setting,
            });
            targets.push(Target::Power(*action));
        }
        for (id, name, keywords, key) in MEDIA {
            items.push(Item {
                id: (*id).into(),
                name: (*name).into(),
                keywords: keywords.iter().map(|k| (*k).to_owned()).collect(),
                kind: Kind::Setting,
            });
            targets.push(Target::Media(*key));
        }
        Self { index: Index::new(items), targets }
    }

    /// Position of the item with this history id.
    pub fn position(&self, id: &str) -> Option<usize> {
        self.index.items().iter().position(|item| item.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_and_settings_pages_are_searchable_together() {
        let apps = [AppRecord {
            id: "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".into(),
            name: "Terminal".into(),
            packaged: true,
            can_elevate: true,
        }];
        let catalog = Catalog::new(&apps);
        assert_eq!(catalog.index.len(), 1 + SETTINGS_PAGES.len() + 5 + POWER.len() + MEDIA.len());
        assert_eq!(catalog.targets.len(), catalog.index.len());
        let found = catalog.index.search("term", &beeline_search::History::default(), 0, 6);
        assert_eq!(found.first().map(|&i| catalog.targets[i].can_elevate()), Some(true));
        let display = catalog.position("settings:ms-settings:display");
        assert!(display.is_some_and(|i| catalog.targets[i].icon_id() == SETTINGS_APP_ID));
        let own = catalog.index.search("beeline set", &beeline_search::History::default(), 0, 6);
        assert_eq!(own.first().map(|&i| &catalog.targets[i]), Some(&Target::BeelineSettings));
        let first = |query: &str| {
            let found = catalog.index.search(query, &beeline_search::History::default(), 0, 6);
            found.first().map(|&i| catalog.targets[i].clone())
        };
        for query in ["help", "tutorial", "how to"] {
            assert_eq!(first(query), Some(Target::Tour), "{query}");
        }
        for query in ["mixer", "mix"] {
            assert_eq!(first(query), Some(Target::Mixer), "{query}");
        }
        for query in ["speedtes", "speed te"] {
            assert_eq!(first(query), Some(Target::SpeedTest), "{query}");
        }
        let volume = catalog.index.search("volume", &beeline_search::History::default(), 0, 6);
        assert!(volume.iter().any(|&i| catalog.targets[i] == Target::Mixer));
        for query in ["shutdown", "shut down", "shutdown pc", "power off"] {
            assert_eq!(first(query), Some(Target::Power(PowerAction::ShutDown)), "{query}");
        }
        for query in ["restart", "reboot", "reboot pc", "restart pc"] {
            assert_eq!(first(query), Some(Target::Power(PowerAction::Restart)), "{query}");
        }
        for (query, key) in [
            ("play", MediaKey::Play),
            ("pause", MediaKey::Pause),
            ("next", MediaKey::Next),
            ("skip", MediaKey::Next),
            ("previous", MediaKey::Previous),
        ] {
            assert_eq!(first(query), Some(Target::Media(key)), "{query}");
        }
        let apps = catalog.index.search("apps", &beeline_search::History::default(), 0, 6);
        let installed = catalog.position("settings:ms-settings:appsfeatures");
        assert!(installed.is_some_and(|i| apps.contains(&i)));
    }
}
