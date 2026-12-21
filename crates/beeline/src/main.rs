//! Beeline, a minimalist Windows 11 launcher.
//!
//! Phase 2 state: the native search panel with its approved look and motion.
//! It opens when the program starts and the program exits when it closes;
//! the Win-key trigger, real apps and launching arrive in Phase 3.
//! Set `BEELINE_DEBUG_TIMING=1` to print timings to the console.

// A GUI app: release builds open no console window. Debug builds keep one for output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// `deny` rather than `forbid` only because Slint's generated UI code allows `unsafe` locally.
#![deny(unsafe_code)]

mod sample;

use std::cell::{Cell, RefCell};
use std::process::ExitCode;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use beeline_platform::{Motion, PanelGeometry, PanelHost, SystemPreferences, system_preferences};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// Code generated from `ui/*.slint`; it is not held to this crate's lints.
#[allow(clippy::all, clippy::unwrap_used, clippy::expect_used, clippy::undocumented_unsafe_blocks)]
mod ui {
    slint::include_modules!();
}
use ui::{ResultRow, SearchPanel};

const GEOMETRY: PanelGeometry = PanelGeometry {
    width: 680.0,
    min_height: 64.0,
    max_height: sample::MAX_PANEL_HEIGHT,
    margin: 56.0,
    radius: 24.0,
    top_fraction: 0.22,
};

// Motion tokens (docs/design-system.md). Slint uses the same values in app.slint.
const EASE_STANDARD: [f32; 4] = [0.2, 0.8, 0.2, 1.0];
const EASE_EXIT: [f32; 4] = [0.4, 0.0, 1.0, 1.0];
const OPEN_MS: u32 = 300;
const CLOSE_MS: u32 = 180;
const HEIGHT_MS: u32 = 200;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Beeline couldn't start: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), slint::PlatformError> {
    let started = Instant::now();
    let prefs = system_preferences();
    let ui = SearchPanel::new()?;
    ui.set_margin(GEOMETRY.margin);
    ui.set_max_panel_height(GEOMETRY.max_height);
    ui.set_motion(prefs.animations);
    ui.set_solid(!prefs.transparency);

    let app = Rc::new(App {
        ui: ui.as_weak(),
        prefs,
        host: RefCell::new(None),
        results: RefCell::new(Vec::new()),
        closing: Cell::new(false),
        started,
        debug: std::env::var_os("BEELINE_DEBUG_TIMING").is_some(),
    });

    let weak = Rc::downgrade(&app);
    ui.on_edited(move |text: SharedString| with(&weak, |app| app.update(&text)));
    let weak = Rc::downgrade(&app);
    ui.on_move_selection(move |delta| with(&weak, |app| app.move_selection(delta)));
    let weak = Rc::downgrade(&app);
    ui.on_activate(move |index, elevated| with(&weak, |app| app.activate(index, elevated)));
    let weak = Rc::downgrade(&app);
    ui.on_dismiss(move || with(&weak, |app| app.close()));

    // The window is shown fully transparent (the panel's opacity is 0); its
    // Win32 handle exists from here on, so the platform layer takes over on the
    // first event-loop tick and starts the opening animation.
    // Created off-screen: until the platform layer has styled it (no caption,
    // no DWM frame) and placed it, nothing of it may be visible.
    ui.window().set_position(slint::PhysicalPosition::new(-32000, -32000));
    ui.show()?;
    let weak = Rc::downgrade(&app);
    slint::Timer::single_shot(Duration::ZERO, move || with(&weak, App::open));
    slint::run_event_loop_until_quit()
}

fn with(app: &Weak<App>, f: impl FnOnce(&Rc<App>)) {
    if let Some(app) = app.upgrade() {
        f(&app);
    }
}

struct App {
    ui: slint::Weak<SearchPanel>,
    prefs: SystemPreferences,
    host: RefCell<Option<PanelHost>>,
    results: RefCell<Vec<&'static sample::Entry>>,
    closing: Cell<bool>,
    started: Instant,
    debug: bool,
}

impl App {
    fn motion(&self, duration_ms: u32, easing: [f32; 4]) -> Motion {
        Motion { duration_ms: if self.prefs.animations { duration_ms } else { 0 }, easing }
    }

    fn log(&self, what: &str) {
        if self.debug {
            println!("{:>7.1} ms  {what}", self.started.elapsed().as_secs_f64() * 1000.0);
        }
    }

    fn open(self: &Rc<Self>) {
        self.open_attempt(0);
    }

    fn open_attempt(self: &Rc<Self>, attempt: u32) {
        const RETRY_MS: u64 = 2;
        const MAX_ATTEMPTS: u32 = 250; // ~0.5 s
        let Some(ui) = self.ui.upgrade() else { return };
        // winit creates the native window shortly after `show()`; wait for it.
        let handle = ui.window().window_handle();
        if !beeline_platform::window_available(&handle) && attempt < MAX_ATTEMPTS {
            let weak = Rc::downgrade(self);
            slint::Timer::single_shot(Duration::from_millis(RETRY_MS), move || {
                with(&weak, |app| app.open_attempt(attempt + 1));
            });
            return;
        }
        let weak = Rc::downgrade(self);
        let on_deactivate = move || {
            // Runs inside the window procedure: defer the close to the event loop.
            let weak = weak.clone();
            slint::Timer::single_shot(Duration::ZERO, move || with(&weak, |app| app.close()));
        };
        let host = match PanelHost::attach(
            &handle,
            GEOMETRY,
            ui.window().scale_factor(),
            self.prefs.transparency,
            on_deactivate,
        ) {
            Ok(host) => host,
            Err(error) => {
                eprintln!("Beeline couldn't open its window: {error}");
                let _ = slint::quit_event_loop();
                return;
            }
        };
        self.log(if host.has_backdrop() { "window ready, live backdrop" } else { "window ready, solid panel" });
        if !host.has_backdrop() {
            ui.set_solid(true);
        }
        host.place_on_primary();
        host.animate_height(GEOMETRY.min_height, self.motion(0, EASE_STANDARD));
        host.set_backdrop_visible(true);
        let focused = host.activate();
        ui.set_lifted(false);
        ui.set_open(true);
        host.animate_visibility(true, self.motion(OPEN_MS, EASE_STANDARD));
        self.log(&format!("opening animation started (keyboard focus: {focused})"));
        *self.host.borrow_mut() = Some(host);
    }

    fn update(&self, text: &str) {
        let Some(ui) = self.ui.upgrade() else { return };
        let results = sample::search(text);
        let message = if text.trim().is_empty() || !results.is_empty() {
            String::new()
        } else {
            format!("No apps or settings match \u{201c}{}\u{201d}", text.trim())
        };
        let rows: Vec<ResultRow> = results
            .iter()
            .map(|entry| ResultRow {
                name: entry.name.into(),
                detail: if entry.settings { "Settings".into() } else { SharedString::new() },
                initial: entry.name.chars().next().map(String::from).unwrap_or_default().into(),
                can_elevate: entry.can_elevate,
            })
            .collect();
        let height = sample::panel_height(rows.len(), !message.is_empty());
        ui.set_results(ModelRc::new(VecModel::from(rows)));
        ui.set_selected(0);
        ui.set_message(message.into());
        ui.set_panel_height(height);
        if let Some(host) = self.host.borrow().as_ref() {
            host.animate_height(height, self.motion(HEIGHT_MS, EASE_STANDARD));
        }
        *self.results.borrow_mut() = results;
    }

    fn move_selection(&self, delta: i32) {
        let Some(ui) = self.ui.upgrade() else { return };
        let count = self.results.borrow().len() as i32;
        if count > 0 {
            ui.set_selected((ui.get_selected() + delta).rem_euclid(count));
        }
    }

    fn activate(&self, index: i32, elevated: bool) {
        let entry = usize::try_from(index).ok().and_then(|i| self.results.borrow().get(i).copied());
        let Some(entry) = entry else { return };
        // Launching arrives in Phase 3; for now the panel closes as it will after a launch.
        let how = if elevated && entry.can_elevate { "as administrator" } else { "normally" };
        self.log(&format!("would open {} {how}", entry.name));
        self.close();
    }

    fn close(&self) {
        if self.closing.replace(true) {
            return;
        }
        let Some(ui) = self.ui.upgrade() else { return };
        self.log("closing");
        ui.set_open(false);
        let motion = self.motion(CLOSE_MS, EASE_EXIT);
        if let Some(host) = self.host.borrow().as_ref() {
            host.animate_visibility(false, motion);
        }
        let weak = self.ui.clone();
        let host = self.host.borrow_mut().take();
        slint::Timer::single_shot(Duration::from_millis(u64::from(motion.duration_ms)), move || {
            if let Some(ui) = weak.upgrade() {
                let _ = ui.hide();
            }
            if let Some(host) = &host {
                host.set_backdrop_visible(false);
            }
            drop(host);
            let _ = slint::quit_event_loop();
        });
    }
}
