//! "Shut down" and "Restart" in the results. The first Enter asks, a second one
//! confirms; typing, Esc or closing the panel takes it back.

use std::rc::Rc;
use std::time::{Duration, Instant};

use beeline_platform::PowerAction;
use slint::{ModelRc, SharedString, VecModel};

use crate::catalog::Target;
use crate::{App, HEIGHT_MS, State, layout, logfile, on_ui, text};

/// A confirmation sooner than this is the second half of a double-click.
const CONFIRM_AFTER: Duration = Duration::from_millis(500);

#[derive(Clone, Copy)]
pub struct Confirming {
    pub action: PowerAction,
    since: Instant,
}

impl App {
    /// Shows only this result, with the question under it.
    pub(crate) fn ask_power(&self, action: PowerAction, position: usize) {
        let Some(ui) = self.ui.upgrade() else { return };
        self.confirming.set(Some(Confirming { action, since: Instant::now() }));
        *self.results.borrow_mut() = vec![position];
        ui.set_results(ModelRc::new(VecModel::from(self.rows())));
        ui.set_selected(0);
        let (title, detail) = text::power_question(action);
        ui.set_notice_title(title.into());
        ui.set_notice_detail(detail.into());
        self.log(&format!("asking to confirm {action:?}"));
        self.set_height(layout::panel_height(1, false, true), HEIGHT_MS, false);
    }

    /// Enter or a click while the question shows.
    pub(crate) fn confirm_power(self: &Rc<Self>, confirming: Confirming) {
        if self.state.get() != State::Open || confirming.since.elapsed() < CONFIRM_AFTER {
            return;
        }
        let action = confirming.action;
        self.confirming.set(None);
        self.close();
        logfile::log(&format!("{action:?} confirmed"));
        // A development build only says what it would do.
        if cfg!(debug_assertions) {
            self.log(&format!("debug build: {action:?} not carried out"));
            return;
        }
        let started = std::thread::Builder::new().name("beeline-power".into()).spawn(move || {
            if beeline_platform::power(action).is_err() {
                on_ui(move |app| app.power_failed(action));
            }
        });
        if started.is_err() {
            self.power_failed(action);
        }
    }

    /// Esc: takes the question back; without one, closes the panel.
    pub(crate) fn dismiss(self: &Rc<Self>) {
        if self.confirming.take().is_some()
            && let Some(ui) = self.ui.upgrade()
        {
            self.update(&ui.get_query());
            return;
        }
        if self.ui.upgrade().is_some_and(|ui| ui.get_media_open()) {
            self.open_media(false);
            return;
        }
        self.close();
    }

    /// The app list changed: the row in question may have moved in it.
    pub(crate) fn relocate_power(&self) {
        let Some(confirming) = self.confirming.get() else { return };
        let position = self.catalog.borrow().targets.iter().position(|t| *t == Target::Power(confirming.action));
        *self.results.borrow_mut() = position.into_iter().collect();
    }

    fn power_failed(self: &Rc<Self>, action: PowerAction) {
        logfile::log(&format!("{action:?} refused by Windows"));
        self.show(false);
        let Some(ui) = self.ui.upgrade() else { return };
        self.reset_speed(&ui);
        ui.set_message(SharedString::new());
        ui.set_notice_title(text::power_failed(action).into());
        ui.set_notice_detail(text::POWER_FAILED_DETAIL.into());
        self.set_height(layout::panel_height(0, false, true), HEIGHT_MS, false);
    }
}
