//! Beeline, a minimalist Windows 11 launcher.
//!
//! Phase 7 state: Beeline stays running in the background (tray icon, one copy
//! per user). A lone tap of the Windows key or Alt+Space opens the search panel,
//! which finds installed apps and Settings pages and opens them, normally or as
//! administrator, answers calculations (with a calculator view) and converts
//! currencies with the European Central Bank's daily rates, units of measurement,
//! time zones and number systems. It also runs timers, and shuts down or restarts
//! the PC after a second Enter. A settings view
//! (tray menu > Settings) switches the Windows key, Start with Windows and the
//! home currency; `config.toml` keeps them. Events go to a small log file.
//!
//! `--background` starts without opening the panel. Set `BEELINE_DEBUG_TIMING=1`
//! to print timings to stdout.

// A GUI app: release builds open no console window. Debug builds keep one for output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// `deny` rather than `forbid` only because Slint's generated UI code allows `unsafe` locally.
#![deny(unsafe_code)]

mod calculator;
mod catalog;
mod config;
mod convert;
mod currency;
mod data;
mod indexer;
mod layout;
mod logfile;
mod media;
mod mixer;
mod power;
mod rates;
mod settings;
mod text;
mod timers;
mod speed;
mod spotify;
mod tour;
mod uninstall;
mod updates;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::process::ExitCode;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use beeline_calc::NumberFormat;
use beeline_platform::{
    ComApartment, LaunchError, Listener, MediaKey, MediaPlayers, Motion, PanelGeometry, PanelHost, PowerAction,
    SingleInstance, Speakers, SystemPreferences, TimeZones, Trigger, ms_since_trigger, number_separators, open_app,
    open_settings, show_running_instance, system_preferences, twelve_hour_clock,
};
use beeline_search::History;
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};

use calculator::Calculator;
use catalog::{Catalog, Target};
use config::{Config, ConfigWriter};
use currency::{ConversionView, CurrencyState};
use indexer::{Indexer, Update};
use media::MediaState;
use mixer::MixerState;
use power::Confirming;
use rates::RatesService;
use timers::Timers;
use speed::SpeedState;
use spotify::SpotifyState;
use tour::Tour;
use updates::UpdateService;

/// Code generated from `ui/*.slint`; it is not held to this crate's lints.
#[allow(clippy::all, clippy::unwrap_used, clippy::expect_used, clippy::undocumented_unsafe_blocks)]
mod ui {
    slint::include_modules!();
}
use ui::{MixerBar, ResultRow, SearchPanel};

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
/// After closing, how long the invisible panel stays shown so Slint can finish its
/// last frame (the 180 ms settle of the panel position, plus a frame).
const HIDE_SETTLE_MS: u64 = 250;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = uninstall::run(&args) {
        return code;
    }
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
    logfile::start();
    let config = Config::load();
    logfile::log(&format!("started, version {}", env!("CARGO_PKG_VERSION")));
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
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    ui.set_winkey_on(config.windows_key);
    ui.set_updates_on(config.check_updates);
    ui.set_glow_on(config.cover_glow);
    ui.set_wave_on(config.living_timeline);

    let app = Rc::new(App {
        ui: ui.as_weak(),
        prefs,
        number_format,
        twelve_hour: twelve_hour_clock(),
        time_zones: RefCell::new(None),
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
        confirming: Cell::new(None),
        timers: RefCell::new(Timers::default()),
        base_height: Cell::new(GEOMETRY.min_height),
        media: MediaState::default(),
        mixer: MixerState::default(),
        speed: SpeedState::default(),
        spotify: SpotifyState::default(),
        tour: RefCell::new(Tour::default()),
        calc: RefCell::new(Calculator::default()),
        currency: RefCell::new(CurrencyState::default()),
        config: RefCell::new(config.clone()),
        config_writer: ConfigWriter::start(),
        autostart: Cell::new(false),
        updates: RefCell::new(None),
        rates: RefCell::new(None),
        state: Cell::new(State::Hidden),
        generation: Cell::new(0),
    });
    APP.with(|slot| *slot.borrow_mut() = Rc::downgrade(&app));
    app.set_home_currency(&config.home_currency);

    ui.on_edited(|text: SharedString| with_app(|app| app.update(&text)));
    ui.on_move_selection(|delta| with_app(|app| app.move_selection(delta)));
    ui.on_activate(|index, elevated| with_app(|app| app.activate(index, elevated)));
    ui.on_dismiss(|| with_app(|app| app.dismiss()));
    ui.on_list_timers(|| with_app(|app| app.list_timers()));
    ui.on_media_previous(|| with_app(|app| app.press_media(MediaKey::Previous)));
    ui.on_media_play_pause(|| with_app(|app| app.press_play_pause()));
    ui.on_media_next(|| with_app(|app| app.press_media(MediaKey::Next)));
    ui.on_media_toggle(|open| with_app(|app| app.open_media(open)));
    ui.on_media_shuffle(|| with_app(|app| app.switch_shuffle()));
    ui.on_media_repeat(|| with_app(|app| app.step_repeat()));
    ui.on_media_seek(|part| with_app(|app| app.seek_media(part)));
    ui.on_media_scroll(|distance| with_app(|app| app.scroll_volume(distance)));
    ui.on_open_mixer(|| with_app(|app| app.open_mixer()));
    ui.on_mixer_back(|| with_app(|app| app.mixer_back()));
    ui.on_mixer_step(|delta| with_app(|app| app.step_mixer(delta)));
    ui.on_mixer_select(|index| with_app(|app| app.select_channel(index)));
    ui.on_mixer_turn(|steps| with_app(|app| app.turn_channel(steps)));
    ui.on_mixer_set(|index, percent| with_app(|app| app.set_channel(index, percent)));
    ui.on_mixer_mute(|| with_app(|app| app.mute_channel()));
    ui.on_mixer_scroll(|index, distance| with_app(|app| app.scroll_channel(index, distance)));
    ui.on_open_in_spotify(|| with_app(|app| app.open_in_spotify()));
    ui.on_spotify_view(|| with_app(|app| app.open_spotify_view()));
    ui.on_spotify_back(|| with_app(|app| app.spotify_back()));
    ui.on_spotify_setting(|| with_app(|app| app.spotify_setting()));
    ui.on_spotify_dashboard(|| with_app(|app| app.spotify_dashboard()));
    ui.on_spotify_copy(|| with_app(|app| app.copy_redirect()));
    ui.on_spotify_connect(|| with_app(|app| app.connect_spotify()));
    ui.on_spotify_cancel(|| with_app(|app| app.cancel_spotify()));
    ui.on_playlist_move(|across, down| with_app(|app| app.move_playlist(across, down)));
    ui.on_playlist_scroll(|distance| with_app(|app| app.scroll_playlists(distance)));
    ui.on_playlist_play(|index, shuffled| with_app(|app| app.play_playlist(index, shuffled)));
    ui.on_song_like(|| with_app(|app| app.like_song()));
    ui.on_song_jump(|index| with_app(|app| app.jump_to_song(index)));
    ui.on_media_tick(|| with_app(|app| app.tick_media()));
    ui.on_media_clock(|part| with_app_or(SharedString::new(), |app| app.media_clock(part)));
    ui.on_step_media(|delta| with_app(|app| app.step_media(delta)));
    ui.on_mixer_slide(|offset| with_app(|app| app.slide_mixer(offset)));
    ui.on_tour_next(|| with_app(|app| app.tour_next()));
    ui.on_tour_previous(|| with_app(|app| app.tour_previous()));
    ui.on_tour_end(|| with_app(|app| app.end_tour()));
    ui.on_open_calculator(|| with_app(|app| app.open_calculator()));
    ui.on_swap(|| with_app(|app| app.swap_conversion()));
    ui.on_settings_back(|| with_app(|app| app.settings_back()));
    ui.on_toggle_winkey(|| with_app(|app| app.toggle_winkey()));
    ui.on_toggle_autostart(|| with_app(|app| app.toggle_autostart()));
    ui.on_step_currency(|delta| with_app(|app| app.step_currency(delta)));
    ui.on_toggle_glow(|| with_app(|app| app.toggle_glow()));
    ui.on_toggle_wave(|| with_app(|app| app.toggle_wave()));
    ui.on_media_wave_path(|width, level, phase| media::wave_path(width, level, phase).into());
    ui.on_toggle_updates(|| with_app(|app| app.toggle_updates()));
    ui.on_open_release_page(|| with_app(|app| app.open_release_page()));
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
    /// Windows writes times as `3:00 PM`, read at start.
    twelve_hour: bool,
    /// `None` until read from Windows, right after the panel first opens.
    time_zones: RefCell<Option<TimeZones>>,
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
    /// "Shut down" or "Restart" waits for the second Enter.
    confirming: Cell<Option<Confirming>>,
    timers: RefCell<Timers>,
    /// Height of what the panel shows, without the running timers and the song.
    base_height: Cell<f32>,
    media: MediaState,
    mixer: MixerState,
    speed: SpeedState,
    spotify: SpotifyState,
    tour: RefCell<Tour>,
    calc: RefCell<Calculator>,
    currency: RefCell<CurrencyState>,
    /// The settings (`config.toml`).
    config: RefCell<Config>,
    config_writer: ConfigWriter,
    /// Whether the sign-in entry exists (read on a worker thread).
    autostart: Cell<bool>,
    /// The daily update check (`None` without a GitHub repository).
    updates: RefCell<Option<UpdateService>>,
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
        let host = match self.attach_host(&ui) {
            Ok(host) => host,
            Err(error) => {
                eprintln!("{}: {error}", text::CANT_START);
                logfile::log(&format!("panel unavailable: {error}"));
                let _ = slint::quit_event_loop();
                return;
            }
        };
        *self.host.borrow_mut() = Some(host);

        let paused = !self.config.borrow().windows_key;
        match Listener::start(text::TRAY, paused, |trigger| on_ui(move |app| app.trigger(trigger))) {
            Ok(listener) => {
                let status = listener.status();
                let line =
                    format!("listening: Windows key {}, Alt+Space {}, tray {}", status.winkey, status.hotkey, status.tray);
                self.log(&line);
                logfile::log(&line);
                *self.listener.borrow_mut() = Some(listener);
            }
            Err(error) => {
                let line = format!("listener unavailable: {error}");
                self.log(&line);
                logfile::log(&line);
            }
        }

        let icon_size = (ICON_SIZE * ui.window().scale_factor()).round() as u32;
        let indexer = Indexer::start(icon_size, |update| on_ui(move |app| app.apply(update)));
        *self.indexer.borrow_mut() = indexer;

        let rates = RatesService::start(|update| on_ui(move |app| app.apply_rates(update)));
        *self.rates.borrow_mut() = rates;
        let updates = UpdateService::start(self.config.borrow().check_updates, |found| {
            on_ui(move |app| app.update_found(found));
        });
        *self.updates.borrow_mut() = updates;

        *self.media.players.borrow_mut() = MediaPlayers::start(|playing| on_ui(move |app| app.media_changed(playing)));
        *self.media.speakers.borrow_mut() = Speakers::start(|volume| on_ui(move |app| app.show_volume(volume)));

        self.start_spotify();
        self.check_autostart();

        if open_now {
            self.open(false);
        }
    }

    /// Takes over the content window: styles it, adds the backdrop, hides both.
    fn attach_host(&self, ui: &SearchPanel) -> Result<PanelHost, beeline_platform::PlatformError> {
        let on_deactivate = || {
            // Hiding the window at the start deactivates it too. Closing for that would
            // close the panel that opens right after.
            with_app(|app| {
                if app.state.get() == State::Open {
                    // Runs inside the window procedure: defer the close to the event loop.
                    slint::Timer::single_shot(Duration::ZERO, || with_app(|app| app.close()));
                }
            });
        };
        // The Windows key while the panel has the keyboard (the hook isn't called then).
        let on_win_tap = || {
            slint::Timer::single_shot(Duration::ZERO, || with_app(|app| app.trigger(Trigger::WinKey)));
        };
        let scale = ui.window().scale_factor();
        let handle = ui.window().window_handle();
        let host = PanelHost::attach(&handle, GEOMETRY, scale, self.prefs.transparency, on_deactivate, on_win_tap)?;
        ui.set_solid(!self.prefs.transparency || !host.has_backdrop());
        host.hide();
        host.place_on_primary();
        host.set_hit_height(GEOMETRY.min_height);
        self.log(&format!(
            "window ready at {:.0} % scale, {}",
            scale * 100.0,
            if host.has_backdrop() { "live backdrop" } else { "solid panel" }
        ));
        Ok(host)
    }

    /// The display scale changed since the windows were set up (Settings > Display):
    /// sets them up again for the new scale while the panel is hidden.
    fn refresh_scale(&self, ui: &SearchPanel) {
        let scale = ui.window().scale_factor();
        let stale = self.host.borrow().as_ref().is_some_and(|host| (host.scale() - scale).abs() > 0.001);
        if !stale {
            return;
        }
        // The old host lets go of the window (subclass, backdrop) before the new one takes it.
        drop(self.host.borrow_mut().take());
        match self.attach_host(ui) {
            Ok(host) => *self.host.borrow_mut() = Some(host),
            Err(error) => logfile::log(&format!("panel unavailable after a scale change: {error}")),
        }
        logfile::log(&format!("display scale now {:.0} %", scale * 100.0));
    }

    fn trigger(self: &Rc<Self>, trigger: Trigger) {
        match trigger {
            Trigger::WinKey | Trigger::Hotkey if self.state.get() == State::Open => self.close(),
            Trigger::WinKey | Trigger::Hotkey => self.open(true),
            Trigger::Open => self.open(false),
            Trigger::Settings => self.open_settings_view(),
            Trigger::Tour => self.start_tour(),
            Trigger::WinKeyPaused(paused) => self.winkey_changed(!paused),
            Trigger::Quit => self.quit(),
        }
    }

    /// Opens the panel, with the introduction until it has been seen once.
    fn open(self: &Rc<Self>, from_key: bool) {
        self.show(from_key);
        if !self.config.borrow().tour_seen {
            self.start_tour();
        }
    }

    /// Opens the panel empty, on the primary monitor, with keyboard focus.
    /// `from_key`: opened by the Windows key or Alt+Space (for the timing log).
    fn show(self: &Rc<Self>, from_key: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.state.get() == State::Hidden {
            self.refresh_scale(&ui);
        }
        let host = self.host.borrow();
        let Some(host) = host.as_ref() else { return };
        if self.state.get() == State::Open {
            host.activate();
            return;
        }
        // Cancels a close that is still animating.
        self.generation.set(self.generation.get() + 1);
        self.stop_tour();
        ui.set_query(SharedString::new());
        ui.set_results(ModelRc::default());
        ui.set_selected(0);
        ui.set_message(SharedString::new());
        ui.set_notice_title(SharedString::new());
        ui.set_notice_detail(SharedString::new());
        ui.set_settings_open(false);
        self.stop_mixer(&ui);
        self.reset_spotify(&ui);
        ui.set_media_open(false);
        ui.set_volume_shown(false);
        ui.set_notice_offline(false);
        self.reset_calculator(&ui);
        self.results.borrow_mut().clear();
        self.confirming.set(None);
        self.reset_timer_rows();
        self.base_height.set(GEOMETRY.min_height);
        let height = GEOMETRY.min_height + self.show_timer_strip(&ui) + self.show_media_strip(&ui);
        ui.set_height_duration(0);
        ui.set_panel_height(height);
        self.reset_conversion(&ui);
        self.reset_speed(&ui);
        self.refresh_time_zones();
        if let Some(rates) = self.rates.borrow().as_ref() {
            rates.check();
        }
        if let Some(updates) = self.updates.borrow().as_ref() {
            updates.check(self.config.borrow().check_updates);
        }

        host.place_on_primary();
        host.animate_height(height, self.motion(0, EASE_STANDARD));
        host.set_hit_height(height);
        let focused = host.show();
        ui.set_lifted(false);
        ui.set_open(true);
        ui.invoke_focus_search(0);
        host.animate_visibility(true, self.motion(OPEN_MS, EASE_STANDARD));
        self.state.set(State::Open);
        if !focused {
            self.ask_for_focus(self.generation.get(), 1);
        }
        self.watch_media(true);
        if from_key {
            self.log(&format!("panel shown, {:.1} ms after the key (keyboard focus: {focused})", ms_since_trigger()));
        } else {
            self.log(&format!("panel shown (keyboard focus: {focused})"));
        }
    }

    /// Windows refused the keyboard: letters would go to the window behind the panel (the
    /// desktop and the taskbar answer each with an error sound). Asks again for a moment.
    fn ask_for_focus(&self, generation: u64, attempt: u32) {
        const EVERY_MS: u64 = 30;
        const MOST_ATTEMPTS: u32 = 10;
        slint::Timer::single_shot(Duration::from_millis(EVERY_MS), move || {
            with_app(|app| {
                if app.generation.get() != generation || app.state.get() != State::Open {
                    return;
                }
                let focused = app.host.borrow().as_ref().is_some_and(PanelHost::activate);
                if focused {
                    logfile::log(&format!("keyboard focus only after {attempt} more tries"));
                } else if attempt < MOST_ATTEMPTS {
                    app.ask_for_focus(generation, attempt + 1);
                } else {
                    logfile::log("no keyboard focus: Windows refused it");
                }
            });
        });
    }

    fn close(self: &Rc<Self>) {
        if self.state.get() != State::Open {
            return;
        }
        let Some(ui) = self.ui.upgrade() else { return };
        self.state.set(State::Closing);
        self.watch_media(false);
        self.release_mixer();
        self.release_spotify();
        self.stop_speed();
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
        // The panel is invisible now (opacity 0) but its windows are still shown: clicks
        // pass through at once, and the windows hide only after Slint has drawn the
        // reset panel. Hidden with a frame still pending, Slint keeps waking the UI
        // thread (~400 times a second) for a frame that can never be drawn.
        if let Some(host) = self.host.borrow().as_ref() {
            host.set_click_through();
        }
        let settle = if self.prefs.animations { HIDE_SETTLE_MS } else { 50 };
        slint::Timer::single_shot(Duration::from_millis(settle), move || {
            with_app(|app| {
                if app.generation.get() == generation
                    && app.state.get() == State::Hidden
                    && let Some(host) = app.host.borrow().as_ref()
                {
                    host.hide();
                }
            });
        });
        if let Some(ui) = self.ui.upgrade() {
            // Settle unseen: the next open starts 4 px lower and 64 px tall.
            ui.set_lifted(true);
            self.stop_tour();
            ui.set_settings_open(false);
            self.stop_mixer(&ui);
            self.reset_spotify(&ui);
            // No text field keeps the focus while hidden: its cursor would keep blinking (2 wake-ups a second).
            ui.invoke_release_focus();
            self.reset_calculator(&ui);
            ui.set_height_duration(0);
            self.reset_conversion(&ui);
            self.reset_speed(&ui);
            self.confirming.set(None);
            self.reset_timer_rows();
            ui.set_panel_height(GEOMETRY.min_height);
            ui.set_results(ModelRc::default());
        }
        self.state.set(State::Hidden);
        self.log("panel hidden");
    }

    fn quit(&self) {
        logfile::log("quit");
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
                self.relocate_power();
                if self.state.get() == State::Open
                    && !self.calc.borrow().open
                    && let Some(ui) = self.ui.upgrade()
                    && ui.get_notice_title().is_empty()
                    && !ui.get_settings_open()
                    && !ui.get_mixer_open()
                    && !ui.get_spotify_open()
                    && !self.tour_running()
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
            // The gear of the Settings app.
            Target::BeelineSettings => SharedString::from("\u{E713}"),
            // A question mark.
            Target::Tour => SharedString::from("\u{E897}"),
            // Sliders.
            Target::Mixer => SharedString::from("\u{E9E9}"),
            // A speedometer.
            Target::SpeedTest => SharedString::from("\u{EC4A}"),
            // Notes next to a list.
            Target::Spotify => SharedString::from("\u{E90B}"),
            Target::Power(PowerAction::ShutDown) => SharedString::from("\u{E7E8}"),
            Target::Power(PowerAction::Restart) => SharedString::from("\u{E777}"),
            Target::Media(MediaKey::Previous) => SharedString::from("\u{E892}"),
            Target::Media(MediaKey::Play) => SharedString::from("\u{E768}"),
            Target::Media(MediaKey::Pause) => SharedString::from("\u{E769}"),
            Target::Media(MediaKey::Next) => SharedString::from("\u{E893}"),
            Target::App { .. } => SharedString::new(),
        };
        let icon = if glyph.is_empty() { self.icons.borrow().get(target.icon_id()).cloned() } else { None };
        Some(ResultRow {
            name: item.name.as_str().into(),
            detail: match target {
                Target::Settings { .. } => text::SETTINGS_DETAIL.into(),
                Target::BeelineSettings | Target::Tour | Target::Mixer | Target::SpeedTest | Target::Spotify => {
                    text::BEELINE_DETAIL.into()
                }
                Target::Power(_) => text::POWER_DETAIL.into(),
                Target::Media(_) => self.media_song(),
                Target::App { .. } => SharedString::new(),
            },
            has_icon: icon.is_some(),
            icon: icon.unwrap_or_default(),
            initial: item.name.chars().next().map(String::from).unwrap_or_default().into(),
            glyph,
            can_elevate: target.can_elevate(),
            note: SharedString::new(),
            action: match target {
                Target::Power(_) if self.confirming.get().is_some() => text::CONFIRM.into(),
                Target::Power(_) => text::CONTINUE.into(),
                Target::Media(key) => text::media_action(*key).into(),
                _ => text::OPEN.into(),
            },
        })
    }

    fn rows(&self) -> Vec<ResultRow> {
        let catalog = self.catalog.borrow();
        let found = self.results.borrow();
        found.iter().filter_map(|&position| self.row(&catalog, position)).chain(self.spotify_rows()).collect()
    }

    /// Re-renders the rows shown (new icons), keeping the selection.
    fn refresh_rows(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.state.get() != State::Open || (self.results.borrow().is_empty() && self.spotify_row_count() == 0) {
            return;
        }
        ui.set_results(ModelRc::new(VecModel::from(self.rows())));
    }

    /// Sets the panel height, animating both windows with the same timing.
    /// `exit`: the back-to-search easing.
    fn set_height(&self, height: f32, duration_ms: u32, exit: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        self.base_height.set(height);
        let strips = self.show_timer_strip(&ui) + self.show_media_strip(&ui);
        let height = match self.tour_height() {
            Some(fixed) if fixed == ui.get_panel_height() => return,
            Some(fixed) => fixed,
            None => height + strips,
        };
        let growing = height >= ui.get_panel_height();
        ui.set_height_duration(i64::from(duration_ms));
        ui.set_height_exit(exit);
        ui.set_panel_height(height);
        if let Some(host) = self.host.borrow().as_ref() {
            let motion = self.motion(duration_ms, if exit { EASE_BACK } else { EASE_STANDARD });
            host.animate_height(height, motion);
            // Clicks below the panel reach the windows underneath: the hit area
            // grows before the panel does and shrinks once it has.
            if growing || motion.duration_ms == 0 {
                host.set_hit_height(height);
            } else {
                slint::Timer::single_shot(Duration::from_millis(u64::from(motion.duration_ms)), move || {
                    with_app(|app| {
                        let current = app.ui.upgrade().map(|ui| ui.get_panel_height());
                        if current == Some(height)
                            && app.state.get() == State::Open
                            && let Some(host) = app.host.borrow().as_ref()
                        {
                            host.set_hit_height(height);
                        }
                    });
                });
            }
        }
    }

    fn update(&self, query: &str) {
        self.update_with(query, HEIGHT_MS, false);
    }

    /// Shows what `query` finds: a conversion, a calculation's answer, or
    /// apps and Settings pages.
    fn update_with(&self, query: &str, duration_ms: u32, exit: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        // The introduction shows something made-up there instead of results.
        let query = if self.tour_shows_sample() { "" } else { query };
        self.confirming.set(None);
        self.leave_spotify_search(&ui, query);
        if self.answer_speed(&ui, query, duration_ms, exit) {
            return;
        }
        if let Some(view) = self.answer_conversion(&ui, query) {
            // A conversion replaces the calculator's answer and the results.
            self.reset_timer_rows();
            self.calc.borrow_mut().answer = None;
            ui.set_hint(SharedString::new());
            self.results.borrow_mut().clear();
            ui.set_results(ModelRc::default());
            ui.set_selected(0);
            let (message, title, detail, height) = match view {
                ConversionView::Converted => ("", "", "", layout::conversion_height()),
                ConversionView::Loading { visible: true } => {
                    (text::RATES_LOADING, "", "", layout::panel_height(0, true, false))
                }
                ConversionView::Loading { visible: false } => ("", "", "", GEOMETRY.min_height),
                ConversionView::Unavailable => {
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
        if self.answer_timer(&ui, query, duration_ms, exit) {
            return;
        }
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
        let mut found = self.find(query);
        let songs = self.search_spotify(&ui, query, &mut found);
        *self.results.borrow_mut() = found;
        let rows = self.rows();
        let message = match () {
            () if query.trim().is_empty() || !rows.is_empty() => String::new(),
            () if songs => self.spotify_message().to_owned(),
            () => text::no_match(query.trim()),
        };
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
        let count = (self.results.borrow().len() + self.spotify_row_count()).max(self.timer_row_count()) as i32;
        if count > 0 {
            ui.set_selected((ui.get_selected() + delta).rem_euclid(count));
        }
    }

    fn activate(self: &Rc<Self>, index: i32, elevated: bool) {
        if self.tour_running() {
            return;
        }
        if let Some(confirming) = self.confirming.get() {
            self.confirm_power(confirming);
            return;
        }
        if self.repeat_speed() {
            return;
        }
        if self.activate_timer(index) {
            return;
        }
        // Enter on a calculation or a conversion copies the result.
        if self.copy_answer() || self.copy_conversion() {
            return;
        }
        if self.activate_spotify(index) {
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
        // Not recorded in the history: it should never climb to the top by itself.
        if let Target::Power(action) = target {
            self.ask_power(action, position);
            return;
        }
        if let Target::Media(key) = target {
            self.press_media(key);
            self.close();
            return;
        }
        let elevated = elevated && target.can_elevate();
        let query = ui.get_query().to_string();

        {
            let mut history = self.history.borrow_mut();
            history.record(&query, &id, now());
            self.history_writer.save(history.clone());
        }
        if target == Target::BeelineSettings {
            self.open_settings_view();
            return;
        }
        if target == Target::Tour {
            self.start_tour();
            return;
        }
        if target == Target::Mixer {
            self.open_mixer();
            return;
        }
        if target == Target::Spotify {
            self.open_spotify_view();
            return;
        }
        if target == Target::SpeedTest {
            ui.set_query(speed::QUERY.into());
            self.update(speed::QUERY);
            ui.invoke_focus_search(i32::try_from(speed::QUERY.len()).unwrap_or(i32::MAX));
            return;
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
                    Target::BeelineSettings
                    | Target::Tour
                    | Target::Mixer
                    | Target::SpeedTest
                    | Target::Spotify
                    | Target::Power(_)
                    | Target::Media(_) => Ok(()),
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
        logfile::log("an app couldn't be opened");
        if let Some(indexer) = self.indexer.borrow().as_ref() {
            indexer.refresh();
        }
        let Some(position) = self.catalog.borrow().position(id) else { return };
        let name = self.catalog.borrow().index.items()[position].name.clone();
        self.show(false);
        let Some(ui) = self.ui.upgrade() else { return };
        self.reset_speed(&ui);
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
