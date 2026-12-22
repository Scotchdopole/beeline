//! Prints the offset (minutes ahead of UTC) of Windows' time zones at two moments.
//! `cargo run -p beeline-platform --example zones -- "Tokyo Standard Time"`

fn main() {
    let keys: Vec<String> = std::env::args().skip(1).collect();
    let names: Vec<&str> = keys.iter().map(String::as_str).collect();
    // 15 January and 15 July 2026, 12:00 UTC.
    let (january, july) = (29_474_640, 29_735_280);
    let Some(zones) = beeline_platform::TimeZones::read(&names, january) else { return };
    for key in names {
        println!("{key}|{:?}|{:?}", zones.offset(Some(key), january), zones.offset(Some(key), july));
    }
}
