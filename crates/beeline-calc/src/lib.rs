//! Beeline's calculator. Typed text is lexed and parsed into an AST and evaluated
//! by hand-written code; nothing is ever executed (ADR-004).

mod digits;
mod eval;
mod parse;

pub use eval::CalcError;
pub use parse::MAX_INPUT;

use digits::Digits;
use eval::Num;

/// Significant digits shown for ordinary results.
const SIGNIFICANT: usize = 15;
/// Significant digits shown in scientific notation.
const SCIENTIFIC_SIGNIFICANT: usize = 10;

/// The result of a calculation.
#[derive(Clone, Copy, Debug)]
pub struct Value(Num);

/// Evaluates `input`. `None` when it is not a complete calculation: incomplete,
/// not an expression, or without any operator or function (a lone number).
pub fn evaluate(input: &str) -> Option<Result<Value, CalcError>> {
    let expr = parse::parse(input, true)?;
    Some(eval::evaluate(&expr).map(Value))
}

/// Like [`evaluate`], but a lone number or constant counts too (the calculator
/// view, where the expression is often just the previous result).
pub fn evaluate_any(input: &str) -> Option<Result<Value, CalcError>> {
    let expr = parse::parse(input, false)?;
    Some(eval::evaluate(&expr).map(Value))
}

/// How numbers are written (Windows regional settings).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberFormat {
    pub decimal: String,
    pub group: String,
    /// Group sizes from the right; the last one repeats. Empty = no grouping.
    pub group_sizes: Vec<usize>,
}

impl Default for NumberFormat {
    fn default() -> Self {
        NumberFormat { decimal: ".".into(), group: ",".into(), group_sizes: vec![3] }
    }
}

impl NumberFormat {
    /// From Windows' `LOCALE_SDECIMAL`, `LOCALE_STHOUSAND` and `LOCALE_SGROUPING` (e.g. "3;0", "3;2;0").
    pub fn from_windows(decimal: &str, group: &str, grouping: &str) -> NumberFormat {
        let group_sizes = grouping
            .split(';')
            .filter_map(|s| s.trim().parse::<usize>().ok())
            .filter(|&n| n > 0)
            .collect();
        let decimal = if decimal.is_empty() { ".".to_owned() } else { decimal.to_owned() };
        NumberFormat { decimal, group: group.to_owned(), group_sizes }
    }

    /// The decimal point to use in text the parser reads back.
    pub fn input_decimal(&self) -> &str {
        if self.decimal == "," { "," } else { "." }
    }

    /// Groups the digits of a whole number (`"1234567"` → `"1.234.567"`).
    pub fn grouped(&self, integer: &str) -> String {
        if self.group_sizes.is_empty() || self.group.is_empty() {
            return integer.to_owned();
        }
        let mut groups = Vec::new();
        let mut rest = integer;
        let mut sizes = self.group_sizes.iter();
        let mut size = *sizes.next().unwrap_or(&3);
        while rest.len() > size {
            let (head, tail) = rest.split_at(rest.len() - size);
            groups.push(tail);
            rest = head;
            if let Some(&next) = sizes.next() {
                size = next;
            }
        }
        groups.push(rest);
        groups.reverse();
        groups.join(&self.group)
    }
}

enum Notation {
    Positional(Digits),
    Scientific(Digits),
}

impl Value {
    /// A number to show the way the calculator does.
    pub fn from_decimal(value: rust_decimal::Decimal) -> Value {
        Value(Num::Exact(value))
    }

    fn notation(&self) -> (bool, Notation) {
        let digits = Digits::from_num(self.0).rounded(SIGNIFICANT);
        let negative = digits.negative && !digits.is_zero();
        if !digits.is_zero() && !(-9..15).contains(&digits.exponent) {
            return (negative, Notation::Scientific(digits.rounded(SCIENTIFIC_SIGNIFICANT)));
        }
        (negative, Notation::Positional(digits))
    }

    /// For the screen: regional separators, grouping, `−`, `1.2345 × 10²⁰`.
    pub fn display(&self, format: &NumberFormat) -> String {
        let (negative, notation) = self.notation();
        let sign = if negative { "\u{2212}" } else { "" };
        match notation {
            Notation::Positional(d) => {
                let (integer, fraction) = d.positional();
                join(sign, &format.grouped(&integer), &format.decimal, &fraction)
            }
            Notation::Scientific(d) => {
                let mantissa = mantissa(&d, &format.decimal);
                format!("{sign}{mantissa} \u{00d7} 10{}", superscript(d.exponent))
            }
        }
    }

    /// For the clipboard: regional decimal point, no grouping, `-`, `1.2345E+20`.
    pub fn copy_text(&self, format: &NumberFormat) -> String {
        let (negative, notation) = self.notation();
        let sign = if negative { "-" } else { "" };
        match notation {
            Notation::Positional(d) => {
                let (integer, fraction) = d.positional();
                join(sign, &integer, &format.decimal, &fraction)
            }
            Notation::Scientific(d) => {
                let e = d.exponent;
                format!("{sign}{}E{}{}", mantissa(&d, &format.decimal), if e < 0 { "-" } else { "+" }, e.abs())
            }
        }
    }

    /// For inserting into an expression: text the calculator reads back.
    pub fn expression_text(&self, format: &NumberFormat) -> String {
        let point = format.input_decimal();
        let (negative, notation) = self.notation();
        let sign = if negative { "-" } else { "" };
        match notation {
            Notation::Positional(d) => {
                let (integer, fraction) = d.positional();
                join(sign, &integer, point, &fraction)
            }
            Notation::Scientific(d) => format!("{sign}{}\u{00d7}10^{}", mantissa(&d, point), d.exponent),
        }
    }
}

fn join(sign: &str, integer: &str, point: &str, fraction: &str) -> String {
    if fraction.is_empty() { format!("{sign}{integer}") } else { format!("{sign}{integer}{point}{fraction}") }
}

fn mantissa(d: &Digits, point: &str) -> String {
    let mut text = String::new();
    for (i, digit) in d.digits.iter().enumerate() {
        if i == 1 {
            text.push_str(point);
        }
        text.push(char::from(b'0' + digit));
    }
    text
}

fn superscript(n: i32) -> String {
    const DIGITS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    let mut text: String = n.unsigned_abs().to_string().bytes().map(|b| DIGITS[usize::from(b - b'0')]).collect();
    if n < 0 {
        text.insert(0, '⁻');
    }
    text
}

#[cfg(test)]
mod tests;
