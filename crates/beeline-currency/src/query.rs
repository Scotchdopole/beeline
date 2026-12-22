//! Reads a typed conversion: an amount with its currency (code or symbol, before
//! or after the number), then optionally "to"/"in" and the target currency.
//! Anything else is not a conversion, and the search goes on as usual.

use std::str::FromStr;

use rust_decimal::Decimal;

use crate::currencies::{self, Currency};

/// Longest input read as a possible conversion (characters).
const MAX_INPUT: usize = 64;
/// Whole-number digits accepted in an amount; keeps every result exact.
const MAX_INTEGER_DIGITS: usize = 15;
const MAX_FRACTION_DIGITS: usize = 10;

#[derive(Debug, PartialEq)]
pub struct Query {
    pub amount: Decimal,
    /// The amount as typed (for the swapped query).
    pub amount_text: String,
    pub from: &'static Currency,
    /// `None`: convert to the home currency.
    pub to: Option<&'static Currency>,
}

impl Query {
    /// The query with the direction reversed, e.g. `10 USD to CZK`; `to` is the
    /// target actually used (the home currency when none was typed).
    pub fn swapped_text(&self, to: &Currency) -> String {
        format!("{} {} to {}", self.amount_text, to.code, self.from.code)
    }
}

#[derive(Debug, PartialEq)]
enum Token {
    Number(String),
    Currency(&'static Currency),
    Connector,
}

/// The conversion `input` asks for, or `None` if it isn't one.
pub fn parse(input: &str) -> Option<Query> {
    if input.chars().count() > MAX_INPUT {
        return None;
    }
    let tokens = tokenize(input)?;
    let mut tokens = tokens.into_iter().peekable();

    let prefix = match tokens.peek() {
        Some(Token::Currency(currency)) => {
            let currency = *currency;
            tokens.next();
            Some(currency)
        }
        _ => None,
    };
    let Some(Token::Number(amount_text)) = tokens.next() else { return None };
    let suffix = match tokens.peek() {
        Some(Token::Currency(currency)) => {
            let currency = *currency;
            tokens.next();
            Some(currency)
        }
        _ => None,
    };
    let from = match (prefix, suffix) {
        (Some(currency), None) | (None, Some(currency)) => currency,
        _ => return None,
    };
    let to = match tokens.next() {
        None => None,
        Some(Token::Connector) => match tokens.next() {
            Some(Token::Currency(currency)) => Some(currency),
            _ => return None,
        },
        Some(Token::Currency(currency)) => Some(currency),
        Some(Token::Number(_)) => return None,
    };
    if tokens.next().is_some() {
        return None;
    }
    let amount = amount(&amount_text)?;
    Some(Query { amount, amount_text, from, to })
}

fn tokenize(input: &str) -> Option<Vec<Token>> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            // One decimal point (either kind), followed by at least one digit.
            if i + 1 < chars.len() && matches!(chars[i], '.' | ',') && chars[i + 1].is_ascii_digit() {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            tokens.push(Token::Number(chars[start..i].iter().collect()));
        } else if currencies::is_symbol_char(c) {
            tokens.push(Token::Currency(currencies::lookup(&c.to_string())?));
            i += 1;
        } else if c.is_alphabetic() {
            let start = i;
            while i < chars.len() && chars[i].is_alphabetic() {
                i += 1;
            }
            let mut word: String = chars[start..i].iter().collect();
            // R$ (Brazilian real): a letter and a symbol.
            if word.eq_ignore_ascii_case("r") && chars.get(i) == Some(&'$') {
                word.push('$');
                i += 1;
            }
            let lower = word.to_lowercase();
            if lower == "to" || lower == "in" {
                tokens.push(Token::Connector);
            } else {
                tokens.push(Token::Currency(currencies::lookup(&word)?));
            }
        } else {
            return None;
        }
    }
    Some(tokens)
}

fn amount(text: &str) -> Option<Decimal> {
    let text = text.replace(',', ".");
    let (integer, fraction) = text.split_once('.').unwrap_or((&text, ""));
    if integer.len() > MAX_INTEGER_DIGITS || fraction.len() > MAX_FRACTION_DIGITS {
        return None;
    }
    Decimal::from_str(&text).ok()
}
