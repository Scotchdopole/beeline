//! What can be searched: the installed apps, the built-in Settings pages and
//! Beeline's own settings.

use beeline_platform::SETTINGS_APP_ID;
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
}

impl Target {
    pub fn can_elevate(&self) -> bool {
        matches!(self, Self::App { can_elevate: true, .. })
    }

    /// Whose icon the result shows: the app's own, or the Settings app's.
    pub fn icon_id(&self) -> &str {
        match self {
            Self::App { id, .. } => id,
            Self::Settings { .. } | Self::BeelineSettings => SETTINGS_APP_ID,
        }
    }
}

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
            keywords: ["beeline", "preferences", "options", "start with windows", "home currency", "windows key"]
                .iter()
                .map(|k| (*k).to_owned())
                .collect(),
            kind: Kind::Setting,
        });
        targets.push(Target::BeelineSettings);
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
        assert_eq!(catalog.index.len(), 1 + SETTINGS_PAGES.len() + 1);
        assert_eq!(catalog.targets.len(), catalog.index.len());
        let found = catalog.index.search("term", &beeline_search::History::default(), 0, 6);
        assert_eq!(found.first().map(|&i| catalog.targets[i].can_elevate()), Some(true));
        let display = catalog.position("settings:ms-settings:display");
        assert!(display.is_some_and(|i| catalog.targets[i].icon_id() == SETTINGS_APP_ID));
        let own = catalog.index.search("beeline set", &beeline_search::History::default(), 0, 6);
        assert_eq!(own.first().map(|&i| &catalog.targets[i]), Some(&Target::BeelineSettings));
        let apps = catalog.index.search("apps", &beeline_search::History::default(), 0, 6);
        let installed = catalog.position("settings:ms-settings:appsfeatures");
        assert!(installed.is_some_and(|i| apps.contains(&i)));
    }
}
