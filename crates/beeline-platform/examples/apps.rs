//! Lists the Start menu's apps as Beeline sees them, with timings.
//! `cargo run --release -p beeline-platform --example apps`

use std::time::Instant;

fn main() {
    let Ok(com) = beeline_platform::ComApartment::new() else { return };
    let started = Instant::now();
    let apps = beeline_platform::installed_apps(&com).unwrap_or_default();
    let listed = started.elapsed();
    for app in &apps {
        println!("{:<45} packaged={:<5} admin={:<5} {}", app.name, app.packaged, app.can_elevate, app.id);
    }
    let started = Instant::now();
    let icons = apps.iter().filter(|app| beeline_platform::app_icon(&com, &app.id, 35).is_some()).count();
    println!(
        "\n{} apps listed in {:.0} ms; {icons} icons extracted in {:.0} ms",
        apps.len(),
        listed.as_secs_f64() * 1000.0,
        started.elapsed().as_secs_f64() * 1000.0
    );
}
