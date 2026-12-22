//! Beeline's conversions besides currencies: units of measurement, time zones and
//! number systems. Reads the typed query and writes the texts to show; no I/O (the
//! time zone rules come from Windows through [`Clock`]).

mod numerals;
mod times;
mod units;

pub use times::{Clock, time_text, zone_keys};

use beeline_calc::NumberFormat;

/// Longest input read as a possible conversion (characters).
const MAX_INPUT: usize = 96;

/// A conversion ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversion {
    /// The answer at the end of the search field: `6.213712 mi`.
    pub answer: String,
    /// What Enter copies: the value alone, without unit or grouping.
    pub copy: String,
    /// First line of the row under the field: `1 km = 0.6213712 mi`.
    pub line: String,
    /// Second line: `Kilometers to miles`.
    pub detail: String,
    /// The query reversed, for Swap.
    pub swapped: String,
}

/// The conversion `query` asks for, or `None` if it isn't one. Without a `clock`
/// (time zones not read yet) there are no time conversions.
pub fn convert(query: &str, format: &NumberFormat, clock: Option<&Clock>) -> Option<Conversion> {
    if query.chars().count() > MAX_INPUT {
        return None;
    }
    numerals::convert(query, format)
        .or_else(|| times::convert(query, clock?))
        .or_else(|| units::convert(query, format))
}

/// Words between the source and the target.
fn is_connector(word: &str) -> bool {
    matches!(word, "to" | "in" | "into" | "as" | "=" | "->" | "→")
}

/// Splits `words` into a source and an optional target: `km`, `km mi`, `km to mi`.
/// Names may have several words. `lookup` finds what a phrase names.
fn source_and_target<T>(words: &[&str], lookup: impl Fn(&str) -> Option<T>) -> Option<(T, Option<T>)> {
    (1..=words.len()).rev().find_map(|split| {
        let source = lookup(&words[..split].join(" "))?;
        let rest = &words[split..];
        if rest.is_empty() { Some((source, None)) } else { Some((source, Some(target(rest, &lookup)?))) }
    })
}

/// A target with or without its connector: `mi`, `to mi`. (`in` alone is inches.)
fn target<T>(words: &[&str], lookup: impl Fn(&str) -> Option<T>) -> Option<T> {
    match words {
        [first, rest @ ..] if !rest.is_empty() && is_connector(&first.to_lowercase()) => lookup(&rest.join(" ")),
        _ => lookup(&words.join(" ")),
    }
}

#[cfg(test)]
mod tests;
