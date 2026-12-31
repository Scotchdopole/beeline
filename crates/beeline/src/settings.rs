//! The settings view: Windows key, Start with Windows, home currency, media controls, Spotify,
//! cover glow, living timeline, update check.

use std::rc::Rc;
use std::time::Duration;

use beeline_currency::{CURRENCIES, by_code};
use beeline_platform::{autostart_enabled, set_autostart};
use slint::SharedString;

use crate::{App, BACK_MS, EXPAND_MS, State, layout, logfile, on_ui, text, with_app};

impl App {
    /// Opens the settings view (tray menu or the "Beeline settings" result).
    pub(crate) fn open_settings_view(self: &Rc<Self>) {
        if self.state.get() != State::Open {
            self.show(false);
        }
        let Some(ui) = self.ui.upgrade() else { return };
        // Going back repeats the search: an example of the introduction, or a speed test,
        // must not start for real by that.
        if ui.get_tour_open() || ui.get_speed_open() {
            ui.set_query(SharedString::new());
        }
        self.stop_tour();
        self.stop_mixer(&ui);
        ui.set_spotify_open(false);
        if self.calc.borrow().open {
            self.reset_calculator(&ui);
        }
        self.reset_conversion(&ui);
        self.reset_speed(&ui);
        ui.set_winkey_on(self.config.borrow().windows_key);
        ui.set_autostart_on(self.autostart.get());
        ui.set_home_currency(self.config.borrow().home_currency.as_str().into());
        self.show_media_setting(&ui);
        ui.set_settings_note(SharedString::new());
        ui.set_settings_row(0);
        ui.set_settings_open(true);
        self.log("settings opened");
        self.set_height(layout::settings_height(), EXPAND_MS, false);
        // Next turn: Slint ignores focus for an item that only just became visible.
        slint::Timer::single_shot(Duration::ZERO, || {
            with_app(|app| {
                if let Some(ui) = app.ui.upgrade() {
                    ui.invoke_focus_settings();
                }
            });
        });
        self.check_autostart();
    }

    pub(crate) fn settings_back(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_settings_open(false);
        let query = ui.get_query();
        self.update_with(&query, BACK_MS, true);
        let end = i32::try_from(query.len()).unwrap_or(i32::MAX);
        slint::Timer::single_shot(Duration::ZERO, move || {
            with_app(|app| {
                if let Some(ui) = app.ui.upgrade() {
                    ui.invoke_focus_search(end);
                }
            });
        });
    }

    pub(crate) fn toggle_winkey(&self) {
        let on = !self.config.borrow().windows_key;
        if let Some(listener) = self.listener.borrow().as_ref() {
            listener.set_winkey_paused(!on);
        }
        self.winkey_changed(on);
    }

    /// The Windows-key setting changed here or in the tray menu.
    pub(crate) fn winkey_changed(&self, on: bool) {
        self.config.borrow_mut().windows_key = on;
        self.config_writer.save(self.config.borrow().clone());
        if let Some(ui) = self.ui.upgrade() {
            ui.set_winkey_on(on);
        }
        logfile::log(if on { "Windows key on" } else { "Windows key paused" });
    }

    pub(crate) fn toggle_autostart(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let enabled = !ui.get_autostart_on();
        // Shown at once; put back if Windows refuses the change.
        ui.set_autostart_on(enabled);
        ui.set_settings_note(SharedString::new());
        let started = std::thread::Builder::new().name("beeline-autostart".into()).spawn(move || {
            let result = set_autostart(enabled);
            on_ui(move |app| app.autostart_changed(enabled, result.is_ok()));
        });
        if started.is_err() {
            self.autostart_changed(enabled, false);
        }
    }

    fn autostart_changed(&self, enabled: bool, done: bool) {
        let now = if done { enabled } else { !enabled };
        self.autostart.set(now);
        logfile::log(&format!("start with Windows {}{}", if enabled { "on" } else { "off" }, if done { "" } else { " failed" }));
        if let Some(ui) = self.ui.upgrade() {
            ui.set_autostart_on(now);
            if !done {
                ui.set_settings_note(text::AUTOSTART_FAILED.into());
            }
        }
    }

    /// Reads the sign-in entry off the UI thread (it can be changed elsewhere, e.g. in Task Manager).
    pub(crate) fn check_autostart(&self) {
        let _ = std::thread::Builder::new().name("beeline-autostart".into()).spawn(|| {
            let enabled = autostart_enabled();
            on_ui(move |app| {
                app.autostart.set(enabled);
                if let Some(ui) = app.ui.upgrade() {
                    ui.set_autostart_on(enabled);
                }
            });
        });
    }

    pub(crate) fn step_currency(&self, delta: i32) {
        let current = self.config.borrow().home_currency.clone();
        let position = CURRENCIES.iter().position(|c| c.code == current).unwrap_or(0) as i32;
        let next = (position + delta).rem_euclid(CURRENCIES.len() as i32) as usize;
        let Some(currency) = CURRENCIES.get(next) else { return };
        self.set_home_currency(currency.code);
        self.config_writer.save(self.config.borrow().clone());
        if let Some(ui) = self.ui.upgrade() {
            ui.set_home_currency(currency.code.into());
        }
    }

    /// Uses `code` as the home currency (unknown codes are ignored).
    pub(crate) fn set_home_currency(&self, code: &str) {
        if let Some(currency) = by_code(code) {
            self.config.borrow_mut().home_currency = currency.code.to_owned();
            self.currency.borrow_mut().home = currency;
        }
    }
}

impl App {
    pub(crate) fn toggle_updates(&self) {
        let on = !self.config.borrow().check_updates;
        self.config.borrow_mut().check_updates = on;
        self.config_writer.save(self.config.borrow().clone());
        if let Some(updates) = self.updates.borrow().as_ref() {
            updates.switch(on);
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_updates_on(on);
            if !on {
                ui.set_update_version(SharedString::new());
            }
        }
        logfile::log(if on { "update check on" } else { "update check off" });
    }

    /// The update thread found a newer version.
    pub(crate) fn update_found(&self, found: crate::updates::UpdateFound) {
        if !self.config.borrow().check_updates {
            return;
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_update_version(found.version.as_str().into());
        }
        if found.notify {
            logfile::log(&format!("version {} is available", found.version));
            if let Some(listener) = self.listener.borrow().as_ref() {
                listener.notify_update();
            }
        }
    }

    /// Opens the latest release on GitHub (the browser takes over; the panel closes).
    pub(crate) fn open_release_page(self: &Rc<Self>) {
        let Some(url) = crate::updates::releases_page() else { return };
        let _ = std::thread::Builder::new().name("beeline-launch".into()).spawn(move || {
            if let Ok(com) = beeline_platform::ComApartment::new() {
                beeline_platform::open_github_page(&com, &url);
            }
        });
        self.close();
    }
}
