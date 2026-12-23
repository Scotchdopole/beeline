//! What is playing: a row under the empty search field with its cover, previous, pause and next,
//! and "Pause", "Next track" and so on in the results. Which player counts is a
//! setting. Titles stay in memory: they are never logged, saved or sent.

use std::cell::{Cell, RefCell};

use beeline_platform::{IconPixels, MediaKey, MediaPlayers, NowPlaying};
use slint::{Color, ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, SharedString};

use crate::catalog::{MEDIA, Target};
use crate::config::Media;
use crate::ui::SearchPanel;
use crate::{App, HEIGHT_MS, ICON_SIZE, State, layout, logfile, now, text};

/// Corners of a cover, as those of the icon tiles in the results, in a size of 28.
const COVER_RADIUS: f32 = 7.0;
/// The brightest channel of a glow colour is at least this: darker ones would not show on
/// the dark panel.
const GLOW_BRIGHTNESS: f32 = 150.0;

#[derive(Default)]
pub struct MediaState {
    pub players: RefCell<Option<MediaPlayers>>,
    /// As last seen: shown at once when the panel opens, then brought up to date.
    playing: RefCell<Option<NowPlaying>>,
    /// The cover of `playing`, ready for Slint.
    cover: RefCell<Option<Image>>,
    /// The two main colours of the cover, for the glow behind it.
    colours: Cell<[Color; 2]>,
}

/// Rounds the corners in the picture itself: the renderer only clips to rectangles.
fn round_corners(picture: &mut IconPixels, radius: f32) {
    let (width, height) = (picture.width as f32, picture.height as f32);
    for (index, pixel) in picture.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (index as u32 % picture.width) as f32 + 0.5;
        let y = (index as u32 / picture.width) as f32 + 0.5;
        // How far the pixel reaches into the corner's square, from its inner edge.
        let dx = (radius - x).max(x - (width - radius)).max(0.0);
        let dy = (radius - y).max(y - (height - radius)).max(0.0);
        let covered = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
        for channel in pixel {
            *channel = (f32::from(*channel) * covered).round() as u8;
        }
    }
}

/// The two main colours of a cover: pixels are grouped by hue, and colourful ones count more.
fn main_colours(cover: &IconPixels) -> [Color; 2] {
    let mut hues = [([0.0_f32; 3], 0.0_f32); 12];
    for &[red, green, blue, _] in cover.rgba.as_chunks::<4>().0 {
        let [r, g, b] = [red, green, blue].map(f32::from);
        let brightest = r.max(g).max(b);
        let spread = brightest - r.min(g).min(b);
        let hue = if spread == 0.0 {
            0.0
        } else if brightest == r {
            ((g - b) / spread).rem_euclid(6.0)
        } else if brightest == g {
            (b - r) / spread + 2.0
        } else {
            (r - g) / spread + 4.0
        };
        // Greys keep a little weight, so a black and white cover glows grey.
        let weight = 0.02 + spread / 255.0 * brightest / 255.0;
        let (sum, total) = &mut hues[(hue * 2.0) as usize % 12];
        for (sum, channel) in sum.iter_mut().zip([r, g, b]) {
            *sum += channel * weight;
        }
        *total += weight;
    }
    hues.sort_by(|a, b| b.1.total_cmp(&a.1));
    let second = if hues[1].1 > hues[0].1 * 0.15 { hues[1] } else { hues[0] };
    [hues[0], second].map(|(sum, total)| {
        let colour = sum.map(|channel| channel / total.max(f32::EPSILON));
        let brightest = colour[0].max(colour[1]).max(colour[2]).max(1.0);
        let [r, g, b] = colour.map(|channel| (channel * (GLOW_BRIGHTNESS / brightest).max(1.0)).round() as u8);
        Color::from_rgb_u8(r, g, b)
    })
}

fn cover_image(mut cover: IconPixels) -> Image {
    let radius = COVER_RADIUS * cover.width as f32 / ICON_SIZE;
    round_corners(&mut cover, radius);
    let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&cover.rgba, cover.width, cover.height);
    Image::from_rgba8_premultiplied(pixels)
}

impl App {
    /// Looks at the players only while the panel is open.
    pub(crate) fn watch_media(&self, open: bool) {
        let source = if open { self.config.borrow().media.source() } else { None };
        if let Some(players) = self.media.players.borrow().as_ref() {
            let scale = self.ui.upgrade().map_or(1.0, |ui| ui.window().scale_factor());
            players.watch(source, (ICON_SIZE * scale).round() as u32);
        }
    }

    /// The media thread saw another song, a pause, or no player any more.
    pub(crate) fn media_changed(&self, playing: Option<NowPlaying>) {
        if self.config.borrow().media == Media::Off {
            return;
        }
        let cover = playing.as_ref().and_then(|now| now.cover.as_ref());
        if self.media.playing.borrow().as_ref().and_then(|now| now.cover.as_ref()) != cover {
            self.media.colours.set(cover.map(main_colours).unwrap_or_default());
            *self.media.cover.borrow_mut() = cover.cloned().map(cover_image);
        }
        *self.media.playing.borrow_mut() = playing;
        let Some(ui) = self.ui.upgrade() else { return };
        if self.state.get() != State::Open {
            return;
        }
        let shown = ui.get_media_shown();
        if shown != (self.show_media_strip(&ui) > 0.0) {
            self.set_height(self.base_height.get(), HEIGHT_MS, false);
        }
        // The results may offer "Pause", or name the song.
        let query = ui.get_query();
        let searching = !query.trim().is_empty()
            && ui.get_answer().is_empty()
            && ui.get_notice_title().is_empty()
            && !(ui.get_conversion() || ui.get_calc_open() || ui.get_settings_open())
            && self.timer_row_count() == 0
            && !self.tour_running();
        if searching {
            let same = self.find(&query) == *self.results.borrow();
            if same { self.refresh_rows() } else { self.update(&query) }
        }
    }

    /// Brings the row under the search field up to date and returns the height it takes.
    /// Only while nothing is typed, so results never move because of a song.
    pub(crate) fn show_media_strip(&self, ui: &SearchPanel) -> f32 {
        let tour = self.tour_shows_song();
        let sample = NowPlaying {
            title: text::TOUR_SONG.0.to_owned(),
            artist: text::TOUR_SONG.1.to_owned(),
            cover: None,
            playing: true,
            can_play_pause: true,
            can_previous: true,
            can_next: true,
        };
        let playing = self.media.playing.borrow();
        let playing = playing.as_ref().or(tour.then_some(&sample));
        let room = ui.get_query().trim().is_empty()
            && !(ui.get_calc_open() || ui.get_settings_open())
            && (tour || !self.tour_running());
        let Some(playing) = playing.filter(|_| room) else {
            ui.set_media_shown(false);
            return 0.0;
        };
        ui.set_media_title(playing.title.as_str().into());
        ui.set_media_artist(playing.artist.as_str().into());
        let cover = self.media.cover.borrow().clone();
        ui.set_media_has_cover(cover.is_some());
        ui.set_media_cover(cover.unwrap_or_default());
        let [near, far] = self.media.colours.get();
        ui.set_glow_near(near);
        ui.set_glow_far(far);
        ui.set_media_playing(playing.playing);
        ui.set_media_can_pause(playing.can_play_pause);
        ui.set_media_can_previous(playing.can_previous);
        ui.set_media_can_next(playing.can_next);
        ui.set_media_shown(true);
        layout::MEDIA_STRIP
    }

    /// Whether the player can do this right now. Without a player, nothing is possible.
    fn media_can(&self, key: MediaKey) -> bool {
        self.media.playing.borrow().as_ref().is_some_and(|now| match key {
            MediaKey::Previous => now.can_previous,
            MediaKey::Play => !now.playing && now.can_play_pause,
            MediaKey::Pause => now.playing && now.can_play_pause,
            MediaKey::Next => now.can_next,
        })
    }

    /// Second line of the media results: the song.
    pub(crate) fn media_song(&self) -> SharedString {
        self.media.playing.borrow().as_ref().map(|now| text::song(&now.title, &now.artist).into()).unwrap_or_default()
    }

    pub(crate) fn press_media(&self, key: MediaKey) {
        self.log(&format!("media: {key:?}"));
        if let Some(players) = self.media.players.borrow().as_ref() {
            players.press(key);
        }
    }

    /// The button in the middle of the row.
    pub(crate) fn press_play_pause(&self) {
        let playing = self.media.playing.borrow().as_ref().is_some_and(|now| now.playing);
        self.press_media(if playing { MediaKey::Pause } else { MediaKey::Play });
    }

    /// The best results for `query`, without media buttons that have nothing to act on.
    pub(crate) fn find(&self, query: &str) -> Vec<usize> {
        let catalog = self.catalog.borrow();
        let limit = self.result_limit();
        let mut found = catalog.index.search(query, &self.history.borrow(), now(), limit + MEDIA.len());
        found.retain(|&position| match catalog.targets.get(position) {
            Some(Target::Media(key)) => self.media_can(*key),
            _ => true,
        });
        found.truncate(limit);
        found
    }

    /// The setting: system-wide, Spotify only or off.
    pub(crate) fn step_media(&self, delta: i32) {
        let media = self.config.borrow().media.step(delta);
        self.config.borrow_mut().media = media;
        self.config_writer.save(self.config.borrow().clone());
        // The song of the previous choice is no longer wanted.
        *self.media.playing.borrow_mut() = None;
        *self.media.cover.borrow_mut() = None;
        self.watch_media(self.state.get() == State::Open);
        if let Some(ui) = self.ui.upgrade() {
            self.show_media_setting(&ui);
        }
        logfile::log(&format!("media controls: {}", media.key()));
    }

    /// The setting: whether the cover lights up the panel.
    pub(crate) fn toggle_glow(&self) {
        let on = !self.config.borrow().cover_glow;
        self.config.borrow_mut().cover_glow = on;
        self.config_writer.save(self.config.borrow().clone());
        if let Some(ui) = self.ui.upgrade() {
            ui.set_glow_on(on);
        }
        logfile::log(if on { "cover glow on" } else { "cover glow off" });
    }

    pub(crate) fn show_media_setting(&self, ui: &SearchPanel) {
        let (name, detail) = text::media_setting(self.config.borrow().media);
        ui.set_media_setting(name.into());
        ui.set_media_setting_detail(detail.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cover with these colours in equal parts.
    fn cover(colours: &[[u8; 3]]) -> IconPixels {
        let rgba = (0..28 * 28).flat_map(|index| {
            let [r, g, b] = colours[index * colours.len() / (28 * 28)];
            [r, g, b, 255]
        });
        IconPixels { width: 28, height: 28, rgba: rgba.collect() }
    }

    #[test]
    fn the_glow_takes_the_colours_of_the_cover() {
        let grey = [90, 90, 90];
        let [near, far] = main_colours(&cover(&[grey, grey, [220, 30, 30], [220, 30, 30], [30, 30, 220]]));
        assert!(near.red() > 180 && near.blue() < 80, "{near:?}");
        assert!(far.blue() > 180 && far.red() < 80, "{far:?}");
        // One colour: both ends of the glow have it.
        let gold = Color::from_rgb_u8(214, 168, 88);
        assert_eq!(main_colours(&cover(&[[214, 168, 88]])), [gold, gold]);
        // Without colours it is grey, and a black cover still shows.
        let grey = Color::from_rgb_u8(150, 150, 150);
        assert_eq!(main_colours(&cover(&[[20, 20, 20]])), [grey, grey]);
        let [black, _] = main_colours(&cover(&[[0, 0, 0]]));
        assert_eq!((black.red(), black.green()), (black.green(), black.blue()));
    }
}
