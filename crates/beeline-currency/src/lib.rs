//! Beeline's currency conversion. Reading the typed query, converting with exact
//! decimals through the euro, formatting, and the rates format; no I/O (the
//! download lives in `beeline-platform`, the thread in the app).

mod currencies;
mod query;
mod rates;

pub use currencies::{CURRENCIES, Currency, by_code};
pub use query::{Query, parse};
pub use rates::{RateDate, Rates, RatesError};

use beeline_calc::NumberFormat;
use rust_decimal::{Decimal, RoundingStrategy};

/// Significant digits of the rate line (`1 CZK = 0.04083 USD`).
const RATE_DIGITS: u32 = 4;
/// Significant digits of a result too small for the currency's decimals.
const SMALL_DIGITS: u32 = 2;

/// A conversion ready to show.
#[derive(Clone, Debug, PartialEq)]
pub struct Conversion {
    pub from: &'static Currency,
    pub to: &'static Currency,
    pub amount: Decimal,
    pub result: Decimal,
    /// Units of `to` per unit of `from`.
    pub rate: Decimal,
}

/// Converts `query` with `rates`. A query without a target converts to `home`.
/// `None` when the target is the source, or a rate is missing.
pub fn convert(query: &Query, rates: &Rates, home: &'static Currency) -> Option<Conversion> {
    let to = query.to.unwrap_or(home);
    if to == query.from {
        return None;
    }
    let (from_rate, to_rate) = (rates.per_euro(query.from.code)?, rates.per_euro(to.code)?);
    let rate = to_rate.checked_div(from_rate)?;
    let result = query.amount.checked_mul(to_rate)?.checked_div(from_rate)?;
    Some(Conversion { from: query.from, to, amount: query.amount, result, rate })
}

impl Conversion {
    /// The answer at the end of the search field: `0,42 USD`.
    pub fn answer(&self, format: &NumberFormat) -> String {
        let (integer, fraction) = self.result_parts();
        format!("{} {}", join(&format.grouped(&integer), &format.decimal, &fraction), self.to.code)
    }

    /// What Enter copies: the number alone, regional decimal point, no grouping.
    pub fn copy_text(&self, format: &NumberFormat) -> String {
        let (integer, fraction) = self.result_parts();
        join(&integer, &format.decimal, &fraction)
    }

    /// `1 CZK = 0,04083 USD`.
    pub fn rate_line(&self, format: &NumberFormat) -> String {
        let (integer, fraction) = parts(significant(self.rate, RATE_DIGITS));
        format!(
            "1 {} = {} {}",
            self.from.code,
            join(&format.grouped(&integer), &format.decimal, &fraction),
            self.to.code
        )
    }

    /// The result rounded to the target currency's decimals; a result too small
    /// for them keeps two significant digits instead of showing as zero.
    fn result_parts(&self) -> (String, String) {
        let decimals = self.to.decimals;
        let rounded = self.result.round_dp_with_strategy(decimals, RoundingStrategy::MidpointAwayFromZero);
        if rounded.is_zero() && !self.result.is_zero() {
            return parts(significant(self.result, SMALL_DIGITS));
        }
        let text = format!("{rounded:.prec$}", prec = decimals as usize);
        match text.split_once('.') {
            Some((integer, fraction)) => (integer.to_owned(), fraction.to_owned()),
            None => (text, String::new()),
        }
    }
}

/// `value` rounded to `digits` significant digits, without trailing zeros.
fn significant(value: Decimal, digits: u32) -> Decimal {
    if value.is_zero() {
        return value;
    }
    let mut exponent: i32 = 0;
    let mut scaled = value.abs();
    let ten = Decimal::TEN;
    while scaled >= ten {
        scaled /= ten;
        exponent += 1;
    }
    while scaled < Decimal::ONE {
        scaled *= ten;
        exponent -= 1;
    }
    let places = digits as i32 - 1 - exponent;
    if places >= 0 {
        value.round_dp_with_strategy(places as u32, RoundingStrategy::MidpointAwayFromZero).normalize()
    } else {
        let step = Decimal::from(10i64.pow(places.unsigned_abs()));
        ((value / step).round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero) * step).normalize()
    }
}

/// Integer and fraction digits of a non-negative decimal.
fn parts(value: Decimal) -> (String, String) {
    let text = value.abs().to_string();
    match text.split_once('.') {
        Some((integer, fraction)) => (integer.to_owned(), fraction.to_owned()),
        None => (text, String::new()),
    }
}

fn join(integer: &str, point: &str, fraction: &str) -> String {
    if fraction.is_empty() { integer.to_owned() } else { format!("{integer}{point}{fraction}") }
}

#[cfg(test)]
mod tests;
