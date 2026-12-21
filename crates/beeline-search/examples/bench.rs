//! Search time per keystroke over ~2,000 items (spec target: < 2 ms).
//! Run with `cargo run --release -p beeline-search --example bench`.

use std::time::Instant;

use beeline_search::{History, Index, Item, Kind};

fn main() {
    let words = ["Studio", "Manager", "Tools", "Editor", "Player", "Microsoft", "Settings", "Terminal", "Viewer"];
    let items = (0..2000)
        .map(|i| Item {
            id: format!("app:{i}"),
            name: format!("{} {} {i}", words[i % words.len()], words[(i / 7) % words.len()]),
            keywords: if i % 10 == 0 { vec!["display brightness".to_owned()] } else { Vec::new() },
            kind: if i % 10 == 0 { Kind::Setting } else { Kind::App },
        })
        .collect();
    let index = Index::new(items);
    let mut history = History::default();
    for i in 0..200 {
        history.record("st", &format!("app:{i}"), 1_800_000_000);
    }
    let queries = ["t", "te", "ter", "term", "termi", "studio ed", "msset", "termnal", "xyzzy", "brigh"];
    let mut worst = 0.0f64;
    let mut total = 0.0f64;
    let mut times = Vec::new();
    let rounds = 200;
    for _ in 0..rounds {
        for query in queries {
            let started = Instant::now();
            let found = index.search(query, &history, 1_800_000_000, 6);
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            std::hint::black_box(found);
            worst = worst.max(ms);
            times.push(ms);
            total += ms;
        }
    }
    times.sort_by(f64::total_cmp);
    let p99 = times[times.len() * 99 / 100];
    let average = total / f64::from(rounds * queries.len() as u32);
    println!("{} items: average {average:.3} ms, worst {worst:.3} ms per query, 99th percentile {p99:.3} ms", index.len());
}
