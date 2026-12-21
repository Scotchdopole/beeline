//! Local launch history: what was opened, how often, how recently, and which
//! result was picked for a given query. Stored only on this PC.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::text::fold;

/// Most remembered queries; the least recently used are forgotten first.
const MAX_QUERIES: usize = 500;
const DAY: f64 = 86_400.0;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Usage {
    count: u32,
    /// Unix time in seconds.
    last: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct History {
    /// Uses per result id.
    #[serde(default)]
    items: HashMap<String, Usage>,
    /// Folded query → result id → uses.
    #[serde(default)]
    picks: HashMap<String, HashMap<String, Usage>>,
}

impl History {
    /// Remembers that `id` was opened after typing `query`, at Unix time `now`.
    pub fn record(&mut self, query: &str, id: &str, now: u64) {
        bump(self.items.entry(id.to_owned()).or_default(), now);
        let query = fold(query);
        if query.is_empty() {
            return;
        }
        bump(self.picks.entry(query).or_default().entry(id.to_owned()).or_default(), now);
        if self.picks.len() > MAX_QUERIES {
            let oldest = self
                .picks
                .iter()
                .min_by_key(|(_, ids)| ids.values().map(|usage| usage.last).max().unwrap_or(0))
                .map(|(query, _)| query.clone());
            if let Some(oldest) = oldest {
                self.picks.remove(&oldest);
            }
        }
    }

    /// Forgets everything.
    pub fn clear(&mut self) {
        self.items.clear();
        self.picks.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Ranking bonus for `id` when the folded query is `query`: up to 160 for
    /// frequent use (fading with time), plus up to 180 when this result was
    /// picked for exactly this query before.
    pub(crate) fn boost(&self, id: &str, query: &str, now: u64) -> u32 {
        let usage = self.items.get(id).map_or(0.0, |usage| {
            let frequency = (40.0 * f64::from(usage.count).ln_1p()).min(160.0);
            let age_days = now.saturating_sub(usage.last) as f64 / DAY;
            frequency * (0.4 + 0.6 * 0.5f64.powf(age_days / 14.0))
        });
        let picked = self
            .picks
            .get(query)
            .and_then(|ids| ids.get(id))
            .map_or(0, |usage| 60 * usage.count.min(3));
        usage as u32 + picked
    }
}

fn bump(usage: &mut Usage, now: u64) {
    usage.count = usage.count.saturating_add(1);
    usage.last = usage.last.max(now);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    #[test]
    fn frequent_and_recent_use_ranks_higher() {
        let mut history = History::default();
        assert_eq!(history.boost("a", "", NOW), 0);
        history.record("", "a", NOW);
        let once = history.boost("a", "", NOW);
        for _ in 0..9 {
            history.record("", "a", NOW);
        }
        let often = history.boost("a", "", NOW);
        assert!(often > once && once > 0);
        let later = history.boost("a", "", NOW + 60 * 86_400);
        assert!(later < often);
    }

    #[test]
    fn a_query_remembers_its_pick() {
        let mut history = History::default();
        history.record("Te", "terminal", NOW);
        assert!(history.boost("terminal", "te", NOW) > history.boost("terminal", "t", NOW));
    }

    #[test]
    fn remembered_queries_are_bounded() {
        let mut history = History::default();
        for i in 0..(MAX_QUERIES as u64 + 20) {
            history.record(&format!("q{i}"), "a", NOW + i);
        }
        assert_eq!(history.picks.len(), MAX_QUERIES);
        assert!(history.picks.contains_key(&format!("q{}", MAX_QUERIES + 19)));
        assert!(!history.picks.contains_key("q0"));
    }

    #[test]
    fn survives_a_round_trip_and_tolerates_missing_fields() {
        let mut history = History::default();
        history.record("calc", "calculator", NOW);
        let json = serde_json::to_string(&history).unwrap_or_default();
        assert_eq!(serde_json::from_str::<History>(&json).ok(), Some(history));
        assert_eq!(serde_json::from_str::<History>("{}").ok(), Some(History::default()));
    }
}
