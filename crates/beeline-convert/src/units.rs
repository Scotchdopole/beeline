//! Units of measurement: `10 km to mi`, `72 °F in °C`, `500 GB`.

use std::str::FromStr;

use beeline_calc::{NumberFormat, Value};
use rust_decimal::{Decimal, RoundingStrategy};

use crate::{Conversion, source_and_target};

/// Whole-number digits accepted in an amount.
const MAX_INTEGER_DIGITS: usize = 15;
const MAX_FRACTION_DIGITS: usize = 10;
/// An exact result up to this many significant digits is shown in full.
const EXACT_DIGITS: usize = 10;
/// Longer results are rounded to this many (whole-number digits always stay).
const ROUNDED_DIGITS: i32 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dimension {
    Length,
    Mass,
    Area,
    Volume,
    Speed,
    Data,
    Temperature,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Unit {
    /// As shown; typing it finds the unit again.
    pub symbol: &'static str,
    /// Plural name, lower case except for proper names.
    pub name: &'static str,
    pub dimension: Dimension,
    /// Size in the dimension's base unit, exact. Unused for temperatures.
    pub factor: &'static str,
    /// Symbol of the unit to convert to when none is typed.
    pub counterpart: &'static str,
    /// Other spellings, in the form [`normalized`] gives (lower case).
    pub aliases: &'static [&'static str],
}

macro_rules! units {
    ($($dimension:ident { $($symbol:literal, $name:literal, $factor:literal, $counterpart:literal, [$($alias:literal),*];)* })*) => {
        &[$($(Unit {
            symbol: $symbol,
            name: $name,
            dimension: Dimension::$dimension,
            factor: $factor,
            counterpart: $counterpart,
            aliases: &[$($alias),*],
        },)*)*]
    };
}

pub const UNITS: &[Unit] = units! {
    // Base: meter.
    Length {
        "nm", "nanometers", "0.000000001", "µm", ["nanometer", "nanometre", "nanometres"];
        "µm", "micrometers", "0.000001", "mm", ["micron", "microns", "micrometer", "micrometre", "micrometres"];
        "mm", "millimeters", "0.001", "in", ["millimeter", "millimetre", "millimetres"];
        "cm", "centimeters", "0.01", "in", ["centimeter", "centimetre", "centimetres"];
        "dm", "decimeters", "0.1", "in", ["decimeter", "decimetre", "decimetres"];
        "m", "meters", "1", "ft", ["meter", "metre", "metres"];
        "km", "kilometers", "1000", "mi", ["kms", "kilometer", "kilometre", "kilometres"];
        "in", "inches", "0.0254", "cm", ["inch", "\"", "″"];
        "ft", "feet", "0.3048", "m", ["foot", "'", "′"];
        "yd", "yards", "0.9144", "m", ["yard", "yds"];
        "mi", "miles", "1609.344", "km", ["mile"];
        "nmi", "nautical miles", "1852", "km", ["nautical mile"];
    }
    // Base: gram.
    Mass {
        "µg", "micrograms", "0.000001", "mg", ["mcg", "microgram"];
        "mg", "milligrams", "0.001", "g", ["milligram"];
        "g", "grams", "1", "oz", ["gram", "gr"];
        "dkg", "decagrams", "10", "oz", ["dag", "deka", "decagram"];
        "kg", "kilograms", "1000", "lb", ["kgs", "kilo", "kilos", "kilogram"];
        "t", "metric tons", "1000000", "lb", ["ton", "tons", "tonne", "tonnes", "metric ton"];
        "oz", "ounces", "28.349523125", "g", ["ounce"];
        "lb", "pounds", "453.59237", "kg", ["lbs", "pound"];
        "st", "stone", "6350.29318", "kg", ["stones"];
        "US ton", "US tons", "907184.74", "t", ["short ton", "short tons"];
        "long ton", "long tons", "1016046.9088", "t", ["uk ton", "uk tons", "imperial ton", "imperial tons"];
    }
    // Base: square meter.
    Area {
        "mm²", "square millimeters", "0.000001", "in²", ["sq mm", "square mm", "square millimeter", "square millimetre", "square millimetres"];
        "cm²", "square centimeters", "0.0001", "in²", ["sq cm", "square cm", "square centimeter", "square centimetre", "square centimetres"];
        "m²", "square meters", "1", "ft²", ["sq m", "sqm", "square m", "square meter", "square metre", "square metres"];
        "km²", "square kilometers", "1000000", "mi²", ["sq km", "square km", "square kilometer", "square kilometre", "square kilometres"];
        "ha", "hectares", "10000", "acre", ["hectare"];
        "in²", "square inches", "0.00064516", "cm²", ["sq in", "square in", "square inch"];
        "ft²", "square feet", "0.09290304", "m²", ["sq ft", "sqft", "square ft", "square foot"];
        "yd²", "square yards", "0.83612736", "m²", ["sq yd", "square yd", "square yard"];
        "acre", "acres", "4046.8564224", "ha", ["ac"];
        "mi²", "square miles", "2589988.110336", "km²", ["sq mi", "square mi", "square mile"];
    }
    // Base: liter.
    Volume {
        "ml", "milliliters", "0.001", "fl oz", ["milliliter", "millilitre", "millilitres", "cc"];
        "cl", "centiliters", "0.01", "fl oz", ["centiliter", "centilitre", "centilitres"];
        "dl", "deciliters", "0.1", "cup", ["deciliter", "decilitre", "decilitres"];
        "l", "liters", "1", "gal", ["liter", "litre", "litres"];
        "hl", "hectoliters", "100", "gal", ["hectoliter", "hectolitre", "hectolitres"];
        "cm³", "cubic centimeters", "0.001", "in³", ["cubic cm", "cubic centimeter", "cubic centimetre", "cubic centimetres"];
        "m³", "cubic meters", "1000", "ft³", ["cubic m", "cubic meter", "cubic metre", "cubic metres"];
        "tsp", "US teaspoons", "0.00492892159375", "ml", ["teaspoon", "teaspoons"];
        "tbsp", "US tablespoons", "0.01478676478125", "ml", ["tablespoon", "tablespoons"];
        "fl oz", "US fluid ounces", "0.0295735295625", "ml", ["floz", "fluid ounce", "fluid ounces"];
        "cup", "US cups", "0.2365882365", "ml", ["cups"];
        "pt", "US pints", "0.473176473", "l", ["pint", "pints"];
        "qt", "US quarts", "0.946352946", "l", ["quart", "quarts"];
        "gal", "US gallons", "3.785411784", "l", ["gallon", "gallons", "us gal", "us gallon"];
        "imp fl oz", "imperial fluid ounces", "0.0284130625", "ml", ["uk fl oz", "imperial fl oz"];
        "imp pt", "imperial pints", "0.56826125", "l", ["uk pt", "uk pint", "uk pints", "imperial pint"];
        "imp gal", "imperial gallons", "4.54609", "l", ["uk gal", "uk gallon", "uk gallons", "imperial gallon"];
        "in³", "cubic inches", "0.016387064", "cm³", ["cu in", "cubic in", "cubic inch"];
        "ft³", "cubic feet", "28.316846592", "m³", ["cu ft", "cubic ft", "cubic foot"];
    }
    // Base: kilometer per hour.
    Speed {
        "km/h", "kilometers per hour", "1", "mph", ["kmh", "kph", "kmph", "km per hour", "kilometres per hour"];
        "m/s", "meters per second", "3.6", "km/h", ["mps", "metres per second"];
        "mph", "miles per hour", "1.609344", "km/h", ["mi/h"];
        "ft/s", "feet per second", "1.09728", "m/s", ["fps"];
        "kn", "knots", "1.852", "km/h", ["kt", "kts", "knot"];
    }
    // Base: bit. kB, MB … count in 1000, KiB, MiB … in 1024.
    Data {
        "bit", "bits", "1", "B", [];
        "kbit", "kilobits", "1000", "kB", ["kilobit"];
        "Mbit", "megabits", "1000000", "MB", ["megabit"];
        "Gbit", "gigabits", "1000000000", "GB", ["gigabit"];
        "Tbit", "terabits", "1000000000000", "TB", ["terabit"];
        "B", "bytes", "8", "bit", ["byte"];
        "kB", "kilobytes", "8000", "KiB", ["kilobyte"];
        "MB", "megabytes", "8000000", "MiB", ["megabyte"];
        "GB", "gigabytes", "8000000000", "GiB", ["gigabyte"];
        "TB", "terabytes", "8000000000000", "TiB", ["terabyte"];
        "PB", "petabytes", "8000000000000000", "PiB", ["petabyte"];
        "KiB", "kibibytes", "8192", "kB", ["kibibyte"];
        "MiB", "mebibytes", "8388608", "MB", ["mebibyte"];
        "GiB", "gibibytes", "8589934592", "GB", ["gibibyte"];
        "TiB", "tebibytes", "8796093022208", "TB", ["tebibyte"];
        "PiB", "pebibytes", "9007199254740992", "PB", ["pebibyte"];
    }
    Temperature {
        "°C", "Celsius", "", "°F", ["c", "deg c", "degrees c", "celsius", "degrees celsius"];
        "°F", "Fahrenheit", "", "°C", ["f", "deg f", "degrees f", "fahrenheit", "degrees fahrenheit"];
        "K", "kelvin", "", "°C", ["kelvins"];
    }
};

/// Written with a small b these mean bits; in any other case bytes are meant (`mb`, `MB`).
const BITS: [(&str, &str); 4] = [("Kb", "kbit"), ("Mb", "Mbit"), ("Gb", "Gbit"), ("Tb", "Tbit")];

pub fn convert(query: &str, format: &NumberFormat) -> Option<Conversion> {
    let (negative, amount_text, rest) = amount_and_rest(query)?;
    let words: Vec<&str> = rest.split_whitespace().collect();
    let (from, to) = source_and_target(&words, lookup)?;
    let to = match to {
        Some(to) => to,
        // One letter is too little to go on ("10 c" may become "10 czk"), and
        // "10 Ft" is an amount in forints.
        None if rest.trim().chars().count() < 2 || rest.trim() == "Ft" => return None,
        None => by_symbol(from.counterpart)?,
    };
    if to == from || to.dimension != from.dimension || (negative && from.dimension != Dimension::Temperature) {
        return None;
    }
    let amount = amount(amount_text)?;
    let result = Value::from_decimal(tidy(calculate(if negative { -amount } else { amount }, from, to)?));
    let line = if from.dimension == Dimension::Temperature {
        temperature_formula(from, to)?.replace('.', &format.decimal)
    } else {
        let one = Value::from_decimal(tidy(calculate(Decimal::ONE, from, to)?));
        format!("1 {} = {} {}", from.symbol, one.display(format), to.symbol)
    };
    let sign = if negative { "-" } else { "" };
    Some(Conversion {
        answer: format!("{} {}", result.display(format), to.symbol),
        copy: result.copy_text(format),
        line,
        detail: format!("{} to {}", capitalized(from.name), to.name),
        swapped: format!("{sign}{amount_text} {} to {}", to.symbol, from.symbol),
    })
}

fn by_symbol(symbol: &str) -> Option<&'static Unit> {
    UNITS.iter().find(|unit| unit.symbol == symbol)
}

/// The unit a phrase names, in any case (except `Mb` and `MB`).
pub fn lookup(phrase: &str) -> Option<&'static Unit> {
    if let Some((_, symbol)) = BITS.iter().find(|(text, _)| *text == phrase) {
        return by_symbol(symbol);
    }
    let phrase = normalized(phrase);
    UNITS.iter().find(|unit| {
        normalized(unit.symbol) == phrase || unit.name.to_lowercase() == phrase || unit.aliases.contains(&phrase.as_str())
    })
}

/// Lower case, `²` and `^2` as `2`, both kinds of µ as `u`, no full stops.
fn normalized(phrase: &str) -> String {
    let text: String = phrase
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            '²' => Some('2'),
            '³' => Some('3'),
            'µ' | 'μ' => Some('u'),
            'º' | '˚' => Some('°'),
            '^' | '.' => None,
            c => Some(c),
        })
        .collect();
    text.replace("° ", "°")
}

/// `-40 °F to °C` → (true, "40", "°F to °C").
fn amount_and_rest(query: &str) -> Option<(bool, &str, &str)> {
    let query = query.trim();
    let unsigned = query.strip_prefix(['-', '\u{2212}']).map(str::trim_start);
    let text = unsigned.unwrap_or(query);
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let mut end = digits(text);
    if end == 0 {
        return None;
    }
    // One decimal point (either kind), followed by at least one digit.
    if text[end..].starts_with(['.', ',']) {
        let fraction = digits(&text[end + 1..]);
        if fraction > 0 {
            end += 1 + fraction;
        }
    }
    Some((unsigned.is_some(), &text[..end], &text[end..]))
}

fn amount(text: &str) -> Option<Decimal> {
    let text = text.replace(',', ".");
    let (integer, fraction) = text.split_once('.').unwrap_or((&text, ""));
    if integer.len() > MAX_INTEGER_DIGITS || fraction.len() > MAX_FRACTION_DIGITS {
        return None;
    }
    Decimal::from_str(&text).ok()
}

/// `None` when the result is too large for exact arithmetic.
fn calculate(amount: Decimal, from: &Unit, to: &Unit) -> Option<Decimal> {
    if from.dimension == Dimension::Temperature {
        return temperature(amount, from.symbol, to.symbol);
    }
    let (from, to) = (Decimal::from_str(from.factor).ok()?, Decimal::from_str(to.factor).ok()?);
    // Dividing last keeps results like 3 ft = 1 yd exact.
    match amount.checked_mul(from) {
        Some(base) => base.checked_div(to),
        None => amount.checked_mul(from.checked_div(to)?),
    }
}

fn temperature(value: Decimal, from: &str, to: &str) -> Option<Decimal> {
    let (nine, five, thirty_two) = (Decimal::from(9), Decimal::from(5), Decimal::from(32));
    let zero_celsius = Decimal::new(27315, 2);
    let celsius = match from {
        "°F" => value.checked_sub(thirty_two)?.checked_mul(five)?.checked_div(nine)?,
        "K" => value.checked_sub(zero_celsius)?,
        _ => value,
    };
    match to {
        "°F" => celsius.checked_mul(nine)?.checked_div(five)?.checked_add(thirty_two),
        "K" => celsius.checked_add(zero_celsius),
        _ => Some(celsius),
    }
}

/// A rate would mislead here (1 °C is 33.8 °F, but 2 °C isn't 67.6), so the row shows the formula.
fn temperature_formula(from: &Unit, to: &Unit) -> Option<&'static str> {
    Some(match (from.symbol, to.symbol) {
        ("°C", "°F") => "°F = °C × 9/5 + 32",
        ("°F", "°C") => "°C = (°F − 32) × 5/9",
        ("°C", "K") => "K = °C + 273.15",
        ("K", "°C") => "°C = K − 273.15",
        ("°F", "K") => "K = (°F − 32) × 5/9 + 273.15",
        ("K", "°F") => "°F = (K − 273.15) × 9/5 + 32",
        _ => return None,
    })
}

/// Short exact results as they are; others rounded, keeping every whole-number digit.
fn tidy(value: Decimal) -> Decimal {
    let value = value.normalize();
    let digits = value.mantissa().unsigned_abs().to_string().len();
    if value.is_zero() || digits <= EXACT_DIGITS {
        return value;
    }
    // Position of the first significant digit: 0 for 1–9, -1 for 0.1–0.9.
    let exponent = digits as i32 - 1 - value.scale() as i32;
    let places = (ROUNDED_DIGITS - 1 - exponent).max(0) as u32;
    value.round_dp_with_strategy(places, RoundingStrategy::MidpointAwayFromZero).normalize()
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}
