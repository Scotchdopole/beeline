use super::*;

fn show(input: &str) -> String {
    match evaluate(input) {
        Some(Ok(v)) => v.display(&NumberFormat::default()),
        Some(Err(e)) => format!("{e:?}"),
        None => "none".into(),
    }
}

#[test]
fn spec_examples() {
    let cases = [
        ("0.1 + 0.2", "0.3"),
        ("200 + 10%", "220"),
        ("200 - 10%", "180"),
        ("200 − 10%", "180"),
        ("50% of 80", "40"),
        ("10%", "0.1"),
        ("200 * 10%", "20"),
        ("2(3+4)", "14"),
        ("2pi", "6.28318530717959"),
        ("(1+2)(3+4)", "21"),
        ("(1+2)3", "9"),
        ("25 * (8 + 2)", "250"),
        ("25 × (8 + 2) ÷ 5", "50"),
        ("1,5 + 1,5", "3"),
        (".5 + 1.", "1.5"),
        ("10 / 4", "2.5"),
        ("1/3", "0.333333333333333"),
        ("2/3", "0.666666666666667"),
        ("-2^2", "−4"),
        ("2^3^2", "512"),
        ("2^-1", "0.5"),
        ("2^10", "1,024"),
        ("PI * 2", "6.28318530717959"),
    ];
    for (input, expected) in cases {
        assert_eq!(show(input), expected, "{input}");
    }
}

#[test]
fn functions_in_degrees() {
    let cases = [
        ("sqrt(144)", "12"),
        ("sqrt(2)", "1.4142135623731"),
        ("sqrt(2)^2", "2"),
        ("sin(30)", "0.5"),
        ("sin(30) - 0.5", "0"),
        ("cos(60)", "0.5"),
        ("cos(90)", "0"),
        ("sin(-90)", "−1"),
        ("sin(450)", "1"),
        ("tan(45)", "1"),
        ("tan(180)", "0"),
        ("log(1000)", "3"),
        ("ln(e)", "1"),
        ("abs(-5)", "5"),
        ("round(2.5)", "3"),
        ("round(-2.5)", "−3"),
        ("round(2.4)", "2"),
    ];
    for (input, expected) in cases {
        assert_eq!(show(input), expected, "{input}");
    }
}

#[test]
fn errors_are_reported_not_crashed() {
    let cases = [
        ("1/0", CalcError::DivideByZero),
        ("0/0", CalcError::DivideByZero),
        ("5 / (2 - 2)", CalcError::DivideByZero),
        ("0^-1", CalcError::DivideByZero),
        ("sqrt(-1)", CalcError::NoRealResult),
        ("ln(0)", CalcError::NoRealResult),
        ("log(-5)", CalcError::NoRealResult),
        ("(-8)^0.5", CalcError::NoRealResult),
        ("tan(90)", CalcError::Undefined),
        ("tan(-270)", CalcError::Undefined),
        ("10^400", CalcError::TooLarge),
        ("9^9^9", CalcError::TooLarge),
    ];
    for (input, expected) in cases {
        assert!(matches!(evaluate(input), Some(Err(e)) if e == expected), "{input}");
    }
}

#[test]
fn large_and_small_numbers() {
    let cases = [
        ("123456789012345 * 1", "123,456,789,012,345"),
        ("123456789012345 * 10", "1.23456789 × 10¹⁵"),
        ("2^100", "1.2676506 × 10³⁰"),
        ("0.5^100", "7.888609052 × 10⁻³¹"),
        ("0.000000001 * 1", "0.000000001"),
        ("0.000000001 / 10", "1 × 10⁻¹⁰"),
        ("-0 * 5", "0"),
        ("99999999999999999 * 1", "1 × 10¹⁷"),
    ];
    for (input, expected) in cases {
        assert_eq!(show(input), expected, "{input}");
    }
}

#[test]
fn regional_formats() {
    let czech = NumberFormat::from_windows(",", "\u{a0}", "3;0");
    let indian = NumberFormat::from_windows(".", ",", "3;2;0");
    let none = NumberFormat::from_windows(".", "", "");
    let Some(Ok(v)) = evaluate("1234567 + 0.5") else { panic!("no value") };
    assert_eq!(v.display(&czech), "1\u{a0}234\u{a0}567,5");
    assert_eq!(v.display(&indian), "12,34,567.5");
    assert_eq!(v.display(&none), "1234567.5");
    assert_eq!(v.copy_text(&czech), "1234567,5");
    assert_eq!(v.expression_text(&czech), "1234567,5");
    let Some(Ok(neg)) = evaluate("0 - 2^100") else { panic!("no value") };
    assert_eq!(neg.copy_text(&czech), "-1,2676506E+30");
}

#[test]
fn inserted_results_read_back() {
    let format = NumberFormat::default();
    for input in ["1/3", "2^100", "0.5^100", "-7.25 * 2", "123456789 * 9"] {
        let Some(Ok(v)) = evaluate(input) else { panic!("{input}") };
        let again = format!("{} * 1", v.expression_text(&format));
        let Some(Ok(w)) = evaluate(&again) else { panic!("{again}") };
        assert_eq!(v.display(&format), w.display(&format), "{input}");
    }
}

/// Random text, including deep nesting and every token, never panics.
#[test]
fn random_input_never_panics() {
    const PIECES: [&str; 32] = [
        "0", "1", "9", "5", ".", ",", "+", "-", "−", "*", "×", "/", "÷", "^", "%", "(", ")", " ", "pi", "e",
        "sqrt(", "sin(", "tan(", "ln(", "round(", "of", "x", "é", "99999999999999999999999999999", "0.0000001",
        "((((((((", "))))",
    ];
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize
    };
    let format = NumberFormat::default();
    for _ in 0..50_000 {
        let len = next() % 24;
        let text: String = (0..len).map(|_| PIECES[next() % PIECES.len()]).collect();
        if let Some(Ok(v)) = evaluate(&text) {
            let _ = (v.display(&format), v.copy_text(&format), v.expression_text(&format));
        }
    }
    let deep = format!("{}1{}", "(".repeat(5000), ")".repeat(5000));
    assert!(evaluate(&deep).is_none());
    assert!(evaluate(&"-".repeat(200)).is_none());
}

#[test]
fn lone_numbers_count_only_in_the_calculator_view() {
    assert!(evaluate("42").is_none());
    assert!(evaluate("pi").is_none());
    let Some(Ok(v)) = evaluate_any("42,5") else { panic!("no value") };
    assert_eq!(v.display(&NumberFormat::default()), "42.5");
    assert!(matches!(evaluate_any("pi"), Some(Ok(_))));
    assert!(evaluate_any("").is_none());
    assert!(evaluate_any("2+").is_none());
}
