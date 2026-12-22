use beeline_calc::NumberFormat;

use super::*;
use crate::units::{Dimension, UNITS, lookup};

fn plain() -> NumberFormat {
    NumberFormat { decimal: ".".into(), group: String::new(), group_sizes: Vec::new() }
}

/// Tuesday 22 December 2026, 12:00 UTC, in minutes since 1970.
const WINTER: i64 = 29_965_680;
/// Half a year earlier: 22 June 2026, 12:00 UTC.
const SUMMER: i64 = WINTER - 183 * 24 * 60;

/// Prague here, with summer time; the others as they are in December.
fn offset(zone: Option<&str>, utc: i64) -> Option<i64> {
    let summer = i64::from(utc < WINTER - 60 * 24 * 60) * 60;
    Some(match zone {
        None | Some("Central Europe Standard Time") => 60 + summer,
        Some("GMT Standard Time") => summer,
        Some("Eastern Standard Time") => -300 + summer,
        Some("Pacific Standard Time") => -480 + summer,
        Some("Tokyo Standard Time") => 540,
        Some("India Standard Time") => 330,
        _ => return None,
    })
}

fn at(now: i64, query: &str) -> Option<Conversion> {
    convert(query, &plain(), Some(&Clock { now, twelve_hour: false, offset: &offset }))
}

fn answer(query: &str) -> Option<String> {
    at(WINTER, query).map(|c| c.answer)
}

#[track_caller]
fn check(cases: &[(&str, &str)]) {
    for (query, expected) in cases {
        assert_eq!(answer(query).as_deref(), Some(*expected), "{query}");
    }
}

#[test]
fn units_of_every_kind() {
    check(&[
        ("10 km to mi", "6.213712 mi"),
        ("10km mi", "6.213712 mi"),
        ("10 mi in km", "16.09344 km"),
        ("6 ft to m", "1.8288 m"),
        ("3 ft to yd", "1 yd"),
        ("10 in cm", "25.4 cm"),
        ("10 in in cm", "25.4 cm"),
        ("5 ft in in", "60 in"),
        ("2,5 m to cm", "250 cm"),
        ("1 lb to kg", "0.45359237 kg"),
        ("70 kilograms to pounds", "154.3236 lb"),
        ("20 dkg to g", "200 g"),
        ("1 t to kg", "1000 kg"),
        ("1 acre to m2", "4046.856 m²"),
        ("50 m^2 to sq ft", "538.1955 ft²"),
        ("2 ha to square meters", "20000 m²"),
        ("1 gal to l", "3.785411784 l"),
        ("1 imperial gallon to l", "4.54609 l"),
        ("8 fl. oz. to ml", "236.5882365 ml"),
        ("2 cups to ml", "473.176473 ml"),
        ("100 km/h to mph", "62.13712 mph"),
        ("100 kmh in m/s", "27.77778 m/s"),
        ("20 knots to km/h", "37.04 km/h"),
        ("1 GB to MB", "1000 MB"),
        ("1 gb to mb", "1000 MB"),
        ("1 GiB to MiB", "1024 MiB"),
        ("500 GB to GiB", "465.6613 GiB"),
        ("100 Mb to MB", "12.5 MB"),
        ("100 mb to Mbit", "800 Mbit"),
        ("2048 kb to mb", "2.048 MB"),
        ("100 °F to °C", "37.77778 °C"),
        ("20 c to f", "68 °F"),
        ("-40 f to c", "\u{2212}40 °C"),
        ("0 celsius to kelvin", "273.15 K"),
        ("300 K to C", "26.85 °C"),
        ("0 km to mi", "0 mi"),
    ]);
}

#[test]
fn without_a_target_the_other_system() {
    check(&[
        ("10 km", "6.213712 mi"),
        ("6 ft", "1.8288 m"),
        ("150 lbs", "68.0388555 kg"),
        ("20 °C", "68 °F"),
        ("500 GB", "465.6613 GiB"),
        ("60 mph", "96.56064 km/h"),
    ]);
}

#[test]
fn whole_digits_always_stay() {
    check(&[
        ("8 TB to B", "8000000000000 B"),
        ("12345678 m to ft", "40504193 ft"),
        ("1234567.5 g to kg", "1234.5675 kg"),
    ]);
}

#[test]
fn not_a_conversion() {
    for query in [
        "", "km", "10", "10 km to kg", "10 km to km", "-5 km to mi", "10 c", "10 m", "10 Ft", "10 czk to usd", "7zip",
        "3d viewer", "10 km to", "10 km to mi please", "9999999999999999 km to mi", "time", "time machine", "now",
        "calendar", "15:00", "25:00 london", "3 london to tokyo", "13pm london", "paint", "to hex", "face", "12 to dec",
        "10 utc+15",
    ] {
        assert_eq!(answer(query), None, "{query}");
    }
}

#[test]
fn unit_rows() {
    let shown = |query: &str| at(WINTER, query).map(|c| (c.line, c.detail, c.copy, c.swapped));
    let row = |a: &str, b: &str, c: &str, d: &str| Some((a.to_owned(), b.to_owned(), c.to_owned(), d.to_owned()));
    assert_eq!(shown("10 km"), row("1 km = 0.6213712 mi", "Kilometers to miles", "6.213712", "10 mi to km"));
    assert_eq!(
        shown("-10 c to f"),
        row("°F = °C × 9/5 + 32", "Celsius to Fahrenheit", "14", "-10 °F to °C")
    );
    let czech = NumberFormat::from_windows(",", " ", "3;0");
    let conversion = convert("12345,5 m to km", &czech, None);
    assert_eq!(conversion.map(|c| (c.answer, c.copy)), Some(("12,3455 km".into(), "12,3455".into())));
    let conversion = convert("0 c to k", &czech, None);
    assert_eq!(conversion.map(|c| c.line), Some("K = °C + 273,15".into()));
}

#[test]
fn unit_table_is_consistent() {
    let mut seen = std::collections::HashMap::new();
    for unit in UNITS {
        // What the panel shows and Swap writes must be understood again.
        assert_eq!(lookup(unit.symbol), Some(unit), "{}", unit.symbol);
        assert_eq!(lookup(unit.name), Some(unit), "{}", unit.name);
        for alias in unit.aliases {
            assert_eq!(lookup(alias), Some(unit), "{alias}");
            assert_eq!(seen.insert(*alias, unit.symbol), None, "{alias} twice");
        }
        let counterpart = UNITS.iter().find(|other| other.symbol == unit.counterpart);
        assert!(counterpart.is_some_and(|c| c.dimension == unit.dimension && c != unit), "{}", unit.symbol);
        if unit.dimension != Dimension::Temperature {
            let query = format!("1 {} to {}", unit.symbol, unit.counterpart);
            assert!(answer(&query).is_some(), "{query}");
        }
    }
}

#[test]
fn number_systems() {
    check(&[
        ("255 to hex", "FF"),
        ("255 in binary", "1111 1111"),
        ("10 to bin", "1010"),
        ("0xff", "255"),
        ("0xFF to bin", "1111 1111"),
        ("0b1010", "10"),
        ("0o17 to dec", "15"),
        ("ff hex", "255"),
        ("ff to decimal", "255"),
        ("1010 to decimal", "10"),
        ("1010 binary to hex", "A"),
        ("777 octal to decimal", "511"),
        ("100 to base 7", "202"),
        ("zz base 36 to decimal", "1295"),
        ("2026 to roman", "MMXXVI"),
        ("mmxxvi roman", "2026"),
        ("0 to hex", "0"),
        ("18446744073709551615 to hex", "FFFFFFFFFFFFFFFF"),
    ]);
    for query in ["12 binary to dec", "18446744073709551616 to hex", "4000 to roman", "iiii roman", "10 to base 40", "10 dec"]
    {
        assert_eq!(answer(query), None, "{query}");
    }
    let shown = at(WINTER, "255 to bin").map(|c| (c.line, c.detail, c.copy, c.swapped));
    assert_eq!(
        shown,
        Some((
            "255 decimal = 1111 1111 binary".into(),
            "Hex FF, octal 377".into(),
            "11111111".into(),
            "11111111 binary to decimal".into()
        ))
    );
}

#[test]
fn time_zones() {
    check(&[
        ("15:00 London to Tokyo", "0:00 next day"),
        ("3pm london in tokyo", "0:00 next day"),
        ("3:30 PM new york", "21:30"),
        ("3pm EST", "21:00"),
        ("3pm in Tokyo", "23:00"),
        ("12am utc", "1:00"),
        ("12 pm utc", "13:00"),
        ("0:30 to new york", "18:30 previous day"),
        ("9:00 india", "4:30"),
        ("10:00 utc+5:30 to utc-3", "1:30"),
        ("time in tokyo", "21:00"),
        ("Tokyo time", "21:00"),
        ("now in New York", "7:00"),
    ]);
    // Zones the clock doesn't know give no answer.
    assert_eq!(answer("time in sydney"), None);
    // Summer time follows the date.
    assert_eq!(at(SUMMER, "time in tokyo").map(|c| c.answer), Some("21:00".into()));
    assert_eq!(at(SUMMER, "3pm in tokyo").map(|c| c.answer), Some("22:00".into()));
    assert_eq!(at(SUMMER, "3pm london").map(|c| c.answer), Some("16:00".into()));
    // No clock yet: not a conversion.
    assert_eq!(convert("time in tokyo", &plain(), None), None);
}

#[test]
fn time_rows() {
    let shown = |query: &str| at(WINTER, query).map(|c| (c.line, c.detail, c.swapped));
    let row = |a: &str, b: &str, c: &str| Some((a.to_owned(), b.to_owned(), c.to_owned()));
    assert_eq!(
        shown("15:00 london to tokyo"),
        row("15:00 London = 0:00 Tokyo, next day", "Tokyo is 9 hours ahead of London (UTC+9)", "15:00 Tokyo to London")
    );
    assert_eq!(
        shown("3pm london"),
        row("15:00 London = 16:00 here", "London is 1 hour behind you (UTC+0)", "15:00 to London")
    );
    assert_eq!(
        shown("time in india"),
        row("13:00 here = 17:30 Delhi", "Delhi is 4 hours 30 minutes ahead of you (UTC+5:30)", "13:00 Delhi")
    );
    assert_eq!(
        shown("time in prague"),
        row("13:00 here = 13:00 Prague", "Prague has the same time as you (UTC+1)", "13:00 Prague")
    );
    let clock = Clock { now: WINTER, twelve_hour: true, offset: &offset };
    let american = convert("15:00 london to tokyo", &plain(), Some(&clock));
    assert_eq!(
        american.map(|c| (c.answer, c.copy, c.swapped)),
        Some(("12:00 AM next day".into(), "12:00 AM".into(), "3:00 PM Tokyo to London".into()))
    );
}

#[test]
fn swapping_gives_a_conversion_again() {
    for query in [
        "10 km to mi", "10 km", "5 m² to ft²", "-3 °C to K", "100 Mbit to MB", "3 us ton to t", "1 µm to mm", "255 to hex",
        "0xff", "2026 to roman", "9 to base 3", "15:00 london to tokyo", "3pm est", "3pm in tokyo", "time in india",
        "10:00 utc-3", "3pm eastern to pacific",
    ] {
        let Some(first) = at(WINTER, query) else { panic!("{query}") };
        assert!(at(WINTER, &first.swapped).is_some(), "{query} → {}", first.swapped);
    }
}

#[test]
fn place_names_are_unique() {
    let mut seen = std::collections::HashSet::new();
    for name in times::all_names() {
        assert!(seen.insert(name.to_lowercase()), "{name} twice");
        assert!(times::shown_name(name).is_some_and(|shown| times::shown_name(&shown).as_ref() == Some(&shown)), "{name}");
    }
    assert!(zone_keys().count() > 40);
}
