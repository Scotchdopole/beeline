//! Exchange rates: the European Central Bank's euro reference rates, as
//! Frankfurter serves them, and Beeline's cache file of them.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::currencies;

/// The day the rates are from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RateDate {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

impl RateDate {
    /// From `YYYY-MM-DD`.
    pub fn parse(text: &str) -> Option<RateDate> {
        let mut parts = text.split('-');
        let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() || year.len() != 4 || month.len() != 2 || day.len() != 2 {
            return None;
        }
        let date = RateDate { year: year.parse().ok()?, month: month.parse().ok()?, day: day.parse().ok()? };
        let valid = (1999..=9999).contains(&date.year) && (1..=12).contains(&date.month) && (1..=31).contains(&date.day);
        valid.then_some(date)
    }

    fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// As shown: `19 Dec 2026`.
impl fmt::Display for RateDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let month = MONTHS.get(usize::from(self.month).saturating_sub(1)).copied().unwrap_or("");
        write!(f, "{} {month} {}", self.day, self.year)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum RatesError {
    /// Not the JSON document expected.
    Malformed,
    /// Rates against another base than the euro.
    NotEuroBase,
    /// A missing, zero, negative or absurd rate, or no rates at all.
    BadRate,
}

/// Units of each currency per euro, on one day.
#[derive(Clone, Debug, PartialEq)]
pub struct Rates {
    date: RateDate,
    per_euro: BTreeMap<&'static str, Decimal>,
}

/// The API's answer: `{"amount":1.0,"base":"EUR","date":"2026-12-21","rates":{"CZK":24.491,…}}`.
#[derive(Deserialize)]
struct ApiRates {
    base: String,
    date: String,
    rates: BTreeMap<String, serde_json::Number>,
}

/// The cache file. Rates are kept as text, so they read back exactly.
#[derive(Serialize, Deserialize)]
struct CacheFile {
    date: String,
    /// When they were downloaded (seconds since 1970, UTC).
    fetched: u64,
    rates: BTreeMap<String, String>,
}

/// Largest rate accepted (units per euro); the real maximum is about 20 000 (IDR).
const MAX_RATE: i64 = 1_000_000_000;

impl Rates {
    /// Reads and checks the API's answer. Currencies Beeline doesn't know are skipped.
    pub fn from_api_json(bytes: &[u8]) -> Result<Rates, RatesError> {
        let api: ApiRates = serde_json::from_slice(bytes).map_err(|_| RatesError::Malformed)?;
        if api.base != "EUR" {
            return Err(RatesError::NotEuroBase);
        }
        let date = RateDate::parse(&api.date).ok_or(RatesError::Malformed)?;
        let rates = api.rates.iter().map(|(code, number)| (code.as_str(), number_to_decimal(number)));
        Rates::build(date, rates)
    }

    /// The cache file's text.
    pub fn to_cache_json(&self, fetched: u64) -> String {
        let rates = self.per_euro.iter().map(|(code, rate)| ((*code).to_owned(), rate.to_string())).collect();
        let file = CacheFile { date: self.date.iso(), fetched, rates };
        serde_json::to_string_pretty(&file).unwrap_or_default()
    }

    /// Reads a cache file: the rates and when they were downloaded.
    pub fn from_cache_json(bytes: &[u8]) -> Result<(Rates, u64), RatesError> {
        let file: CacheFile = serde_json::from_slice(bytes).map_err(|_| RatesError::Malformed)?;
        let date = RateDate::parse(&file.date).ok_or(RatesError::Malformed)?;
        let rates = file.rates.iter().map(|(code, rate)| (code.as_str(), Decimal::from_str(rate).ok()));
        Ok((Rates::build(date, rates)?, file.fetched))
    }

    fn build<'a>(date: RateDate, rates: impl Iterator<Item = (&'a str, Option<Decimal>)>) -> Result<Rates, RatesError> {
        let mut per_euro = BTreeMap::new();
        for (code, rate) in rates {
            // A currency this version doesn't know (the ECB adds one rarely).
            let Some(currency) = currencies::by_code(code).filter(|c| c.code == code && c.code != "EUR") else {
                continue;
            };
            let rate = rate.ok_or(RatesError::BadRate)?;
            if rate <= Decimal::ZERO || rate > Decimal::from(MAX_RATE) {
                return Err(RatesError::BadRate);
            }
            per_euro.insert(currency.code, rate);
        }
        if per_euro.is_empty() {
            return Err(RatesError::BadRate);
        }
        per_euro.insert("EUR", Decimal::ONE);
        Ok(Rates { date, per_euro })
    }

    pub fn date(&self) -> RateDate {
        self.date
    }

    /// Units of `code` per euro.
    pub fn per_euro(&self, code: &str) -> Option<Decimal> {
        self.per_euro.get(code).copied()
    }
}

/// JSON numbers as written (`24.491`, or `1e-5`), exactly.
fn number_to_decimal(number: &serde_json::Number) -> Option<Decimal> {
    let text = number.to_string();
    Decimal::from_str(&text).or_else(|_| Decimal::from_scientific(&text)).ok()
}
