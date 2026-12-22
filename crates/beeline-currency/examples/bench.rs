//! Per-keystroke cost of the currency check: every prefix of typical queries is
//! parsed, converted and formatted. `cargo run --release -p beeline-currency --example bench`

use std::time::Instant;

use beeline_calc::NumberFormat;
use beeline_currency::{Rates, by_code, convert, parse};

const API: &str = r#"{"amount":1.0,"base":"EUR","date":"2026-12-21","rates":{"AUD":1.6517,"BRL":6.0768,"CAD":1.5431,"CHF":0.9277,"CNY":7.1782,"CZK":24.491,"DKK":7.4757,"GBP":0.83743,"HKD":8.384,"HUF":365.4,"IDR":19679.73,"ILS":3.5601,"INR":98.906,"ISK":136.3,"JPY":173.05,"KRW":1427.52,"MXN":21.3899,"MYR":4.483,"NOK":10.6535,"NZD":1.9953,"PHP":68.824,"PLN":4.4253,"RON":5.3488,"SEK":11.2465,"SGD":1.3934,"THB":36.586,"TRY":55.0748,"USD":1.0707,"ZAR":18.9817}}"#;

fn main() {
    let Ok(rates) = Rates::from_api_json(API.as_bytes()) else { return };
    let Some(home) = by_code("EUR") else { return };
    let format = NumberFormat::from_windows(",", ".", "3;0");
    let queries = [
        "10 czk to usd", "1250,50 eur in jpy", "$25", "£5 in Kč", "100000 idr to chf", "notepad", "visual studio code",
        "25*(8+2)", "15,5 € in zł", "10 usd",
    ];
    let prefixes: Vec<String> =
        queries.iter().flat_map(|q| (1..=q.chars().count()).map(|n| q.chars().take(n).collect())).collect();
    let (mut total, mut worst, mut runs) = (0f64, 0f64, 0u32);
    for _ in 0..200 {
        for prefix in &prefixes {
            let start = Instant::now();
            if let Some(conversion) = parse(prefix).and_then(|q| convert(&q, &rates, home)) {
                std::hint::black_box((conversion.answer(&format), conversion.rate_line(&format)));
            }
            let micros = start.elapsed().as_secs_f64() * 1e6;
            total += micros;
            worst = worst.max(micros);
            runs += 1;
        }
    }
    println!("{} prefixes × 200: {:.1} µs average, {:.1} µs worst", prefixes.len(), total / f64::from(runs), worst);
}
