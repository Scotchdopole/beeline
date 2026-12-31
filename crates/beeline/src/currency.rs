//! Conversions in the search field: the answer at the end of the line and the row
//! with Swap; for currencies also the loading and offline states.

use std::time::{Duration, Instant};

use beeline_currency::{Currency, Rates, by_code, convert};
use slint::SharedString;

use crate::rates::RatesUpdate;
use crate::ui::SearchPanel;
use crate::{App, State, text, with_app};

/// "Loading rates" appears only when the wait is noticeable (design system).
const LOADING_DELAY: Duration = Duration::from_millis(400);

pub struct CurrencyState {
    /// Conversions without a target go here (a setting).
    pub home: &'static Currency,
    rates: Option<Rates>,
    /// A download is running, since this moment.
    fetching: Option<Instant>,
    /// The last download failed: saved rates are labelled as offline.
    offline: bool,
    /// The result of the conversion shown, for Enter.
    copy: Option<String>,
    /// The query reversed, for Swap.
    swapped: Option<String>,
}

/// What a conversion query shows under the search field.
pub enum ConversionView {
    /// The row with the rate and Swap.
    Converted,
    /// No rates yet, downloading; the message appears after a short delay.
    Loading { visible: bool },
    /// No rates saved and none could be downloaded.
    Unavailable,
}

impl Default for CurrencyState {
    fn default() -> Self {
        Self {
            home: by_code("EUR").unwrap_or(&beeline_currency::CURRENCIES[0]),
            rates: None,
            fetching: None,
            offline: false,
            copy: None,
            swapped: None,
        }
    }
}

impl App {
    /// Shows the conversion `query` asks for. `None` (with the conversion cleared)
    /// when it isn't one, so the calculator and the search get their turn.
    pub(crate) fn answer_conversion(&self, ui: &SearchPanel, query: &str) -> Option<ConversionView> {
        // Units first: "10 ft" is a length, "10 Ft" an amount in forints.
        if let Some(found) = self.conversion(query) {
            ui.set_answer(format!("= {}", found.answer).into());
            ui.set_rate_line(found.line.into());
            ui.set_rate_source(found.detail.into());
            ui.set_conversion(true);
            let mut state = self.currency.borrow_mut();
            state.copy = Some(found.copy);
            state.swapped = Some(found.swapped);
            return Some(ConversionView::Converted);
        }
        let view = self.currency_view(ui, query);
        if !matches!(view, Some(ConversionView::Converted)) {
            let mut state = self.currency.borrow_mut();
            state.copy = None;
            state.swapped = None;
            ui.set_conversion(false);
            if view.is_some() {
                ui.set_answer(SharedString::new());
            }
        }
        view
    }

    fn currency_view(&self, ui: &SearchPanel, query: &str) -> Option<ConversionView> {
        let parsed = beeline_currency::parse(query)?;
        let home = self.currency.borrow().home;
        if parsed.to.unwrap_or(home) == parsed.from {
            return None;
        }
        let mut state = self.currency.borrow_mut();
        let Some(rates) = &state.rates else {
            return match state.fetching {
                Some(started) => {
                    let waited = started.elapsed();
                    if waited < LOADING_DELAY {
                        // Look again once the delay is over.
                        slint::Timer::single_shot(LOADING_DELAY - waited, || with_app(|app| app.refresh_conversion()));
                    }
                    Some(ConversionView::Loading { visible: waited >= LOADING_DELAY })
                }
                None => Some(ConversionView::Unavailable),
            };
        };
        let conversion = convert(&parsed, rates, home)?;
        let source = text::rate_source(&rates.date().to_string(), state.offline);
        ui.set_answer(format!("= {}", conversion.answer(&self.number_format)).into());
        ui.set_rate_line(conversion.rate_line(&self.number_format).into());
        ui.set_rate_source(source.into());
        ui.set_conversion(true);
        state.swapped = Some(parsed.swapped_text(conversion.to));
        state.copy = Some(conversion.copy_text(&self.number_format));
        Some(ConversionView::Converted)
    }

    /// Enter on a conversion: copies the result. `false` if there is none.
    pub(crate) fn copy_conversion(&self) -> bool {
        let Some(copy) = self.currency.borrow().copy.clone() else { return false };
        if self.copy(&copy)
            && let Some(ui) = self.ui.upgrade()
        {
            ui.set_answer(text::COPIED.into());
        }
        true
    }

    /// Swap button or Tab: reverses the conversion. The new values fade in (240 ms).
    pub(crate) fn swap_conversion(&self) {
        if self.tour_running() {
            return;
        }
        let Some(swapped) = self.currency.borrow().swapped.clone() else { return };
        let Some(ui) = self.ui.upgrade() else { return };
        self.log(&format!("swapped to {swapped}"));
        ui.set_swap_fade(true);
        ui.set_answer(SharedString::new());
        ui.set_query(swapped.as_str().into());
        // Next turn: the new answer is created (and fades in) and the row fades back.
        slint::Timer::single_shot(Duration::ZERO, move || {
            with_app(|app| {
                app.update(&swapped);
                if let Some(ui) = app.ui.upgrade() {
                    ui.set_swap_fade(false);
                    let end = i32::try_from(swapped.len()).unwrap_or(i32::MAX);
                    ui.invoke_focus_search(end);
                }
            });
        });
    }

    /// New rates, a download starting or failing.
    pub(crate) fn apply_rates(&self, update: RatesUpdate) {
        {
            let mut state = self.currency.borrow_mut();
            match update {
                RatesUpdate::Rates(rates) => {
                    self.log(&format!("rates from {}", rates.date()));
                    crate::logfile::log(&format!("exchange rates from {}", rates.date()));
                    state.rates = Some(rates);
                    state.fetching = None;
                    state.offline = false;
                }
                RatesUpdate::Fetching => {
                    self.log("downloading rates");
                    state.fetching = Some(Instant::now());
                }
                RatesUpdate::Failed => {
                    self.log("rates download failed");
                    crate::logfile::log("exchange rates download failed");
                    state.fetching = None;
                    state.offline = true;
                }
            }
        }
        self.refresh_conversion();
    }

    /// Shows a currency conversion in the search field again (new rates, loading delay over).
    fn refresh_conversion(&self) {
        if self.state.get() != State::Open || self.calc.borrow().open {
            return;
        }
        let Some(ui) = self.ui.upgrade() else { return };
        if ui.get_settings_open() || ui.get_mixer_open() || ui.get_spotify_open() {
            return;
        }
        let query = ui.get_query();
        // Not over a launch failure; the no-rates notice is ours to replace.
        let ours = ui.get_notice_title().is_empty() || ui.get_notice_offline();
        if ours && beeline_currency::parse(&query).is_some() {
            self.update(&query);
        }
    }

    pub(crate) fn reset_conversion(&self, ui: &SearchPanel) {
        let mut state = self.currency.borrow_mut();
        state.copy = None;
        state.swapped = None;
        ui.set_conversion(false);
        ui.set_swap_fade(false);
    }
}
