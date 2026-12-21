//! Time per keystroke: evaluating and formatting what the user typed so far.
//! Run with `cargo run --release -p beeline-calc --example bench`.

use std::time::Instant;

use beeline_calc::{NumberFormat, evaluate};

fn main() {
    let format = NumberFormat::from_windows(",", ".", "3;0");
    let expressions = [
        "25 * (8 + 2)",
        "200 + 10%",
        "50% of 80",
        "sqrt(2)^2 + sin(30) * cos(60) / tan(45)",
        "2^100",
        "1/3 + 2/3 - 0.1 + 0.2",
        "((((1+2)*(3+4))^2 - 5%) / (6-7)) * 2pi",
        "123456789012345678901234567890 * 98765432109876543210",
        "terminal",
        "1/0",
    ];
    // Every prefix, as typed one key at a time, plus a long expression near the input limit.
    let long = "1+2*3-4/5".repeat(28);
    let mut inputs: Vec<&str> = Vec::new();
    for e in expressions.iter().copied().chain([long.as_str()]) {
        for (i, _) in e.char_indices().skip(1) {
            inputs.push(&e[..i]);
        }
        inputs.push(e);
    }
    let rounds = 200;
    let mut worst = 0f64;
    let started = Instant::now();
    for _ in 0..rounds {
        for input in &inputs {
            let t = Instant::now();
            if let Some(Ok(value)) = evaluate(input) {
                std::hint::black_box(value.display(&format));
            }
            worst = worst.max(t.elapsed().as_secs_f64());
        }
    }
    let average = started.elapsed().as_secs_f64() / (rounds * inputs.len()) as f64;
    println!(
        "{} inputs x {rounds}: average {:.1} µs, worst {:.1} µs per keystroke",
        inputs.len(),
        average * 1e6,
        worst * 1e6
    );
}
