//! Beeline, a minimalist Windows 11 launcher.
//!
//! Phase 5 state: Beeline stays running in the background (tray icon, one copy
//! per user). A lone tap of the Windows key or Alt+Space opens the search panel,
//! which finds installed apps and Settings pages and opens them, normally or as
//! administrator, answers calculations (with a calculator view) and converts
//! currencies with the European Central Bank's daily rates.
//!
//! `--background` starts without opening the panel. Set `BEELINE_DEBUG_TIMING=1`
//! to print timings to stdout.

// A GUI app: release builds open no console window. Debug builds keep one for output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// `deny` rather than `forbid` only because Slint's generated UI code allows `unsafe` locally.
#![deny(unsafe_code)]

mod calculator;
mod catalog;
mod currency;
mod data;
mod indexer;
mod layout;
mod rates;
mod text;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::process::ExitCode;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use beeline_calc::NumberFormat;
use beeline_platform::{
    ComApartment, LaunchError, Listener, Motion, PanelGeometry, PanelHost, SingleInstance, SystemPreferences,
    Trigger, ms_since_trigger, number_separators, open_app, open_settings, show_running_instance,
    system_preferences,
};
use beeline_search::History;
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};

use calculator::Calculator;
use catalog::{Catalog, Target};
use currency::{CurrencyState, CurrencyView};
use indexer::{Indexer, Update};
use rates::RatesService;

/// Code generated from `ui/*.slint`; it is not held to this crate's lints.
#[allow(clippy::all, clippy::unwrap_used, clippy::expect_used, clippy::undocumented_unsafe_blocks)]
mod ui {
    slint::include_modules!();
}
use ui::{ResultRow, SearchPanel};

const GEOMETRY: PanelGeometry = PanelGeometry {
    width: 680.0,
    min_height: layout::MIN_PANEL_HEIGHT,
    max_height: layout::WINDOW_MAX_HEIGHT,
    margin: 56.0,
    radius: 24.0,
    top_fraction: 0.22,
};

/// Result icons are 28 logical px (design system).
const ICON_SIZE: f32 = 28.0;

// Motion tokens (docs/design-system.md). Slint uses the same values in app.slint.
const EASE_STANDARD: [f32; 4] = [0.2, 0.8, 0.2, 1.0];
const EASE_EXIT: [f32; 4] = [0.4, 0.0, 1.0, 1.0];
const EASE_BACK: [f32; 4] = [0.4, 0.0, 0.2, 1.0];
const OPEN_MS: u32 = 300;
const CLOSE_MS: u32 = 180;
const HEIGHT_MS: u32 = 200;
/// Into the calculator view, and back.
const EXPAND_MS: u32 = 400;
const BACK_MS: u32 = 320;

fn main() -> ExitCode {
    let Some(_instance) = SingleInstance::acquire() else {
        // Beeline already runs: ask it to show its panel instead.
        show_running_instance();
        return ExitCode::SUCCESS;
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}: {error}", text::CANT_START);
            ExitCode::FAILURE
        }
    }
}

thread_local! {
    /// The app lives on the UI thread; work from other threads reaches it through `on_ui`.
    static APP: RefCell<Weak<App>> = const { RefCell::new(Weak::new()) };
}

fn with_app(f: impl FnOnce(&Rc<App>)) {
    let app = APP.with(|slot| slot.borrow().upgrade());
    if let Some(app) = app {
        f(&app);
    }
}

/// Like [`with_app`], for callbacks that return a value to Slint.
fn with_app_or<T>(default: T, f: impl FnOnce(&Rc<App>) -> T) -> T {
    let app = APP.with(|slot| slot.borrow().upgrade());
    app.map_or(default, |app| f(&app))
}

/// Runs `f` with the app on the UI thread; callable from any thread.
fn on_ui(f: impl FnOnce(&Rc<App>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || with_app(f));
}

fn run() -> Result<(), slint::PlatformError> {
    let open_now = !std::env::args().any(|arg| arg == "--background");
    let prefs = system_preferences();
    let ui = SearchPanel::new()?;
    ui.set_margin(GEOMETRY.margin);
    ui.set_max_panel_height(GEOMETRY.max_height);
    ui.set_motion(prefs.animations);
    ui.set_solid(!prefs.transparency);
    let separators = number_separators();
    let number_format = NumberFormat::from_windows(&separators.decimal, &separators.group, &separators.grouping);
    ui.set_decimal_key(number_format.input_decimal().into());

    let app = Rc::new(App {
        ui: ui.as_weak(),
        prefs,
        number_format,
        debug: std::env::var_os("BEELINE_DEBUG_TIMING").is_some(),
        started: Instant::now(),
        host: RefCell::new(None),
        listener: RefCell::new(None),
        indexer: RefCell::new(None),
        history_writer: data::HistoryWriter::start(),
        catalog: RefCell::new(Catalog::new(&[])),
        icons: RefCell::new(HashMap::new()),
        history: RefCell::new(History::default()),
        results: RefCell::new(Vec::new()),
        calc: RefCell::new(Calculator::default()),
        currency: RefCell::new(CurrencyState::default()),
        rates: RefCell::new(None),
        state: Cell::new(State::Hidden),
        generation: Cell::new(0),
    });
    APP.with(|slot| *slot.borrow_mut() = Rc::downgrade(&app));

    ui.on_edited(|text: SharedString| with_app(|app| app.update(&text)));
    ui.on_move_selection(|delta| with_app(|app| app.move_selection(delta)));
    ui.on_activate(|index, elevated| with_app(|app| app.activate(index, elevated)));
    ui.on_dismiss(|| with_app(|app| app.close()));
    ui.on_open_calculator(|| with_app(|app| app.open_calculator()));
    ui.on_swap(|| with_app(|app| app.swap_currencies()));
    ui.on_calc_edited(|text: SharedString| with_app(|app| app.calc_evaluate(&text)));
    ui.on_calc_insert(|piece, anchor, cursor| with_app_or(cursor, |app| app.calc_insert(&piece, anchor, cursor)));
    ui.on_calc_commit(|| with_app_or(0, |app| app.calc_commit()));
    ui.on_calc_clear(|| with_app(|app| app.calc_clear()));
    ui.on_calc_copy(|| with_app(|app| app.calc_copy()));
    ui.on_calc_back(|| with_app(|app| app.calc_back()));
    ui.on_toggle_keypad(|| with_app(|app| app.toggle_keypad()));

    // Slint creates the native window on `show()`. It is created off-screen and
    // fully transparent; the platform layer then styles it, hides it and from
    // then on shows and hides it itself.
    ui.window().set_position(slint::PhysicalPosition::new(-32000, -32000));
    ui.show()?;
    slint::Timer::single_shot(Duration::ZERO, move || with_app(|app| app.start(0, open_now)));
    slint::run_event_loop_until_quit()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Hidden,
    Open,
    Closing,
}

struct App {
    ui: slint::Weak<SearchPanel>,
    prefs: SystemPreferences,
    /// Windows regional number format, read at start.
    number_format: NumberFormat,
    debug: bool,
    started: Instant,
    host: RefCell<Option<PanelHost>>,
    listener: RefCell<Option<Listener>>,
    indexer: RefCell<Option<Indexer>>,
    history_writer: data::HistoryWriter,
    catalog: RefCell<Catalog>,
    /// Icons by app id, ready for Slint.
    icons: RefCell<HashMap<String, Image>>,
    history: RefCell<History>,
    /// Catalog positions of the rows shown.
    results: RefCell<Vec<usize>>,
    calc: RefCell<Calculator>,
    currency: RefCell<CurrencyState>,
    rates: RefCell<Option<RatesService>>,
    state: Cell<State>,
    /// Bumped whenever a pending close must not finish (the panel reopened).
    generation: Cell<u64>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0)
}

impl App {
    fn motion(&self, duration_ms: u32, easing: [f32; 4]) -> Motion {
        Motion { duration_ms: if self.prefs.animations { duration_ms } else { 0 }, easing }
    }

    fn log(&self, what: &str) {
        if self.debug {
            println!("{:>9.1} ms  {what}", self.started.elapsed().as_secs_f64() * 1000.0);
        }
    }

    /// First event-loop tick: take over the window, then start the listener and
    /// the indexer.
    fn start(self: &Rc<Self>, attempt: u32, open_now: bool) {
        const RETRY_MS: u64 = 2;
        const MAX_ATTEMPTS: u32 = 250; // ~0.5 s
        let Some(ui) = self.ui.upgrade() else { return };
        // winit creates the native window shortly after `show()`; wait for it.
        let handle = ui.window().window_handle();
        if !beeline_platform::window_available(&handle) && attempt < MAX_ATTEMPTS {
            slint::Timer::single_shot(Duration::from_millis(RETRY_MS), move || {
                with_app(|app| app.start(attempt + 1, open_now));
            });
            return;
        }
        let on_deactivate = || {
            // Runs inside the window procedure: defer the close to the event loop.
            slint::Timer::single_shot(Duration::ZERO, || with_app(|app| app.close()));
        };
        // The Windows key while the panel has the keyboard (the hook isn't called then).
        let on_win_tap = || {
            slint::Timer::single_shot(Duration::ZERO, || with_app(|app| app.trigger(Trigger::WinKey)));
        };
        let scale = ui.window().scale_factor();
        let host = match PanelHost::attach(&handle, GEOMETRY, scale, self.prefs.transparency, on_deactivate, on_win_tap) {
            Ok(host) => host,
            Err(error) => {
                eprintln!("{}: {error}", text::CANT_START);
                let _ = slint::quit_event_loop();
                return;
            }
        };
        if !host.has_backdrop() {
            ui.set_solid(true);
        }
        host.hide();
        host.place_on_primary();
        self.log(if host.has_backdrop() { "window ready, live backdrop" } else { "window ready, solid panel" });
        *self.host.borrow_mut() = Some(host);

        match Listener::start(text::TRAY, |trigger| on_ui(move |app| app.trigger(trigger))) {
            Ok(listener) => {
                let status = listener.status();
                self.log(&format!(
                    "listening: Windows key {}, Alt+Space {}, tray {}",
                    status.winkey, status.hotkey, status.tray
                ));
                *self.listener.borrow_mut() = Some(listener);
            }
            Err(error) => self.log(&format!("listener unavailable: {error}")),
        }

        let icon_size = (ICON_SIZE * scale).round() as u32;
        let indexer = Indexer::start(icon_size, |update| on_ui(move |app| app.apply(update)));
        *self.indexer.borrow_mut() = indexer;

        let rates = RatesService::start(|update| on_ui(move |app| app.apply_rates(update)));
        *self.rates.borrow_mut() = rates;

        if open_now {
            self.show(false);
        }
    }

    fn trigger(self: &Rc<Self>, trigger: Trigger) {
        match trigger {
            Trigger::WinKey | Trigger::Hotkey if self.state.get() == State::Open => self.close(),
            Trigger::WinKey | Trigger::Hotkey => self.show(true),
            Trigger::Open => self.show(false),
            Trigger::Quit => self.quit(),
        }
    }

    /// Opens the panel empty, on the primary monitor, with keyboard focus.
    /// `from_key`: opened by the Windows key or Alt+Space (for the timing log).
    fn show(self: &Rc<Self>, from_key: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        let host = self.host.borrow();
        let Some(host) = host.as_ref() else { return };
        if self.state.get() == State::Open {
            host.activate();
            return;
        }
        // Cancels a close that is still animating.
        self.generation.set(self.generation.get() + 1);
        ui.set_query(SharedString::new());
        ui.set_results(ModelRc::default());
        ui.set_selected(0);
        ui.set_message(SharedString::new());
        ui.set_notice_title(SharedString::new());
        ui.set_notice_detail(SharedString::new());
        ui.set_notice_offline(false);
        self.reset_calculator(&ui);
        ui.set_height_duration(0);
        ui.set_panel_height(GEOMETRY.min_height);
        self.results.borrow_mut().clear();
        self.reset_currency(&ui);
        if let Some(rates) = self.rates.borrow().as_ref() {
            rates.check();
        }

        host.place_on_primary();
        host.animate_height(GEOMETRY.min_height, self.motion(0, EASE_STANDARD));
        let focused = host.show();
        ui.set_lifted(false);
        ui.set_open(true);
        host.animate_visibility(true, self.motion(OPEN_MS, EASE_STANDARD));
        self.state.set(State::Open);
        if from_key {
            self.log(&format!("panel shown, {:.1} ms after the key (keyboard focus: {focused})", ms_since_trigger()));
        } else {
            self.log(&format!("panel shown (keyboard focus: {focused})"));
        }
    }

    fn close(self: &Rc<Self>) {
        if self.state.get() != State::Open {
            return;
        }
        let Some(ui) = self.ui.upgrade() else { return };
        self.state.set(State::Closing);
        ui.set_open(false);
        let motion = self.motion(CLOSE_MS, EASE_EXIT);
        if let Some(host) = self.host.borrow().as_ref() {
            host.animate_visibility(false, motion);
        }
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        slint::Timer::single_shot(Duration::from_millis(u64::from(motion.duration_ms)), move || {
            with_app(|app| app.finish_close(generation));
        });
    }

    fn finish_close(&self, generation: u64) {
        if self.generation.get() != generation || self.state.get() != State::Closing {
            return;
        }
        if let Some(host) = self.host.borrow().as_ref() {
            host.hide();
        }
        if let Some(ui) = self.ui.upgrade() {
            // Settle while hidden: the next open starts 4 px lower and 64 px tall.
            ui.set_lifted(true);
            self.reset_calculator(&ui);
            ui.set_height_duration(0);
            self.reset_currency(&ui);
            ui.set_panel_height(GEOMETRY.min_height);
            ui.set_results(ModelRc::default());
        }
        self.state.set(State::Hidden);
        self.log("panel hidden");
    }

    fn quit(&self) {
        if let Some(host) = self.host.borrow().as_ref() {
            host.hide();
        }
        // Removes the hook, hotkey and tray icon before the event loop ends.
        self.listener.borrow_mut().take();
        self.indexer.borrow_mut().take();
        let _ = slint::quit_event_loop();
    }

    fn apply(self: &Rc<Self>, update: Update) {
        match update {
            Update::History(loaded) => {
                let mut history = self.history.borrow_mut();
                // Anything recorded before the file was read stays.
                if history.is_empty() {
                    *history = loaded;
                }
            }
            Update::Apps(apps) => {
                *self.catalog.borrow_mut() = Catalog::new(&apps);
                self.log(&format!("{} apps", apps.len()));
                if self.state.get() == State::Open
                    && !self.calc.borrow().open
                    && let Some(ui) = self.ui.upgrade()
                    && ui.get_notice_title().is_empty()
                {
                    self.update(&ui.get_query());
                }
            }
            Update::Icons(icons) => {
                let count = icons.len();
                let mut images = self.icons.borrow_mut();
                for (id, icon) in icons {
                    let pixels =
                        SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&icon.rgba, icon.width, icon.height);
                    images.insert(id, Image::from_rgba8_premultiplied(pixels));
                }
                drop(images);
                self.log(&format!("{count} icons"));
                self.refresh_rows();
            }
        }
    }

    fn row(&self, catalog: &Catalog, position: usize) -> Option<ResultRow> {
        let item = catalog.index.items().get(position)?;
        let target = catalog.targets.get(position)?;
        // Settings pages show their pictogram instead of the Settings app's icon.
        let glyph = match target {
            Target::Settings { glyph, .. } => SharedString::from(glyph.to_string()),
            Target::App { .. } => SharedString::new(),
        };
        let icon = if glyph.is_empty() { self.icons.borrow().get(target.icon_id()).cloned() } else { None };
        Some(ResultRow {
            name: item.name.as_str().into(),
            detail: if matches!(target, Target::Settings { .. }) { text::SETTINGS_DETAIL.into() } else { SharedString::new() },
            has_icon: icon.is_some(),
            icon: icon.unwrap_or_default(),
            initial: item.name.chars().next().map(String::from).unwrap_or_default().into(),
            glyph,
            can_elevate: target.can_elevate(),
        })
    }

    fn rows(&self) -> Vec<ResultRow> {
        let catalog = self.catalog.borrow();
        self.results.borrow().iter().filter_map(|&position| self.row(&catalog, position)).collect()
    }

    /// Re-renders the rows shown (new icons), keeping the selection.
    fn refresh_rows(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.state.get() != State::Open || self.results.borrow().is_empty() {
            return;
        }
        ui.set_results(ModelRc::new(VecModel::from(self.rows())));
    }

    /// Sets the panel height, animating both windows with the same timing.
    /// `exit`: the back-to-search easing.
    fn set_height(&self, height: f32, duration_ms: u32, exit: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_height_duration(i64::from(duration_ms));
        ui.set_height_exit(exit);
        ui.set_panel_height(height);
        if let Some(host) = self.host.borrow().as_ref() {
            host.animate_height(height, self.motion(duration_ms, if exit { EASE_BACK } else { EASE_STANDARD }));
        }
    }

    fn update(&self, query: &str) {
        self.update_with(query, HEIGHT_MS, false);
    }

    /// Shows what `query` finds: a currency conversion, a calculation's answer, or
    /// apps and Settings pages.
    fn update_with(&self, query: &str, duration_ms: u32, exit: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        if let Some(view) = self.answer_currency(&ui, query) {
            // A conversion replaces the calculator's answer and the results.
            self.calc.borrow_mut().answer = None;
            ui.set_hint(SharedString::new());
            self.results.borrow_mut().clear();
            ui.set_results(ModelRc::default());
            ui.set_selected(0);
            let (message, title, detail, height) = match view {
                CurrencyView::Converted => ("", "", "", layout::conversion_height()),
                CurrencyView::Loading { visible: true } => {
                    (text::RATES_LOADING, "", "", layout::panel_height(0, true, false))
                }
                CurrencyView::Loading { visible: false } => ("", "", "", GEOMETRY.min_height),
                CurrencyView::Unavailable => {
                    ("", text::RATES_UNAVAILABLE, text::RATES_UNAVAILABLE_DETAIL, layout::panel_height(0, false, true))
                }
            };
            ui.set_message(message.into());
            ui.set_notice_offline(!title.is_empty());
            ui.set_notice_title(title.into());
            ui.set_notice_detail(detail.into());
            self.set_height(height, duration_ms, exit);
            return;
        }
        ui.set_notice_offline(false);
        if self.answer_query(&ui, query) {
            self.results.borrow_mut().clear();
            ui.set_results(ModelRc::default());
            ui.set_selected(0);
            ui.set_message(SharedString::new());
            ui.set_notice_title(SharedString::new());
            ui.set_notice_detail(SharedString::new());
            self.set_height(GEOMETRY.min_height, duration_ms, exit);
            return;
        }
        let found = {
            let catalog = self.catalog.borrow();
            catalog.index.search(query, &self.history.borrow(), now(), layout::MAX_RESULTS)
        };
        let message = if query.trim().is_empty() || !found.is_empty() { String::new() } else { text::no_match(query.trim()) };
        *self.results.borrow_mut() = found;
        let rows = self.rows();
        let height = layout::panel_height(rows.len(), !message.is_empty(), false);
        ui.set_results(ModelRc::new(VecModel::from(rows)));
        ui.set_selected(0);
        ui.set_message(message.into());
        ui.set_notice_title(SharedString::new());
        ui.set_notice_detail(SharedString::new());
        self.set_height(height, duration_ms, exit);
    }

    fn move_selection(&self, delta: i32) {
        let Some(ui) = self.ui.upgrade() else { return };
        let count = self.results.borrow().len() as i32;
        if count > 0 {
            ui.set_selected((ui.get_selected() + delta).rem_euclid(count));
        }
    }

    fn activate(self: &Rc<Self>, index: i32, elevated: bool) {
        // Enter on a calculation or a conversion copies the result.
        if self.copy_answer() || self.copy_conversion() {
            return;
        }
        let Some(ui) = self.ui.upgrade() else { return };
        let position = usize::try_from(index).ok().and_then(|i| self.results.borrow().get(i).copied());
        let Some(position) = position else { return };
        let (id, name, target) = {
            let catalog = self.catalog.borrow();
            let (Some(item), Some(target)) = (catalog.index.items().get(position), catalog.targets.get(position))
            else {
                return;
            };
            (item.id.clone(), item.name.clone(), target.clone())
        };
        let elevated = elevated && target.can_elevate();
        let query = ui.get_query().to_string();

        {
            let mut history = self.history.borrow_mut();
            history.record(&query, &id, now());
            self.history_writer.save(history.clone());
        }

        self.log(&format!("opening {name}{}", if elevated { " as administrator" } else { "" }));
        let failed = {
            let (query, id) = (query.clone(), id.clone());
            move || on_ui(move |app| app.launch_failed(&query, &id))
        };
        let started = std::thread::Builder::new().name("beeline-launch".into()).spawn(move || {
            // ShellExecuteEx can take a moment (and waits for the UAC prompt), so
            // it never runs on the UI thread.
            let result = match ComApartment::new() {
                Ok(com) => match &target {
                    Target::App { id, .. } => open_app(&com, id, elevated),
                    Target::Settings { uri, .. } => open_settings(&com, uri),
                },
                Err(_) => Err(LaunchError::Failed),
            };
            // A cancelled UAC prompt is the user's choice: nothing to report.
            if result == Err(LaunchError::Failed) {
                failed();
            }
        });
        if started.is_err() {
            self.launch_failed(&query, &id);
            return;
        }
        self.close();
    }

    /// Opens the panel again with the result that couldn't be opened and a short
    /// explanation, and asks for a fresh app list.
    fn launch_failed(self: &Rc<Self>, query: &str, id: &str) {
        self.log("couldn't open it");
        if let Some(indexer) = self.indexer.borrow().as_ref() {
            indexer.refresh();
        }
        let Some(position) = self.catalog.borrow().position(id) else { return };
        let name = self.catalog.borrow().index.items()[position].name.clone();
        self.show(false);
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_query(query.into());
        *self.results.borrow_mut() = vec![position];
        let height = layout::panel_height(1, false, true);
        ui.set_results(ModelRc::new(VecModel::from(self.rows())));
        ui.set_selected(0);
        ui.set_notice_title(text::launch_failed(&name).into());
        ui.set_notice_detail(text::LAUNCH_FAILED_DETAIL.into());
        self.set_height(height, HEIGHT_MS, false);
    }
}
