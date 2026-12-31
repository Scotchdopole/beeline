//! The introduction on the first launch: the panel shows what it can do by typing
//! examples into its own search field, with a caption underneath. The results are
//! real, but nothing in it can be opened, copied or shut down. "How to use Beeline"
//! (or "tutorial") in the search shows it again.

use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ModelRc, SharedString, VecModel};

use crate::{App, EXPAND_MS, GEOMETRY, HEIGHT_MS, ResultRow, State, layout, text, with_app};

const FIRST_LETTER: Duration = Duration::from_millis(600);
const LETTER: Duration = Duration::from_millis(75);
/// How long an example stays before the next one is typed.
const READ: Duration = Duration::from_millis(2600);
/// On screen this long, the introduction counts as seen. Another window may take the
/// focus right after the first start, which closes the panel.
const SEEN: Duration = Duration::from_secs(3);

/// A note, in Windows' icon font.
const NOTE: &str = "\u{E8D6}";

/// What fills the panel between the search field and the caption.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Body {
    /// The keys that open Beeline.
    Keys,
    /// The best result only: what else there is depends on the PC.
    Result,
    /// Only the field, with the answer at its end.
    Field,
    Conversion,
    /// A made-up speed test: a real one would use data nobody asked for.
    Speed,
    /// The empty field with the song under it: the real one, or a sample.
    Song,
    /// Made-up songs, as if Spotify were connected.
    Spotify,
    /// The bars of a sample mixer under the field.
    Mixer,
}

struct Step {
    body: Body,
    /// The results change with every letter. Elsewhere they wait for the whole example:
    /// half an expression finds other things.
    live: bool,
    examples: &'static [&'static str],
}

/// In the order of `text::TOUR`.
const STEPS: [Step; text::TOUR.len()] = [
    Step { body: Body::Keys, live: false, examples: &[] },
    Step { body: Body::Result, live: true, examples: &["calc", "display", "wallpaper"] },
    Step { body: Body::Field, live: false, examples: &["25 * (8 + 2)", "200 + 15%", "sqrt(2)"] },
    Step { body: Body::Conversion, live: false, examples: &["10 km to mi", "100 USD to CZK", "3pm London to Tokyo", "255 to hex"] },
    Step { body: Body::Result, live: false, examples: &["timer 10m", "restart", "shut down"] },
    Step { body: Body::Speed, live: false, examples: &[crate::speed::QUERY] },
    Step { body: Body::Song, live: false, examples: &[] },
    Step { body: Body::Spotify, live: false, examples: &["play your song"] },
    Step { body: Body::Mixer, live: false, examples: &["mixer"] },
    Step { body: Body::Result, live: true, examples: &["beeline settings"] },
];

#[derive(Default)]
pub struct Tour {
    /// The step showing; `None` when there is no tour.
    step: Option<usize>,
    example: usize,
    /// Letters of the example typed so far.
    typed: usize,
    started: Option<Instant>,
    timer: slint::Timer,
}

fn step(index: usize) -> &'static Step {
    &STEPS[index.min(STEPS.len() - 1)]
}

fn sample_songs() -> Vec<ResultRow> {
    text::TOUR_SPOTIFY
        .iter()
        .map(|&(name, detail, length)| ResultRow {
            name: name.into(),
            detail: detail.into(),
            glyph: NOTE.into(),
            note: length.into(),
            action: text::PLAY.into(),
            ..Default::default()
        })
        .collect()
}

impl App {
    pub(crate) fn tour_running(&self) -> bool {
        self.tour.borrow().step.is_some()
    }

    /// The panel's height during the tour: it depends on the step alone, so the
    /// caption stays where it is while the examples change.
    pub(crate) fn tour_height(&self) -> Option<f32> {
        let step = step(self.tour.borrow().step?);
        let body = match step.body {
            Body::Keys => layout::TOUR_KEYS,
            Body::Result => layout::panel_height(1, false, false),
            Body::Field => GEOMETRY.min_height,
            Body::Conversion => layout::conversion_height(),
            Body::Speed => layout::speed_height(),
            Body::Song => GEOMETRY.min_height + layout::MEDIA_STRIP,
            Body::Spotify => layout::panel_height(text::TOUR_SPOTIFY.len(), false, false),
            Body::Mixer => layout::TOUR_MIXER,
        };
        Some(body + layout::TOUR_CAPTION)
    }

    /// The step about media: the only one with a song in it.
    pub(crate) fn tour_shows_song(&self) -> bool {
        self.tour.borrow().step.is_some_and(|index| step(index).body == Body::Song)
    }

    /// The steps with something made-up in place of what the example would find.
    pub(crate) fn tour_shows_sample(&self) -> bool {
        self.tour.borrow().step.is_some_and(|index| matches!(step(index).body, Body::Mixer | Body::Speed | Body::Spotify))
    }

    /// Most results shown at once.
    pub(crate) fn result_limit(&self) -> usize {
        match self.tour.borrow().step.map(|index| step(index).body) {
            Some(Body::Result) => 1,
            _ => layout::MAX_RESULTS,
        }
    }

    pub(crate) fn start_tour(self: &Rc<Self>) {
        if self.state.get() != State::Open {
            self.show(false);
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_spotify_open(false);
        }
        self.log("tour started");
        self.tour.borrow_mut().started = Some(Instant::now());
        self.show_step(0);
    }

    fn show_step(&self, index: usize) {
        let Some(ui) = self.ui.upgrade() else { return };
        {
            let mut tour = self.tour.borrow_mut();
            tour.step = Some(index);
            tour.example = 0;
            tour.typed = 0;
        }
        let winkey = self.config.borrow().windows_key;
        let (title, detail) = match index {
            0 if !winkey => text::TOUR_WITHOUT_WINKEY,
            _ => text::TOUR[index.min(text::TOUR.len() - 1)],
        };
        ui.set_tour_open(true);
        ui.set_tour_keys(step(index).body == Body::Keys);
        ui.set_tour_speed(step(index).body == Body::Speed);
        ui.set_tour_mixer(step(index).body == Body::Mixer);
        ui.set_tour_title(title.into());
        ui.set_tour_detail(detail.into());
        ui.set_tour_progress(text::tour_progress(index + 1, STEPS.len()).into());
        ui.set_tour_last(index + 1 == STEPS.len());
        self.clear_example();
        self.set_height(GEOMETRY.min_height, EXPAND_MS, false);
        self.type_after(FIRST_LETTER);
    }

    fn clear_example(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_query(SharedString::new());
        ui.set_results(ModelRc::default());
        self.update("");
        ui.invoke_focus_search(0);
    }

    fn type_after(&self, wait: Duration) {
        let once = slint::TimerMode::SingleShot;
        self.tour.borrow().timer.start(once, wait, || with_app(|app| app.type_example()));
    }

    /// Types the next letter; after the last one shows the result, and later goes on
    /// to the next example.
    fn type_example(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let (index, example, typed) = {
            let tour = self.tour.borrow();
            let Some(index) = tour.step else { return };
            (index, tour.example, tour.typed)
        };
        let step = step(index);
        let Some(&whole) = step.examples.get(example) else { return };
        let length = whole.chars().count();
        if typed == length {
            // Read long enough: the next example, if there is another one.
            if step.examples.len() > 1 {
                {
                    let mut tour = self.tour.borrow_mut();
                    tour.example = (example + 1) % step.examples.len();
                    tour.typed = 0;
                }
                self.clear_example();
                self.type_after(FIRST_LETTER / 2);
            }
            return;
        }
        // Without animations the example appears at once.
        let typed = if self.prefs.animations { typed + 1 } else { length };
        self.tour.borrow_mut().typed = typed;
        let part: String = whole.chars().take(typed).collect();
        ui.set_query(part.as_str().into());
        ui.invoke_focus_search(i32::try_from(part.len()).unwrap_or(i32::MAX));
        if typed == length || step.live {
            self.update(&part);
        }
        if typed == length && step.body == Body::Spotify {
            ui.set_results(ModelRc::new(VecModel::from(sample_songs())));
        }
        self.type_after(if typed == length { READ } else { LETTER });
    }

    /// Enter, → or "Next"; after the last step the tour ends.
    pub(crate) fn tour_next(self: &Rc<Self>) {
        let Some(index) = self.tour.borrow().step else { return };
        self.remember_tour();
        if index + 1 < STEPS.len() { self.show_step(index + 1) } else { self.end_tour() }
    }

    pub(crate) fn tour_previous(&self) {
        let step = self.tour.borrow().step;
        if let Some(index) = step.and_then(|index| index.checked_sub(1)) {
            self.show_step(index);
        }
    }

    /// Esc, "Skip" or "Start": an empty panel, ready to use.
    pub(crate) fn end_tour(self: &Rc<Self>) {
        self.remember_tour();
        self.stop_tour();
        self.log("tour ended");
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_query(SharedString::new());
        self.update_with("", HEIGHT_MS, false);
        ui.invoke_focus_search(0);
    }

    /// Without touching the rest of the panel (it closes or shows something else).
    pub(crate) fn stop_tour(&self) {
        let started = {
            let mut tour = self.tour.borrow_mut();
            tour.step = None;
            tour.timer.stop();
            tour.started.take()
        };
        if started.is_some_and(|started| started.elapsed() >= SEEN) {
            self.remember_tour();
        }
        if let Some(ui) = self.ui.upgrade() {
            ui.set_tour_open(false);
        }
    }

    /// Seen once: not shown by itself again.
    fn remember_tour(&self) {
        if !self.config.borrow().tour_seen {
            self.config.borrow_mut().tour_seen = true;
            self.config_writer.save(self.config.borrow().clone());
        }
    }
}
