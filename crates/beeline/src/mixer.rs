//! The mixer view: the volume of the PC and of each app that plays sound, as bars next to
//! each other. "Mixer" in the search opens it, or the middle mouse button on the song, whose
//! app is then chosen already. The levels are read only while it is open.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use beeline_platform::{Channel, Mixer, MixerLevels, Volume};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};

use crate::media::notches;
use crate::ui::SearchPanel;
use crate::{App, BACK_MS, EXPAND_MS, ICON_SIZE, MixerBar, State, layout, on_ui, text, with_app};

#[derive(Default)]
pub struct MixerState {
    /// Only while the view is open.
    mixer: RefCell<Option<Mixer>>,
    /// Counts the openings: levels of an earlier one no longer matter.
    opening: Cell<u64>,
    bars: Rc<VecModel<MixerBar>>,
    /// Whose volume each bar is.
    channels: RefCell<Vec<Channel>>,
    icons: RefCell<HashMap<String, Image>>,
    /// Changes made here. Levels read before the last one would move the bars back.
    changes: Cell<u64>,
    /// Scrolled, but not yet a whole notch.
    scrolled: Cell<f32>,
    /// The song was opened when the mixer replaced it.
    song_open: Cell<bool>,
}

fn volume_of(bar: &MixerBar) -> Volume {
    Volume { percent: bar.percent.clamp(0, 100) as u8, muted: bar.muted }
}

/// Where the choice goes when the bars change: it stays with its app. At first it is the app
/// that plays the song, or else the whole PC; also when the chosen app was closed.
fn chosen(before: Option<&Channel>, now: &[Channel], song: Option<usize>) -> usize {
    match before {
        Some(channel) => now.iter().position(|other| other == channel).unwrap_or(0),
        None => song.unwrap_or(0),
    }
}

impl App {
    pub(crate) fn open_mixer(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.state.get() != State::Open || self.tour_running() || ui.get_mixer_open() {
            return;
        }
        self.mixer.song_open.set(ui.get_media_open());
        self.mixer.bars.set_vec(Vec::new());
        self.mixer.channels.borrow_mut().clear();
        self.mixer.changes.set(0);
        self.mixer.scrolled.set(0.0);
        let opening = self.mixer.opening.get() + 1;
        self.mixer.opening.set(opening);

        ui.set_mixer_bars(ModelRc::from(self.mixer.bars.clone()));
        ui.set_mixer_ready(false);
        ui.set_mixer_selected(0);
        ui.set_mixer_offset(0.0);
        ui.set_mixer_open(true);
        self.log("mixer opened");
        self.set_height(layout::mixer_height(), EXPAND_MS, false);
        // Next turn: Slint ignores focus for an item that only just became visible.
        slint::Timer::single_shot(Duration::ZERO, || {
            with_app(|app| {
                if let Some(ui) = app.ui.upgrade() {
                    ui.invoke_focus_mixer();
                }
            });
        });
        let icon_size = (ICON_SIZE * ui.window().scale_factor()).round() as u32;
        let mixer = Mixer::start(self.song_app(), icon_size, move |levels| {
            on_ui(move |app| app.show_levels(opening, levels));
        });
        *self.mixer.mixer.borrow_mut() = mixer;
    }

    pub(crate) fn mixer_back(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        if !ui.get_mixer_open() {
            return;
        }
        self.stop_mixer(&ui);
        ui.set_media_open(self.mixer.song_open.get());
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

    pub(crate) fn stop_mixer(&self, ui: &SearchPanel) {
        self.release_mixer();
        ui.set_mixer_open(false);
    }

    /// Stops reading the levels; the bars stay as they are (the panel fades out).
    pub(crate) fn release_mixer(&self) {
        self.mixer.mixer.borrow_mut().take();
        self.mixer.icons.borrow_mut().clear();
    }

    /// The mixer's thread read other levels.
    fn show_levels(&self, opening: u64, levels: MixerLevels) {
        let Some(ui) = self.ui.upgrade() else { return };
        let state = &self.mixer;
        if state.opening.get() != opening || !ui.get_mixer_open() || levels.changes < state.changes.get() {
            return;
        }
        let first = !ui.get_mixer_ready();
        let before = usize::try_from(ui.get_mixer_selected()).ok();
        let before = before.and_then(|index| state.channels.borrow().get(index).cloned()).filter(|_| !first);

        let mut song = None;
        let mut channels = Vec::with_capacity(levels.apps.len() + 1);
        let mut bars = Vec::with_capacity(channels.capacity());
        // Without a sound device there is nothing to turn, and no app that plays.
        if let Some(volume) = levels.speakers {
            channels.push(Channel::Speakers);
            bars.push(MixerBar {
                name: text::SYSTEM.into(),
                speakers: true,
                percent: i32::from(volume.percent),
                muted: volume.muted,
                ..MixerBar::default()
            });
            for app in levels.apps {
                if app.plays_song {
                    song = song.or(Some(channels.len()));
                }
                let icon = app.icon.map(|pixels| {
                    let mut icons = state.icons.borrow_mut();
                    let image = icons.entry(app.id.clone()).or_insert_with(|| {
                        let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                            &pixels.rgba,
                            pixels.width,
                            pixels.height,
                        );
                        Image::from_rgba8_premultiplied(buffer)
                    });
                    image.clone()
                });
                bars.push(MixerBar {
                    initial: app.name.chars().next().map(String::from).unwrap_or_default().into(),
                    name: app.name.into(),
                    has_icon: icon.is_some(),
                    icon: icon.unwrap_or_default(),
                    speakers: false,
                    glyph: SharedString::new(),
                    percent: i32::from(app.volume.percent),
                    muted: app.volume.muted,
                });
                channels.push(Channel::App(app.id));
            }
        }

        let selected = chosen(before.as_ref(), &channels, song);
        // Whoever moved the row away from the chosen app is looking at the others.
        let follow = first || self.in_view(&ui);
        if *state.channels.borrow() == channels {
            // In place, so that a bar keeps the mouse that drags it.
            for (index, bar) in bars.into_iter().enumerate() {
                if state.bars.row_data(index).as_ref() != Some(&bar) {
                    state.bars.set_row_data(index, bar);
                }
            }
        } else {
            *state.channels.borrow_mut() = channels;
            state.bars.set_vec(bars);
            ui.set_mixer_column(layout::mixer_column(self.app_count()));
        }
        ui.set_mixer_ready(true);
        if follow {
            self.choose_channel(&ui, selected);
        } else {
            ui.set_mixer_selected(i32::try_from(selected).unwrap_or(0));
            self.slide_mixer(ui.get_mixer_offset());
        }
        if first {
            self.log(&format!("mixer shows {} apps", self.app_count()));
        }
    }

    fn app_count(&self) -> usize {
        self.mixer.channels.borrow().len().saturating_sub(1)
    }

    /// Whether the chosen bar is in full view.
    fn in_view(&self, ui: &SearchPanel) -> bool {
        let position = usize::try_from(ui.get_mixer_selected()).ok().and_then(|index| index.checked_sub(1));
        let offset = ui.get_mixer_offset();
        layout::mixer_offset(offset, position, self.app_count()) == offset
    }

    /// Dragging the row of apps, up to its ends.
    pub(crate) fn slide_mixer(&self, offset: f32) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_mixer_offset(layout::mixer_offset(offset, None, self.app_count()));
        }
    }

    fn choose_channel(&self, ui: &SearchPanel, index: usize) {
        ui.set_mixer_selected(i32::try_from(index).unwrap_or(0));
        ui.set_mixer_offset(layout::mixer_offset(ui.get_mixer_offset(), index.checked_sub(1), self.app_count()));
    }

    pub(crate) fn select_channel(&self, index: i32) {
        let Some(ui) = self.ui.upgrade() else { return };
        if let Ok(index) = usize::try_from(index)
            && index < self.mixer.channels.borrow().len()
        {
            self.choose_channel(&ui, index);
        }
    }

    /// To the bar on the left or right; around at the ends, as in the results.
    pub(crate) fn step_mixer(&self, delta: i32) {
        let Some(ui) = self.ui.upgrade() else { return };
        let count = self.mixer.channels.borrow().len() as i32;
        if count > 0 {
            self.select_channel((ui.get_mixer_selected() + delta).rem_euclid(count));
        }
    }

    /// Changes one volume. The bar moves at once; Windows follows on the mixer's thread.
    fn change_channel(&self, index: i32, change: impl FnOnce(Volume) -> Volume) {
        let Ok(row) = usize::try_from(index) else { return };
        let Some(mut bar) = self.mixer.bars.row_data(row) else { return };
        let Some(channel) = self.mixer.channels.borrow().get(row).cloned() else { return };
        let before = volume_of(&bar);
        let after = change(before);
        if after == before {
            return;
        }
        if let Some(mixer) = self.mixer.mixer.borrow().as_ref() {
            mixer.set(channel, after);
            self.mixer.changes.set(self.mixer.changes.get() + 1);
            bar.percent = i32::from(after.percent);
            bar.muted = after.muted;
            self.mixer.bars.set_row_data(row, bar);
        }
    }

    /// The arrow keys.
    pub(crate) fn turn_channel(&self, steps: i32) {
        if let Some(ui) = self.ui.upgrade() {
            self.select_channel(ui.get_mixer_selected());
            self.change_channel(ui.get_mixer_selected(), |volume| volume.turned(steps));
        }
    }

    pub(crate) fn mute_channel(&self) {
        if let Some(ui) = self.ui.upgrade() {
            self.select_channel(ui.get_mixer_selected());
            self.change_channel(ui.get_mixer_selected(), |volume| Volume { muted: !volume.muted, ..volume });
        }
    }

    /// Dragging a bar.
    pub(crate) fn set_channel(&self, index: i32, percent: i32) {
        self.select_channel(index);
        self.change_channel(index, |_| Volume { percent: percent.clamp(0, 100) as u8, muted: false });
    }

    /// Scrolling on a bar: up is louder.
    pub(crate) fn scroll_channel(&self, index: i32, distance: f32) {
        let (steps, rest) = notches(self.mixer.scrolled.get(), distance);
        self.mixer.scrolled.set(rest);
        if steps != 0 {
            self.select_channel(index);
            self.change_channel(index, |volume| volume.turned(steps));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_stays_with_its_app() {
        let app = |id: &str| Channel::App(id.to_owned());
        let now = [Channel::Speakers, app("music"), app("game")];
        assert_eq!(chosen(None, &now, Some(1)), 1, "at first the song's app");
        assert_eq!(chosen(None, &now, None), 0);
        assert_eq!(chosen(Some(&app("game")), &now, Some(1)), 2);
        assert_eq!(chosen(Some(&app("closed")), &now, Some(1)), 0);
        assert_eq!(chosen(Some(&Channel::Speakers), &now, Some(1)), 0);
    }
}
