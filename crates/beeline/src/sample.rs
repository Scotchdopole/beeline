//! Phase 2 stand-in for the app index: a fixed list of entries and a simple
//! matcher, so the panel can be tried. Replaced by `beeline-search` (real apps,
//! fuzzy ranking, launch history) in Phase 3.

pub struct Entry {
    pub name: &'static str,
    /// A Windows Settings page rather than an app.
    pub settings: bool,
    /// Offers "Run as administrator".
    pub can_elevate: bool,
}

const fn app(name: &'static str, can_elevate: bool) -> Entry {
    Entry { name, settings: false, can_elevate }
}

const fn page(name: &'static str) -> Entry {
    Entry { name, settings: true, can_elevate: false }
}

/// Names as Windows shows them on the owner's PC (Store apps are localised).
pub const ENTRIES: &[Entry] = &[
    app("Terminál", true),
    app("Task Manager", true),
    app("File Explorer", false),
    app("Kalkulačka", false),
    app("Kamera", false),
    app("Hodiny", false),
    app("Command Prompt", true),
    app("Control Panel", true),
    app("Poznámkový blok", false),
    app("Malování", false),
    app("Windows PowerShell", true),
    app("Registry Editor", true),
    app("Výstřižky", false),
    app("Visual Studio Code", true),
    app("Microsoft Edge", false),
    app("Spotify", false),
    app("Discord", false),
    app("Steam", false),
    app("OBS Studio", true),
    app("Character Map", false),
    page("Bluetooth & devices"),
    page("Display"),
    page("Sound"),
    page("Wi-Fi"),
    page("Default apps"),
    page("Windows Update"),
    page("Night light"),
    page("Mouse"),
    page("Power & battery"),
    page("Date & time"),
];

pub const MAX_RESULTS: usize = 6;

/// Lower-case without diacritics, so "malovani" finds "Malování".
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'č' | 'ç' | 'ć' => 'c',
            'ď' => 'd',
            'é' | 'è' | 'ê' | 'ë' | 'ě' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ľ' | 'ĺ' | 'ł' => 'l',
            'ň' | 'ñ' | 'ń' => 'n',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ř' => 'r',
            'š' | 'ś' => 's',
            'ť' => 't',
            'ú' | 'ù' | 'û' | 'ü' | 'ů' => 'u',
            'ý' | 'ÿ' => 'y',
            'ž' | 'ź' | 'ż' => 'z',
            other => other,
        })
        .collect()
}

/// 3 = name starts with the query, 2 = a word does, 1 = letters in order.
fn score(name: &str, query: &str) -> Option<u8> {
    let name = fold(name);
    if name.starts_with(query) {
        return Some(3);
    }
    if name.split(|c: char| !c.is_alphanumeric()).any(|word| word.starts_with(query)) {
        return Some(2);
    }
    let mut letters = name.chars();
    query.chars().filter(|c| !c.is_whitespace()).all(|q| letters.any(|n| n == q)).then_some(1)
}

/// Best matches for `query`, best first, at most [`MAX_RESULTS`].
pub fn search(query: &str) -> Vec<&'static Entry> {
    let query = fold(query.trim());
    if query.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(u8, &'static Entry)> =
        ENTRIES.iter().filter_map(|entry| score(entry.name, &query).map(|s| (s, entry))).collect();
    // Stable sort keeps the list order among equal scores.
    scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
    scored.into_iter().take(MAX_RESULTS).map(|(_, entry)| entry).collect()
}

const FIELD: f32 = 64.0;
const DIVIDER: f32 = 1.0;
const INSET: f32 = 8.0;
const ROW: f32 = 48.0;
const GAP: f32 = 2.0;
const MESSAGE: f32 = 54.0;

/// Panel height (logical px) for `rows` results, or for the no-match message.
/// Must agree with the layout in `ui/app.slint`.
pub fn panel_height(rows: usize, message: bool) -> f32 {
    if rows > 0 {
        let n = rows.min(MAX_RESULTS) as f32;
        FIELD + DIVIDER + 2.0 * INSET + n * ROW + (n - 1.0) * GAP
    } else if message {
        FIELD + DIVIDER + MESSAGE
    } else {
        FIELD
    }
}

pub const MAX_PANEL_HEIGHT: f32 = FIELD + DIVIDER + 2.0 * INSET + 6.0 * ROW + 5.0 * GAP;

#[cfg(test)]
mod tests {
    use super::*;

    fn names(query: &str) -> Vec<&'static str> {
        search(query).iter().map(|e| e.name).collect()
    }

    #[test]
    fn folding_removes_czech_diacritics() {
        assert_eq!(fold("Poznámkový blok"), "poznamkovy blok");
        assert_eq!(fold("Výstřižky ŽŮŘ"), "vystrizky zur");
    }

    #[test]
    fn accents_are_optional_in_the_query() {
        assert_eq!(names("malovani"), vec!["Malování"]);
        assert_eq!(names("kalk").first(), Some(&"Kalkulačka"));
    }

    #[test]
    fn prefix_beats_word_start_beats_letters_in_order() {
        // "te": Terminál (prefix), then word starts, then subsequences.
        let found = names("te");
        assert_eq!(found.first(), Some(&"Terminál"));
        assert!(found.len() <= MAX_RESULTS);
        assert_eq!(names("upd").first(), Some(&"Windows Update"));
    }

    #[test]
    fn empty_or_unmatched_queries_find_nothing() {
        assert!(names("   ").is_empty());
        assert!(names("xyzzy").is_empty());
    }

    #[test]
    fn heights_match_the_layout() {
        assert_eq!(panel_height(0, false), 64.0);
        assert_eq!(panel_height(0, true), 119.0);
        assert_eq!(panel_height(1, false), 129.0);
        assert_eq!(panel_height(6, false), MAX_PANEL_HEIGHT);
        assert_eq!(panel_height(9, false), MAX_PANEL_HEIGHT);
        assert_eq!(MAX_PANEL_HEIGHT, 379.0);
    }
}
