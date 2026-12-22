use std::str::FromStr;

use beeline_calc::NumberFormat;
use rust_decimal::Decimal;

use super::*;

/// The API's answer for 21 Dec 2026 (a subset).
const API: &str = r#"{"amount":1.0,"base":"EUR","date":"2026-12-21","rates":{"CZK":24.491,"GBP":0.83743,"IDR":19679.73,"JPY":173.05,"PLN":4.4253,"USD":1.0707}}"#;

fn rates() -> Rates {
    match Rates::from_api_json(API.as_bytes()) {
        Ok(rates) => rates,
        Err(error) => panic!("{error:?}"),
    }
}

fn eur() -> &'static Currency {
    by_code("EUR").unwrap_or(&CURRENCIES[0])
}

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap_or_default()
}

/// Query text → (amount, from, to).
fn read(input: &str) -> Option<(String, &'static str, Option<&'static str>)> {
    parse(input).map(|q| (q.amount.to_string(), q.from.code, q.to.map(|c| c.code)))
}

fn regional() -> NumberFormat {
    NumberFormat::from_windows(",", ".", "3;0")
}

fn answer(input: &str, format: &NumberFormat) -> Option<String> {
    let query = parse(input)?;
    convert(&query, &rates(), eur()).map(|c| c.answer(format))
}

#[test]
fn reads_every_spec_query_form() {
    assert_eq!(read("10 CZK to USD"), Some(("10".into(), "CZK", Some("USD"))));
    assert_eq!(read("10 czk in usd"), Some(("10".into(), "CZK", Some("USD"))));
    assert_eq!(read("10czk usd"), Some(("10".into(), "CZK", Some("USD"))));
    assert_eq!(read("10 € to $"), Some(("10".into(), "EUR", Some("USD"))));
    assert_eq!(read("£5 in Kč"), Some(("5".into(), "GBP", Some("CZK"))));
    assert_eq!(read("10 USD"), Some(("10".into(), "USD", None)));
}

#[test]
fn reads_symbols_and_decimals() {
    assert_eq!(read("$10"), Some(("10".into(), "USD", None)));
    assert_eq!(read("10$"), Some(("10".into(), "USD", None)));
    assert_eq!(read("R$ 20 to eur"), Some(("20".into(), "BRL", Some("EUR"))));
    assert_eq!(read("5 zł in kč"), Some(("5".into(), "PLN", Some("CZK"))));
    assert_eq!(read("10,5 czk"), Some(("10.5".into(), "CZK", None)));
    assert_eq!(read("10.5 czk"), Some(("10.5".into(), "CZK", None)));
    assert_eq!(read("  7  GBP   TO   usd  "), Some(("7".into(), "GBP", Some("USD"))));
}

#[test]
fn leaves_everything_else_to_the_search() {
    for input in [
        "", "czk", "10", "10 to usd", "10 czk to", "10 czk to usd to eur", "10 abc to usd", "10 kr", "$10 eur",
        "10 czk usd eur", "10 czk 5", "notepad", "10 + 5", "25*(8+2)", "10 cups", "10 czk -> usd", "-10 czk",
        "10..5 czk", "1,5,5 czk",
    ] {
        assert_eq!(read(input), None, "{input}");
    }
    assert_eq!(read(&format!("{} czk", "9".repeat(16))), None);
    assert_eq!(read(&format!("{} czk", "9".repeat(15))).map(|q| q.1), Some("CZK"));
    assert_eq!(read(&format!("10 czk{}", " ".repeat(80))), None);
}

#[test]
fn converts_exactly_through_the_euro() {
    let rates = rates();
    let query = parse("10 czk to usd").map(|q| convert(&q, &rates, eur()));
    let Some(Some(conversion)) = query else { panic!("no conversion") };
    // 10 × 1.0707 / 24.491
    assert_eq!(conversion.result.round_dp(12), dec("0.437181005267"));
    assert_eq!(conversion.rate.round_dp(12), dec("0.043718100527"));
    let Some(Some(back)) = parse("1 usd").map(|q| convert(&q, &rates, eur())) else { panic!("no conversion") };
    assert_eq!(back.to.code, "EUR");
    assert_eq!(back.result.round_dp(10), dec("0.9339684319"));
}

#[test]
fn shows_answers_in_the_regional_format() {
    let format = regional();
    assert_eq!(answer("10 czk to usd", &format).as_deref(), Some("0,44 USD"));
    assert_eq!(answer("100000 eur to czk", &format).as_deref(), Some("2.449.100,00 CZK"));
    assert_eq!(answer("10 eur to jpy", &format).as_deref(), Some("1.731 JPY"));
    assert_eq!(answer("1 jpy to idr", &format).as_deref(), Some("113,72 IDR"));
    // Too small for two decimals: two significant digits instead of 0,00.
    assert_eq!(answer("0,001 czk to usd", &format).as_deref(), Some("0,000044 USD"));
    assert_eq!(answer("10 usd", &NumberFormat::default()).as_deref(), Some("9.34 EUR"));
}

#[test]
fn copies_plain_numbers_and_writes_the_rate_line() {
    let format = regional();
    let conversion = |input: &str| parse(input).and_then(|q| convert(&q, &rates(), eur()));
    let Some(big) = conversion("100000 eur to czk") else { panic!("no conversion") };
    assert_eq!(big.copy_text(&format), "2449100,00");
    assert_eq!(big.rate_line(&format), "1 EUR = 24,49 CZK");
    let Some(small) = conversion("1 czk to usd") else { panic!("no conversion") };
    assert_eq!(small.rate_line(&format), "1 CZK = 0,04372 USD");
    let Some(idr) = conversion("1 eur to idr") else { panic!("no conversion") };
    assert_eq!(idr.rate_line(&format), "1 EUR = 19.680 IDR");
}

#[test]
fn no_conversion_to_the_same_currency_or_without_a_rate() {
    let rates = rates();
    for input in ["10 eur", "10 eur to eur", "10 czk to czk", "10 chf to usd"] {
        let query = parse(input);
        assert!(query.is_some(), "{input}");
        assert_eq!(query.and_then(|q| convert(&q, &rates, eur())), None, "{input}");
    }
}

#[test]
fn swaps_the_direction() {
    let Some(query) = parse("10 czk to usd") else { panic!("no query") };
    assert_eq!(query.swapped_text(by_code("USD").unwrap_or(eur())), "10 USD to CZK");
    let Some(query) = parse("2,5 usd") else { panic!("no query") };
    assert_eq!(query.swapped_text(eur()), "2,5 EUR to USD");
}

#[test]
fn reads_and_checks_the_api_answer() {
    let rates = rates();
    assert_eq!(rates.date(), RateDate { year: 2026, month: 12, day: 21 });
    assert_eq!(rates.date().to_string(), "21 Dec 2026");
    assert_eq!(rates.per_euro("CZK"), Some(dec("24.491")));
    assert_eq!(rates.per_euro("EUR"), Some(Decimal::ONE));
    // Unknown currencies are skipped; tiny rates in exponent form read exactly.
    let extra = r#"{"base":"EUR","date":"2026-12-21","rates":{"XYZ":2.0,"USD":1e-5}}"#;
    assert_eq!(Rates::from_api_json(extra.as_bytes()).map(|r| r.per_euro("USD")), Ok(Some(dec("0.00001"))));

    let bad = [
        ("not json", RatesError::Malformed),
        (r#"{"base":"USD","date":"2026-12-21","rates":{"CZK":22.8}}"#, RatesError::NotEuroBase),
        (r#"{"base":"EUR","date":"21.12.2026","rates":{"CZK":22.8}}"#, RatesError::Malformed),
        (r#"{"base":"EUR","date":"2026-13-01","rates":{"CZK":22.8}}"#, RatesError::Malformed),
        (r#"{"base":"EUR","date":"2026-12-21","rates":{}}"#, RatesError::BadRate),
        (r#"{"base":"EUR","date":"2026-12-21","rates":{"CZK":0}}"#, RatesError::BadRate),
        (r#"{"base":"EUR","date":"2026-12-21","rates":{"CZK":-1.5}}"#, RatesError::BadRate),
        (r#"{"base":"EUR","date":"2026-12-21","rates":{"CZK":5e12}}"#, RatesError::BadRate),
        (r#"{"base":"EUR","date":"2026-12-21","rates":{"CZK":"24"}}"#, RatesError::Malformed),
    ];
    for (json, error) in bad {
        assert_eq!(Rates::from_api_json(json.as_bytes()).map(|_| ()), Err(error), "{json}");
    }
}

#[test]
fn cache_file_reads_back_exactly() {
    let rates = rates();
    let text = rates.to_cache_json(1_798_000_000);
    assert_eq!(Rates::from_cache_json(text.as_bytes()), Ok((rates, 1_798_000_000)));
    assert_eq!(Rates::from_cache_json(b"{}").map(|_| ()), Err(RatesError::Malformed));
}

#[test]
fn random_input_never_panics() {
    // A small deterministic generator: no extra dependency for fuzzing.
    let alphabet: Vec<char> = "0123456789 .,czkusdeurto$€£¥kčr$-+*()x".chars().collect();
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let rates = rates();
    let mut converted = 0;
    for _ in 0..50_000 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let len = (seed % 24) as usize;
        let text: String = (0..len)
            .map(|i| alphabet[((seed >> (i % 8 * 8)) as usize + i * 31) % alphabet.len()])
            .collect();
        if let Some(conversion) = parse(&text).and_then(|q| convert(&q, &rates, eur())) {
            converted += 1;
            let _ = (conversion.answer(&regional()), conversion.rate_line(&regional()));
        }
    }
    assert!(converted > 0);
}
