//! Number systems: `255 to hex`, `0xFF`, `1010 binary to decimal`, `2026 to roman`.

use beeline_calc::NumberFormat;

use crate::{Conversion, is_connector, source_and_target, target};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    /// Digits in a base from 2 to 36.
    Base(u32),
    Roman,
}

const BINARY: System = System::Base(2);
const OCTAL: System = System::Base(8);
const DECIMAL: System = System::Base(10);
const HEX: System = System::Base(16);
/// Largest number written in Roman numerals.
const MAX_ROMAN: u64 = 3999;

impl System {
    fn parse(self, digits: &str) -> Option<u64> {
        match self {
            Self::Base(base) if digits.bytes().all(|b| b.is_ascii_alphanumeric()) => {
                u64::from_str_radix(digits, base).ok()
            }
            Self::Base(_) => None,
            Self::Roman => from_roman(digits),
        }
    }

    /// The number alone, as typed or copied.
    fn write(self, value: u64) -> Option<String> {
        match self {
            Self::Base(base) => Some(in_base(value, base)),
            Self::Roman => to_roman(value),
        }
    }

    /// The number for the screen, grouped where that helps reading.
    fn display(self, value: u64, format: &NumberFormat) -> Option<String> {
        let text = self.write(value)?;
        Some(match self {
            DECIMAL => format.grouped(&text),
            BINARY => {
                let digits = text.as_bytes();
                let first = (digits.len() - 1) % 4 + 1;
                let mut groups = vec![&text[..first]];
                groups.extend((first..digits.len()).step_by(4).map(|start| &text[start..start + 4]));
                groups.join(" ")
            }
            _ => text,
        })
    }

    /// Typing it finds the system again.
    fn name(self) -> String {
        match self {
            BINARY => "binary".into(),
            OCTAL => "octal".into(),
            DECIMAL => "decimal".into(),
            HEX => "hex".into(),
            Self::Base(base) => format!("base {base}"),
            Self::Roman => "Roman".into(),
        }
    }
}

fn lookup(phrase: &str) -> Option<System> {
    let phrase = phrase.to_lowercase();
    Some(match phrase.as_str() {
        "bin" | "binary" => BINARY,
        "oct" | "octal" => OCTAL,
        "dec" | "decimal" => DECIMAL,
        "hex" | "hexadecimal" => HEX,
        "roman" | "roman numeral" | "roman numerals" => System::Roman,
        _ => {
            let base = phrase.strip_prefix("base")?.trim_start().parse().ok()?;
            (2..=36).contains(&base).then_some(System::Base(base))?
        }
    })
}

pub fn convert(query: &str, format: &NumberFormat) -> Option<Conversion> {
    let words: Vec<&str> = query.split_whitespace().collect();
    let (&number, rest) = words.split_first()?;
    let (value, from, to) = read(number, rest)?;
    if from == to {
        return None;
    }
    let (source, result) = (from.display(value, format)?, to.display(value, format)?);
    let plain = to.write(value)?;
    Some(Conversion {
        line: format!("{source} {} = {result} {}", from.name(), to.name()),
        detail: others(value, from, to, format),
        swapped: format!("{plain} {} to {}", to.name(), from.name()),
        answer: result,
        copy: plain,
    })
}

/// The number, the system it is written in and the one to convert to.
fn read(number: &str, rest: &[&str]) -> Option<(u64, System, System)> {
    let lower = number.to_lowercase();
    for (prefix, system) in [("0x", HEX), ("0b", BINARY), ("0o", OCTAL)] {
        if let Some(digits) = lower.strip_prefix(prefix) {
            let to = if rest.is_empty() { DECIMAL } else { target(rest, lookup)? };
            return Some((system.parse(digits)?, system, to));
        }
    }
    // "255 to hex": the system isn't named, so it follows from the digits.
    if rest.len() > 1 && is_connector(&rest[0].to_lowercase()) {
        let to = target(rest, lookup)?;
        let from = guess(&lower, to)?;
        return Some((from.parse(&lower)?, from, to));
    }
    let (from, to) = source_and_target(rest, lookup)?;
    Some((from.parse(&lower)?, from, to.unwrap_or(DECIMAL)))
}

/// Decimal, unless decimal is the target: then `1010` is binary and `ff` hex.
fn guess(digits: &str, to: System) -> Option<System> {
    if to != DECIMAL {
        return Some(DECIMAL);
    }
    if digits.len() > 1 && digits.bytes().all(|b| matches!(b, b'0' | b'1')) {
        return Some(BINARY);
    }
    let hex = digits.bytes().all(|b| b.is_ascii_hexdigit()) && digits.bytes().any(|b| b.is_ascii_alphabetic());
    hex.then_some(HEX)
}

/// The same number in the other common systems: `Binary 1111 1111, octal 377`.
fn others(value: u64, from: System, to: System, format: &NumberFormat) -> String {
    let mut text = [DECIMAL, HEX, OCTAL, BINARY]
        .into_iter()
        .filter(|&system| system != from && system != to)
        .filter_map(|system| Some(format!("{} {}", system.name(), system.display(value, format)?)))
        .collect::<Vec<_>>()
        .join(", ");
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

fn in_base(mut value: u64, base: u32) -> String {
    let mut digits = Vec::new();
    loop {
        let digit = (value % u64::from(base)) as u32;
        digits.push(char::from_digit(digit, base).unwrap_or('0').to_ascii_uppercase());
        value /= u64::from(base);
        if value == 0 {
            return digits.iter().rev().collect();
        }
    }
}

const ROMAN: [(u64, &str); 13] = [
    (1000, "M"),
    (900, "CM"),
    (500, "D"),
    (400, "CD"),
    (100, "C"),
    (90, "XC"),
    (50, "L"),
    (40, "XL"),
    (10, "X"),
    (9, "IX"),
    (5, "V"),
    (4, "IV"),
    (1, "I"),
];

fn to_roman(mut value: u64) -> Option<String> {
    if !(1..=MAX_ROMAN).contains(&value) {
        return None;
    }
    let mut text = String::new();
    for (size, letters) in ROMAN {
        while value >= size {
            text.push_str(letters);
            value -= size;
        }
    }
    Some(text)
}

/// Only the standard spelling counts (`IV`, not `IIII`).
fn from_roman(text: &str) -> Option<u64> {
    let text = text.to_ascii_uppercase();
    let mut rest = text.as_str();
    let mut value = 0;
    for (size, letters) in ROMAN {
        while let Some(shorter) = rest.strip_prefix(letters) {
            value += size;
            rest = shorter;
        }
    }
    (rest.is_empty() && to_roman(value)? == text).then_some(value)
}
