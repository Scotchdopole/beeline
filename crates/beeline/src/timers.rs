//! Timers: `timer 10m` offers to start one, `timer` lists the running ones. While
//! any run, they also show under the search field, whatever is being typed. At the
//! end Beeline shows a notification and plays Windows' alarm sound. Timers live as
//! long as Beeline runs; they are not written to disk.

use std::rc::Rc;
use std::time::{Duration, Instant};

use beeline_convert::time_text;
use slint::{Model, ModelRc, SharedString, VecModel};

use crate::convert::now_minutes;
use crate::ui::{ResultRow, SearchPanel};
use crate::{App, GEOMETRY, HEIGHT_MS, State, layout, text, with_app};

const MAX_SECONDS: u64 = 99 * 3600;
/// Longest wait between two looks at the timers. Windows' waits stand still while
/// the PC sleeps; the clock behind `Instant` doesn't.
const LOOK_EVERY: Duration = Duration::from_secs(30);
/// How often the shown times are brought up to date: often enough that no second is
/// skipped. Nothing is redrawn while the text stays the same.
const TICK: Duration = Duration::from_millis(250);
/// Most timers side by side under the search field.
const MAX_IN_STRIP: usize = 5;
/// Pictogram: a stopwatch.
const GLYPH: &str = "\u{E916}";

/// What a query says about timers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Query {
    /// `timer`
    List,
    /// `timer 10m`
    Start(u64),
    /// `timer 10`, on the way to a length.
    Unfinished,
    TooLong,
}

struct Running {
    seconds: u64,
    ends: Instant,
}

/// A row shown for a timer query.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Start(u64),
    /// Enter cancels it.
    Running(Instant),
}

#[derive(Default)]
pub struct Timers {
    /// The one ending first comes first.
    running: Vec<Running>,
    rows: Vec<Row>,
    /// Goes off when the next timer ends.
    alarm: slint::Timer,
    /// Counts the remaining time down while the panel shows any.
    ticker: slint::Timer,
}

fn parse(query: &str) -> Option<Query> {
    let query = query.trim().to_lowercase();
    let rest = query.strip_prefix("timers").or_else(|| query.strip_prefix("timer"))?;
    let length = rest.trim_start();
    if length.is_empty() {
        return Some(Query::List);
    }
    // "timer app" is a search; so is "timerx".
    if !length.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    Some(match seconds(length) {
        Some(0) | None => Query::Unfinished,
        Some(seconds) if seconds > MAX_SECONDS => Query::TooLong,
        Some(seconds) => Query::Start(seconds),
    })
}

/// `10m`, `90 sec`, `1.5h`, `1h 30m` in seconds.
fn seconds(text: &str) -> Option<u64> {
    let mut rest = text;
    let mut total = 0.0;
    while !rest.is_empty() {
        let number = rest.find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ',')).unwrap_or(rest.len());
        let value: f64 = rest[..number].replace(',', ".").parse().ok()?;
        rest = rest[number..].trim_start();
        let unit = rest.find(|c: char| !c.is_alphabetic()).unwrap_or(rest.len());
        total += value
            * match &rest[..unit] {
                "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
                "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
                "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
                _ => return None,
            };
        rest = rest[unit..].trim_start();
    }
    // A number too large for u64 becomes the largest one, which is "too long".
    Some(total.round() as u64)
}

/// `7:32`, `1:05:00`.
pub(crate) fn countdown(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

/// Counts 10:00 … 0:01, not 9:59 … 0:00.
fn time_left(ends: Instant, now: Instant) -> String {
    countdown(ends.saturating_duration_since(now).as_millis().div_ceil(1000) as u64)
}

impl App {
    /// Shows what a timer query asks for. `false` when `query` isn't one, so the
    /// search goes on.
    pub(crate) fn answer_timer(&self, ui: &SearchPanel, query: &str, duration_ms: u32, exit: bool) -> bool {
        let rows = match parse(query) {
            Some(Query::Start(seconds)) => vec![Row::Start(seconds)],
            Some(Query::List) => self.running_rows(),
            _ => Vec::new(),
        };
        let message = match parse(query) {
            // Apps with "timer" in their name still come first.
            Some(Query::List) if rows.is_empty() && self.has_timer_apps() => "",
            Some(Query::List | Query::Unfinished) if rows.is_empty() => text::TIMER_HINT,
            Some(Query::TooLong) => text::TIMER_TOO_LONG,
            _ => "",
        };
        let shown = !rows.is_empty();
        self.timers.borrow_mut().rows = rows;
        if !shown && message.is_empty() {
            return false;
        }
        self.calc.borrow_mut().answer = None;
        ui.set_answer(SharedString::new());
        ui.set_hint(SharedString::new());
        self.results.borrow_mut().clear();
        ui.set_message(message.into());
        ui.set_notice_title(SharedString::new());
        ui.set_notice_detail(SharedString::new());
        ui.set_selected(0);
        let rows = self.timer_rows();
        let height = layout::panel_height(rows.len(), !message.is_empty(), false);
        ui.set_results(ModelRc::new(VecModel::from(rows)));
        self.set_height(height.max(GEOMETRY.min_height), duration_ms, exit);
        true
    }

    pub(crate) fn timer_row_count(&self) -> usize {
        self.timers.borrow().rows.len()
    }

    /// Enter on a timer row: starts or cancels. `false` if no timer row shows.
    pub(crate) fn activate_timer(self: &Rc<Self>, index: i32) -> bool {
        if self.timer_row_count() == 0 {
            return false;
        }
        let row = usize::try_from(index).ok().and_then(|i| self.timers.borrow().rows.get(i).copied());
        match row {
            Some(Row::Start(seconds)) => {
                self.start_timer(seconds);
                self.close();
            }
            Some(Row::Running(ends)) => {
                self.timers.borrow_mut().running.retain(|timer| timer.ends != ends);
                self.log("timer cancelled");
                if let Some(ui) = self.ui.upgrade() {
                    self.update(&ui.get_query());
                }
            }
            None => {}
        }
        true
    }

    /// The panel closes or shows something else.
    pub(crate) fn reset_timer_rows(&self) {
        self.timers.borrow_mut().rows.clear();
    }

    /// Brings the running timers under the search field up to date and returns the
    /// height they take. Not shown where there is no search field (calculator,
    /// settings), in the introduction, or while the list of timers shows them anyway.
    pub(crate) fn show_timer_strip(&self, ui: &SearchPanel) -> f32 {
        let (left, note) = {
            let timers = self.timers.borrow();
            let listed = timers.rows.iter().any(|row| matches!(row, Row::Running(_)));
            if listed || ui.get_settings_open() || ui.get_calc_open() || ui.get_mixer_open() || ui.get_spotify_open() || self.tour_running() {
                (Vec::new(), String::new())
            } else {
                let now = Instant::now();
                let left: Vec<SharedString> =
                    timers.running.iter().take(MAX_IN_STRIP).map(|timer| time_left(timer.ends, now).into()).collect();
                let note = match timers.running.as_slice() {
                    [only] => text::timer_name(only.seconds),
                    more if more.len() > MAX_IN_STRIP => text::more_timers(more.len() - MAX_IN_STRIP),
                    _ => String::new(),
                };
                (left, note)
            }
        };
        let height = if left.is_empty() { 0.0 } else { layout::TIMER_STRIP };
        if !ui.get_timers_left().iter().eq(left.iter().cloned()) {
            ui.set_timers_left(ModelRc::new(VecModel::from(left)));
        }
        ui.set_timers_note(note.into());
        let timers = self.timers.borrow();
        if !timers.ticker.running() && !(timers.running.is_empty() && timers.rows.is_empty()) {
            timers.ticker.start(slint::TimerMode::Repeated, TICK, || with_app(|app| app.tick_timers()));
        }
        height
    }

    /// A click on the timers under the search field: the list, where Enter cancels one.
    pub(crate) fn list_timers(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_query("timer".into());
        self.update("timer");
        ui.invoke_focus_search(5);
    }

    fn start_timer(&self, seconds: u64) {
        let ends = Instant::now() + Duration::from_secs(seconds);
        {
            let mut timers = self.timers.borrow_mut();
            timers.running.push(Running { seconds, ends });
            timers.running.sort_by_key(|timer| timer.ends);
        }
        self.log(&format!("timer started: {seconds} s"));
        self.look_again();
    }

    /// Looks at the timers again when the next one ends.
    fn look_again(&self) {
        let Some(ends) = self.timers.borrow().running.first().map(|timer| timer.ends) else { return };
        let wait = ends.saturating_duration_since(Instant::now()).min(LOOK_EVERY);
        let once = slint::TimerMode::SingleShot;
        self.timers.borrow().alarm.start(once, wait, || with_app(|app| app.finish_timers()));
    }

    fn finish_timers(&self) {
        let now = Instant::now();
        let ended: Vec<u64> = {
            let mut timers = self.timers.borrow_mut();
            let count = timers.running.iter().take_while(|timer| timer.ends <= now).count();
            timers.running.drain(..count).map(|timer| timer.seconds).collect()
        };
        for &seconds in &ended {
            self.log(&format!("timer finished: {seconds} s"));
            if let Some(listener) = self.listener.borrow().as_ref() {
                listener.notify_alarm(text::TIMER_FINISHED, &text::timer_ended(seconds));
            }
        }
        if !ended.is_empty() {
            let _ = std::thread::Builder::new().name("beeline-alarm".into()).spawn(beeline_platform::play_alarm);
            self.tick_timers();
        }
        self.look_again();
    }

    /// While the panel shows timers, and when one ends.
    fn tick_timers(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let none = self.timer_row_count() == 0 && self.timers.borrow().running.is_empty();
        if self.state.get() != State::Open || none {
            self.timers.borrow().ticker.stop();
        }
        if self.state.get() != State::Open {
            return;
        }
        if parse(&ui.get_query()) == Some(Query::List) && self.running_rows() != self.timers.borrow().rows {
            // One ended: the list gets shorter.
            self.update(&ui.get_query());
            return;
        }
        if self.timer_row_count() > 0 {
            let rows = self.timer_rows();
            let same = |(old, new): (ResultRow, &ResultRow)| old.name == new.name && old.detail == new.detail;
            if !ui.get_results().iter().zip(&rows).all(same) {
                ui.set_results(ModelRc::new(VecModel::from(rows)));
            }
        }
        // The last timer ended (or the first one started): the panel gets lower or taller.
        let shown = ui.get_timers_left().row_count() > 0;
        if shown != (self.show_timer_strip(&ui) > 0.0) {
            self.set_height(self.base_height.get(), HEIGHT_MS, false);
        }
    }

    fn running_rows(&self) -> Vec<Row> {
        self.timers.borrow().running.iter().take(layout::MAX_RESULTS).map(|timer| Row::Running(timer.ends)).collect()
    }

    fn timer_rows(&self) -> Vec<ResultRow> {
        let timers = self.timers.borrow();
        let now = Instant::now();
        let row = |name: String, detail: String, action: &str| ResultRow {
            name: name.into(),
            detail: detail.into(),
            glyph: GLYPH.into(),
            action: action.into(),
            ..Default::default()
        };
        timers
            .rows
            .iter()
            .filter_map(|shown| match shown {
                Row::Start(seconds) => {
                    let detail = self.end_time(Duration::from_secs(*seconds)).map(|end| text::timer_ends(&end));
                    Some(row(text::timer_name(*seconds), detail.unwrap_or_default(), text::START))
                }
                Row::Running(ends) => {
                    let timer = timers.running.iter().find(|timer| timer.ends == *ends)?;
                    let name = text::timer_left(&time_left(*ends, now));
                    Some(row(name, text::timer_name(timer.seconds), text::CANCEL))
                }
            })
            .collect()
    }

    /// The time of day `after` from now, once the PC's time zone is known.
    fn end_time(&self, after: Duration) -> Option<String> {
        let utc = now_minutes(after);
        let offset = self.time_zones.borrow().as_ref()?.offset(None, utc)?;
        Some(time_text(utc + offset, self.twelve_hour))
    }

    fn has_timer_apps(&self) -> bool {
        self.catalog.borrow().index.items().iter().any(|item| item.name.to_lowercase().contains("timer"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lengths() {
        for (query, seconds) in [
            ("timer 10m", 600),
            ("timer 10s", 10),
            ("timer 10h", 36_000),
            ("Timer 10 min", 600),
            ("timer10m", 600),
            ("timer 1h30m", 5400),
            ("timer 1h 30 min 5 s", 5405),
            ("timer 1.5h", 5400),
            ("timer 1,5 hours", 5400),
            ("timer 99h", 356_400),
        ] {
            assert_eq!(parse(query), Some(Query::Start(seconds)), "{query}");
        }
        for query in ["timer 10", "timer 10x", "timer 0s", "timer 1h 30", "timer 1.2.3m"] {
            assert_eq!(parse(query), Some(Query::Unfinished), "{query}");
        }
        for query in ["timer 100h", "timer 99999999999999999999999h"] {
            assert_eq!(parse(query), Some(Query::TooLong), "{query}");
        }
        assert_eq!(parse(" timer "), Some(Query::List));
        assert_eq!(parse("timers"), Some(Query::List));
        for query in ["", "time", "timer app", "timerx", "egg timer", "10m"] {
            assert_eq!(parse(query), None, "{query}");
        }
    }

    #[test]
    fn writes_lengths() {
        assert_eq!(countdown(452), "7:32");
        assert_eq!(countdown(5), "0:05");
        assert_eq!(countdown(3900), "1:05:00");
        assert_eq!(text::timer_name(600), "Timer for 10 minutes");
        assert_eq!(text::timer_name(5401), "Timer for 1 hour 30 minutes 1 second");
    }
}
