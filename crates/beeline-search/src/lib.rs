//! Matching, ranking and launch history for Beeline. Pure Rust, no I/O.
//!
//! A query is matched against each item's name (and its keywords) with a set of
//! forgiving rules, best first: exact name, name prefix, word starts, initials,
//! keywords, substring, letters in order, one or two typos. The rule gives the
//! base score; local launch history adds a bonus on top.

mod history;
pub mod settings_pages;
mod text;

pub use history::History;
pub use text::fold;

use text::{Folded, distance_within};

/// What kind of thing a result opens. Apps sort before Settings pages on a tie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    App,
    Setting,
}

/// One searchable entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Stable id, used by the launch history.
    pub id: String,
    /// Name exactly as Windows shows it.
    pub name: String,
    /// Extra words that find the item ("wifi", "wallpaper").
    pub keywords: Vec<String>,
    pub kind: Kind,
}

struct Prepared {
    name: Folded,
    keywords: Vec<Folded>,
    /// Name letters for the typo check, per word.
    word_chars: Vec<Vec<char>>,
    /// `name.compact` as characters, and where each word starts in it.
    compact_chars: Vec<char>,
    word_starts: Vec<usize>,
}

/// An immutable, searchable set of items.
pub struct Index {
    items: Vec<Item>,
    prepared: Vec<Prepared>,
}

// Base scores per rule. The gaps leave room for the history bonus (≤ 340) to
// lift a much-used result above a slightly better match, but not above a far better one.
const EXACT: u32 = 1000;
const PREFIX: u32 = 900;
const COMPACT_PREFIX: u32 = 850;
const WORD_START: u32 = 800;
const INITIALS: u32 = 700;
const KEYWORD_EXACT: u32 = 650;
const KEYWORD: u32 = 600;
const SUBSTRING: u32 = 500;
const IN_ORDER: u32 = 300;
const TYPO: u32 = 200;

struct Query {
    text: String,
    words: Vec<String>,
    compact: String,
    chars: Vec<char>,
}

impl Index {
    pub fn new(items: Vec<Item>) -> Self {
        let prepared = items
            .iter()
            .map(|item| {
                let name = Folded::new(&item.name);
                let word_chars = name.words.iter().map(|word| word.chars().collect()).collect();
                let keywords = item.keywords.iter().map(|k| Folded::new(k)).collect();
                let compact_chars = name.compact.chars().collect();
                let word_starts = name
                    .words
                    .iter()
                    .scan(0, |start, word| {
                        let this = *start;
                        *start += word.chars().count();
                        Some(this)
                    })
                    .collect();
                Prepared { name, keywords, word_chars, compact_chars, word_starts }
            })
            .collect();
        Self { items, prepared }
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Indices of the best `limit` items for `query`, best first. An empty query
    /// finds nothing. `now` is the Unix time in seconds, for history recency.
    pub fn search(&self, query: &str, history: &History, now: u64, limit: usize) -> Vec<usize> {
        let text = fold(query);
        if text.is_empty() || limit == 0 {
            return Vec::new();
        }
        let words: Vec<String> = text.split(' ').map(str::to_owned).collect();
        let compact = words.concat();
        let chars = compact.chars().collect();
        let query = Query { text, words, compact, chars };

        let mut scored: Vec<(u32, usize)> = self
            .prepared
            .iter()
            .enumerate()
            .filter_map(|(index, prepared)| {
                let base = match_score(prepared, &query)?;
                Some((base + history.boost(&self.items[index].id, &query.text, now), index))
            })
            .collect();
        scored.sort_by(|&(score_a, a), &(score_b, b)| {
            let (item_a, item_b) = (&self.items[a], &self.items[b]);
            score_b
                .cmp(&score_a)
                .then(item_a.kind.cmp(&item_b.kind))
                .then(item_a.name.chars().count().cmp(&item_b.name.chars().count()))
                .then_with(|| self.prepared[a].name.text.cmp(&self.prepared[b].name.text))
                .then(a.cmp(&b))
        });
        scored.truncate(limit);
        scored.into_iter().map(|(_, index)| index).collect()
    }
}

fn match_score(item: &Prepared, query: &Query) -> Option<u32> {
    let name = &item.name;
    if name.text == query.text {
        return Some(EXACT);
    }
    if name.text.starts_with(&query.text) {
        return Some(PREFIX);
    }
    if name.compact.starts_with(&query.compact) {
        return Some(COMPACT_PREFIX);
    }
    if words_in_order(&name.words, &query.words) {
        return Some(WORD_START);
    }
    if query.compact.chars().count() >= 2 && name.initials.starts_with(&query.compact) {
        return Some(INITIALS);
    }
    let mut best = None;
    for keyword in &item.keywords {
        if keyword.text == query.text {
            best = best.max(Some(KEYWORD_EXACT));
        } else if keyword.text.starts_with(&query.text) || words_in_order(&keyword.words, &query.words) {
            best = best.max(Some(KEYWORD));
        }
    }
    if best.is_some() {
        return best;
    }
    if query.chars.len() >= 2 && name.text.contains(&query.text) {
        return Some(SUBSTRING);
    }
    if let Some(bonus) = in_order(item, &query.chars) {
        return Some(IN_ORDER + bonus);
    }
    typo(&item.word_chars, &query.chars).then_some(TYPO)
}

/// Every query word starts a name word, in order ("vis code" → "Visual Studio Code").
fn words_in_order(words: &[String], query: &[String]) -> bool {
    let mut remaining = words.iter();
    query.iter().all(|q| remaining.by_ref().any(|word| word.starts_with(q.as_str())))
}

/// The query's letters appear in the name in order, the first one at the start
/// of a word ("vscode" → "Visual Studio Code"). The bonus (0–100) rewards a
/// tight match.
fn in_order(item: &Prepared, query: &[char]) -> Option<u32> {
    let first = *query.first()?;
    if query.len() < 2 {
        return None;
    }
    let compact = &item.compact_chars;
    let mut best: Option<usize> = None;
    for &word_start in &item.word_starts {
        if compact.get(word_start) != Some(&first) {
            continue;
        }
        let mut position = word_start;
        let mut matched = 0;
        for &c in query {
            while position < compact.len() && compact[position] != c {
                position += 1;
            }
            if position == compact.len() {
                break;
            }
            matched += 1;
            position += 1;
        }
        if matched == query.len() {
            let span = position - word_start;
            best = Some(best.map_or(span, |b| b.min(span)));
        }
    }
    best.map(|span| (100 * query.len() / span.max(1)) as u32)
}

/// One typo (two for long queries) against the start of a name word, keeping
/// the first letter: "termnal" → "Terminal". Needs at least 4 letters.
fn typo(words: &[Vec<char>], query: &[char]) -> bool {
    if query.len() < 4 {
        return false;
    }
    let limit = if query.len() >= 8 { 2 } else { 1 };
    words.iter().any(|word| {
        if word.first() != query.first() {
            return false;
        }
        (query.len().saturating_sub(limit)..=query.len() + limit)
            .filter(|&length| length <= word.len() && length > 0)
            .any(|length| distance_within(query, &word[..length], limit).is_some())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn app(name: &str) -> Item {
        Item { id: format!("app:{name}"), name: name.to_owned(), keywords: Vec::new(), kind: Kind::App }
    }

    fn page(name: &str, keywords: &[&str]) -> Item {
        Item {
            id: format!("settings:{name}"),
            name: name.to_owned(),
            keywords: keywords.iter().map(|k| (*k).to_owned()).collect(),
            kind: Kind::Setting,
        }
    }

    fn index() -> Index {
        Index::new(vec![
            app("Terminal"),
            app("Task Manager"),
            app("Calculator"),
            app("Visual Studio Code"),
            app("Command Prompt"),
            app("Microsoft OneDrive"),
            app("Malování"),
            app("Steam"),
            app("Notepad"),
            page("Display", &["screen", "resolution", "brightness"]),
            page("Wi-Fi", &["wireless", "wlan"]),
            page("Date & time", &["clock", "timezone"]),
            page("Calculator settings", &[]),
        ])
    }

    fn names(index: &Index, history: &History, query: &str) -> Vec<String> {
        index.search(query, history, NOW, 6).into_iter().map(|i| index.items()[i].name.clone()).collect()
    }

    fn first(query: &str) -> Option<String> {
        names(&index(), &History::default(), query).into_iter().next()
    }

    #[test]
    fn rules_find_the_expected_first_result() {
        assert_eq!(first("term").as_deref(), Some("Terminal"));
        assert_eq!(first("code").as_deref(), Some("Visual Studio Code"));
        assert_eq!(first("vis code").as_deref(), Some("Visual Studio Code"));
        assert_eq!(first("vsc").as_deref(), Some("Visual Studio Code"));
        assert_eq!(first("vscode").as_deref(), Some("Visual Studio Code"));
        assert_eq!(first("drive").as_deref(), Some("Microsoft OneDrive"));
        assert_eq!(first("malovani").as_deref(), Some("Malování"));
        assert_eq!(first("wifi").as_deref(), Some("Wi-Fi"));
        assert_eq!(first("wireless").as_deref(), Some("Wi-Fi"));
        assert_eq!(first("clock").as_deref(), Some("Date & time"));
        assert_eq!(first("termnal").as_deref(), Some("Terminal"));
        assert_eq!(first("calcualtor").as_deref(), Some("Calculator"));
    }

    #[test]
    fn apps_come_before_settings_and_shorter_names_first() {
        assert_eq!(names(&index(), &History::default(), "calc"), ["Calculator", "Calculator settings"]);
        assert_eq!(first("t").as_deref(), Some("Terminal"));
    }

    #[test]
    fn nothing_for_empty_or_unmatched_queries() {
        let history = History::default();
        assert!(names(&index(), &history, "  ").is_empty());
        assert!(names(&index(), &history, "xyzzy").is_empty());
        assert!(index().search("t", &history, NOW, 0).is_empty());
    }

    #[test]
    fn at_most_limit_results() {
        assert!(names(&index(), &History::default(), "e").len() <= 6);
    }

    #[test]
    fn history_lifts_what_you_open() {
        let index = index();
        let mut history = History::default();
        assert_eq!(names(&index, &history, "t").first().map(String::as_str), Some("Terminal"));
        for _ in 0..3 {
            history.record("t", "app:Task Manager", NOW);
        }
        assert_eq!(names(&index, &history, "t").first().map(String::as_str), Some("Task Manager"));
        // A far better match still wins over history.
        assert_eq!(names(&index, &history, "terminal").first().map(String::as_str), Some("Terminal"));
    }

    #[test]
    fn fast_enough_for_two_thousand_items() {
        let mut items = Vec::new();
        for i in 0..2000 {
            items.push(app(&format!("Application number {i} Studio Tools")));
        }
        let index = Index::new(items);
        let history = History::default();
        let started = std::time::Instant::now();
        for query in ["a", "ap", "app", "stud", "numbr", "ant", "xyz"] {
            let _ = index.search(query, &history, NOW, 6);
        }
        // Generous bound for debug builds; the release-build figure is measured
        // by `cargo run --release -p beeline-search --example bench`.
        assert!(started.elapsed().as_millis() < 500);
    }
}
