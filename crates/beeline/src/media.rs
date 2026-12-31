//! What is playing: a row under the empty search field with its cover, previous, pause and next.
//! A click opens it in place, with the timeline, shuffle and repeat; scrolling on it turns the
//! volume and the middle button opens the mixer. Also "Pause", "Next track" and so on in the results. Which player counts is a
//! setting. Titles stay in memory: they are never logged, saved or sent.

use std::cell::{Cell, RefCell};
use std::fmt::Write;
use std::time::{Duration, Instant};

use beeline_platform::{Cover, IconPixels, MediaKey, MediaPlayers, NowPlaying, Repeat, Speakers, Timeline, Volume};
use slint::{Color, ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, SharedString};

use crate::catalog::{MEDIA, Target};
use crate::config::Media;
use crate::timers::countdown;
use crate::ui::SearchPanel;
use crate::{App, BACK_MS, HEIGHT_MS, ICON_SIZE, State, layout, logfile, now, text, with_app};

/// The cover in the opened row (the one in the closed row is as big as an app icon).
const LARGE_COVER: f32 = 88.0;
/// Corners of a cover, as a part of its size: 7 px of 28, as the icon tiles in the results,
/// and 14 px of 88.
const SMALL_RADIUS: f32 = 0.25;
const LARGE_RADIUS: f32 = 0.16;
/// The brightest channel of a glow colour is at least this: darker ones would not show on
/// the dark panel.
const GLOW_BRIGHTNESS: f32 = 150.0;
/// How far one notch of the mouse wheel scrolls. Touchpads send smaller pieces.
const NOTCH: f32 = 60.0;
/// Finer than anyone can see on the timeline: a long video isn't redrawn all the time.
const PROGRESS_STEPS: f32 = 8000.0;
/// How long the volume stands in for the artist.
const VOLUME_SHOWN: Duration = Duration::from_millis(1200);

#[derive(Default)]
pub struct MediaState {
    pub players: RefCell<Option<MediaPlayers>>,
    /// As last seen: shown at once when the panel opens, then brought up to date.
    playing: RefCell<Option<NowPlaying>>,
    /// The cover of `playing`, small and large, ready for Slint.
    cover: RefCell<Option<[Image; 2]>>,
    /// The two main colours of the cover, for the glow behind it.
    colours: Cell<[Color; 2]>,
    pub speakers: RefCell<Option<Speakers>>,
    listening: Cell<bool>,
    wave: Cell<Wave>,
    /// Scrolled, but not yet a whole notch.
    scrolled: Cell<f32>,
    volume_timer: slint::Timer,
}

/// The wave in the played part of the timeline.
#[derive(Clone, Copy, Default)]
struct Wave {
    /// How high it is: 0 (flat) to 1.
    level: f32,
    /// Where it is on its way, in radians.
    phase: f32,
    moved: Option<Instant>,
}

impl Wave {
    /// Rises quickly with the music and sinks slowly, so that it never twitches.
    fn follow(self, loudness: f32, now: Instant) -> Self {
        let seconds = self.moved.map_or(0.0, |moved| now.saturating_duration_since(moved).as_secs_f32().min(0.1));
        let pace = if loudness > self.level { 0.09 } else { 0.5 };
        let level = self.level + (loudness - self.level) * (1.0 - (-seconds / pace).exp());
        Self {
            level: if loudness == 0.0 && level < 0.01 { 0.0 } else { level },
            phase: (self.phase + seconds) % std::f32::consts::TAU,
            moved: Some(now),
        }
    }
}

/// Height of the box the wave is drawn in; must agree with `ui/app.slint`.
const WAVE_BOX: f32 = 24.0;

/// The played part of the timeline, `width` pixels long, as the commands of a path. It is flat
/// at both ends, so that it always meets the handle.
pub fn wave_path(width: f32, level: f32, phase: f32) -> String {
    const START: f32 = 2.0;
    let mut path = String::new();
    if width <= START {
        return path;
    }
    let mut x = START;
    loop {
        let ends = ((x - START) / 24.0).min((width - x) / 24.0).min(1.0);
        let swell = 0.75 + 0.25 * (x * 0.037 + phase).sin();
        let y = WAVE_BOX / 2.0 + (x * 0.16 - phase * 3.0).sin() * level * 5.5 * ends * swell;
        let _ = write!(path, "{} {x:.2} {y:.2} ", if x == START { 'M' } else { 'L' });
        if x >= width {
            return path;
        }
        x = (x + 3.0).min(width);
    }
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

/// `radius`: of the corners, as a part of the size.
pub(crate) fn cover_image(mut cover: IconPixels, radius: f32) -> Image {
    let radius = radius * cover.width as f32;
    round_corners(&mut cover, radius);
    let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&cover.rgba, cover.width, cover.height);
    Image::from_rgba8_premultiplied(pixels)
}

/// Whole notches in what was scrolled so far, and what is left over. Turning back starts anew.
pub(crate) fn notches(rest: f32, distance: f32) -> (i32, f32) {
    let scrolled = if rest * distance < 0.0 { distance } else { rest + distance };
    let whole = (scrolled / NOTCH).trunc();
    (whole as i32, scrolled - whole * NOTCH)
}

fn part_of(timeline: &Timeline, part: f32) -> Duration {
    timeline.length.mul_f32(part.clamp(0.0, 1.0))
}

fn set_timeline(ui: &SearchPanel, timeline: Option<&Timeline>, playing: bool) {
    ui.set_media_has_timeline(timeline.is_some());
    let Some(timeline) = timeline else { return };
    let position = timeline.position(playing);
    ui.set_media_can_seek(timeline.can_seek);
    let progress = position.as_secs_f32() / timeline.length.as_secs_f32();
    ui.set_media_progress((progress * PROGRESS_STEPS).round() / PROGRESS_STEPS);
    ui.set_media_time(countdown(position.as_secs()).into());
    ui.set_media_length(countdown(timeline.length.as_secs()).into());
}

impl App {
    /// Looks at the players only while the panel is open.
    pub(crate) fn watch_media(&self, open: bool) {
        if !open {
            self.listen(false);
        }
        let source = if open { self.config.borrow().media.source() } else { None };
        if let Some(players) = self.media.players.borrow().as_ref() {
            let scale = self.ui.upgrade().map_or(1.0, |ui| ui.window().scale_factor());
            let pixels = |size: f32| (size * scale).round() as u32;
            players.watch(source, pixels(ICON_SIZE), pixels(LARGE_COVER));
        }
    }

    /// The media thread saw another song, a pause, or no player any more.
    pub(crate) fn media_changed(&self, playing: Option<NowPlaying>) {
        if self.config.borrow().media == Media::Off {
            return;
        }
        if self.on_the_way(&playing) {
            return;
        }
        if let (Some(last), Some(now)) = (self.media.playing.borrow_mut().as_mut(), &playing) {
            last.timeline.clone_from(&now.timeline);
        }
        if *self.media.playing.borrow() == playing {
            // Only the time moved on.
            self.show_timeline();
            return;
        }
        let name = |now: &NowPlaying| (now.app.clone(), now.title.clone(), now.artist.clone());
        let another = self.media.playing.borrow().as_ref().map(name) != playing.as_ref().map(name);
        let cover = playing.as_ref().and_then(|now| now.cover.as_ref());
        if self.media.playing.borrow().as_ref().and_then(|now| now.cover.as_ref()) != cover {
            self.media.colours.set(cover.map(|cover| main_colours(&cover.small)).unwrap_or_default());
            *self.media.cover.borrow_mut() = cover.cloned().map(|Cover { small, large }| {
                [cover_image(small, SMALL_RADIUS), cover_image(large, LARGE_RADIUS)]
            });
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
        if another && ui.get_media_open() {
            self.look_at_queue(false);
        }
        // The results may offer "Pause", or name the song.
        let query = ui.get_query();
        let searching = !query.trim().is_empty()
            && ui.get_answer().is_empty()
            && ui.get_notice_title().is_empty()
            && !(ui.get_conversion() || ui.get_calc_open() || ui.get_settings_open() || ui.get_mixer_open())
            && !ui.get_spotify_open()
            && self.timer_row_count() == 0
            && !self.tour_running();
        if searching {
            let same = self.spotify_row_count() > 0 || self.find(&query) == *self.results.borrow();
            if same { self.refresh_rows() } else { self.update(&query) }
        }
    }

    /// Brings the row under the search field up to date and returns the height it takes.
    /// Only while nothing is typed, so results never move because of a song.
    pub(crate) fn show_media_strip(&self, ui: &SearchPanel) -> f32 {
        let tour = self.tour_shows_song();
        let sample = NowPlaying {
            app: String::new(),
            title: text::TOUR_SONG.0.to_owned(),
            artist: text::TOUR_SONG.1.to_owned(),
            album: String::new(),
            cover: None,
            playing: true,
            can_play_pause: true,
            can_previous: true,
            can_next: true,
            shuffle: None,
            repeat: None,
            timeline: None,
        };
        let playing = self.media.playing.borrow();
        let playing = playing.as_ref().or(tour.then_some(&sample));
        let room = ui.get_query().trim().is_empty()
            && !(ui.get_calc_open() || ui.get_settings_open() || ui.get_mixer_open() || ui.get_spotify_open())
            && (tour || !self.tour_running());
        let Some(playing) = playing.filter(|_| room) else {
            ui.set_media_shown(false);
            ui.set_media_open(false);
            self.listen(false);
            return 0.0;
        };
        ui.set_media_title(playing.title.as_str().into());
        ui.set_media_artist(playing.artist.as_str().into());
        ui.set_media_album(playing.album.as_str().into());
        let cover = self.media.cover.borrow().clone();
        ui.set_media_has_cover(cover.is_some());
        let [small, large] = cover.unwrap_or_default();
        ui.set_media_cover(small);
        ui.set_media_large_cover(large);
        let [near, far] = self.media.colours.get();
        ui.set_glow_near(near);
        ui.set_glow_far(far);
        ui.set_media_playing(playing.playing);
        ui.set_media_can_pause(playing.can_play_pause);
        ui.set_media_can_previous(playing.can_previous);
        ui.set_media_can_next(playing.can_next);
        ui.set_media_can_shuffle(playing.shuffle.is_some());
        ui.set_media_shuffled(playing.shuffle == Some(true));
        ui.set_media_can_repeat(playing.repeat.is_some());
        ui.set_media_repeated(playing.repeat.is_some_and(|repeat| repeat != Repeat::Off));
        ui.set_media_repeat_one(playing.repeat == Some(Repeat::One));
        set_timeline(ui, playing.timeline.as_ref(), playing.playing);
        ui.set_media_shown(true);
        if ui.get_media_open() { layout::MEDIA_OPEN + self.up_next_height(ui) } else { layout::MEDIA_STRIP }
    }

    /// A click on the song opens it in place, or closes it again.
    pub(crate) fn open_media(&self, open: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        if !ui.get_media_shown() || self.tour_running() {
            return;
        }
        ui.set_media_open(open);
        if open {
            self.look_at_queue(true);
        }
        self.set_height(self.base_height.get(), BACK_MS, false);
    }

    /// Moves the timeline on, and its wave: many times a second while a song plays in the
    /// open panel.
    pub(crate) fn tick_media(&self) {
        self.show_timeline();
        let Some(ui) = self.ui.upgrade() else { return };
        let moves = ui.get_media_open()
            && ui.get_media_playing()
            && self.config.borrow().living_timeline
            && self.prefs.animations
            && !self.tour_running();
        self.listen(moves);
        let loudness = if moves { self.media.speakers.borrow().as_ref().map_or(0.0, Speakers::loudness) } else { 0.0 };
        let wave = self.media.wave.get().follow(loudness, Instant::now());
        self.media.wave.set(wave);
        ui.set_media_wave(wave.level);
        if wave.level > 0.0 {
            ui.set_media_wave_phase(wave.phase);
        }
    }

    /// Reads the loudness only while the wave needs it.
    fn listen(&self, on: bool) {
        if !on && let Some(ui) = self.ui.upgrade() && !ui.get_media_open() {
            // Nothing is left to sink.
            self.media.wave.set(Wave::default());
            ui.set_media_wave(0.0);
        }
        if self.media.listening.replace(on) != on
            && let Some(speakers) = self.media.speakers.borrow().as_ref()
        {
            speakers.listen(on);
        }
    }

    fn show_timeline(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if let Some(now) = self.media.playing.borrow().as_ref() {
            set_timeline(&ui, now.timeline.as_ref(), now.playing);
        }
    }

    /// The time at a part (0 to 1) of the song, while its timeline is dragged.
    pub(crate) fn media_clock(&self, part: f32) -> SharedString {
        let playing = self.media.playing.borrow();
        let timeline = playing.as_ref().and_then(|now| now.timeline.as_ref());
        timeline.map(|timeline| countdown(part_of(timeline, part).as_secs()).into()).unwrap_or_default()
    }

    /// The timeline was let go at a part (0 to 1) of the song.
    pub(crate) fn seek_media(&self, part: f32) {
        let position = match self.media.playing.borrow_mut().as_mut().and_then(|now| now.timeline.as_mut()) {
            Some(timeline) if timeline.can_seek => {
                let position = part_of(timeline, part);
                // Shown at once: the player confirms it a moment later.
                *timeline = timeline.moved_to(position);
                position
            }
            _ => return,
        };
        self.show_timeline();
        self.log("media: seek");
        if let Some(players) = self.media.players.borrow().as_ref() {
            players.seek(position);
        }
    }

    /// Scrolling on the song: up is louder.
    pub(crate) fn scroll_volume(&self, distance: f32) {
        if self.tour_running() {
            return;
        }
        let (steps, rest) = notches(self.media.scrolled.get(), distance);
        self.media.scrolled.set(rest);
        if steps != 0
            && let Some(speakers) = self.media.speakers.borrow().as_ref()
        {
            speakers.turn(steps);
        }
    }

    /// Shows the new volume for a moment, in place of the artist.
    pub(crate) fn show_volume(&self, volume: Volume) {
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_volume(i32::from(volume.percent));
        ui.set_volume_muted(volume.muted);
        ui.set_volume_shown(true);
        self.media.volume_timer.start(slint::TimerMode::SingleShot, VOLUME_SHOWN, || {
            with_app(|app| {
                if let Some(ui) = app.ui.upgrade() {
                    ui.set_volume_shown(false);
                }
            });
        });
    }

    pub(crate) fn switch_shuffle(&self) {
        let Some(on) = self.media.playing.borrow().as_ref().and_then(|now| now.shuffle) else { return };
        self.log("media: shuffle");
        if let Some(players) = self.media.players.borrow().as_ref() {
            players.shuffle(!on);
        }
    }

    /// Off, the whole list, this song, off.
    pub(crate) fn step_repeat(&self) {
        let next = match self.media.playing.borrow().as_ref().and_then(|now| now.repeat) {
            Some(Repeat::Off) => Repeat::All,
            Some(Repeat::All) => Repeat::One,
            Some(Repeat::One) => Repeat::Off,
            None => return,
        };
        self.log("media: repeat");
        if let Some(players) = self.media.players.borrow().as_ref() {
            players.repeat(next);
        }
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

    /// The player of the current song.
    pub(crate) fn song_app(&self) -> Option<String> {
        self.media.playing.borrow().as_ref().map(|now| now.app.clone())
    }

    pub(crate) fn song_title(&self) -> Option<String> {
        self.media.playing.borrow().as_ref().map(|now| now.title.clone())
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

    /// The setting: whether the timeline waves with the music.
    pub(crate) fn toggle_wave(&self) {
        let on = !self.config.borrow().living_timeline;
        self.config.borrow_mut().living_timeline = on;
        self.config_writer.save(self.config.borrow().clone());
        if let Some(ui) = self.ui.upgrade() {
            ui.set_wave_on(on);
        }
        logfile::log(if on { "living timeline on" } else { "living timeline off" });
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
    fn the_wave_meets_both_ends_and_lies_flat_in_silence() {
        let points = |path: &str| -> Vec<f32> { path.split(' ').filter_map(|part| part.parse().ok()).collect() };
        let wave = points(&wave_path(182.4, 1.0, 1.0));
        assert_eq!(wave[..2], [2.0, 12.0]);
        assert_eq!(wave[wave.len() - 2..], [182.4, 12.0]);
        let heights: Vec<f32> = wave.iter().skip(1).step_by(2).copied().collect();
        assert!(heights.iter().all(|y| (6.5..=17.5).contains(y)), "stays in its box");
        assert!(heights.iter().any(|y| *y < 8.0));
        assert!(points(&wave_path(182.4, 0.0, 1.0)).iter().skip(1).step_by(2).all(|y| *y == 12.0));
        assert_eq!(wave_path(0.5, 1.0, 1.0), "");
    }

    #[test]
    fn the_wave_sinks_until_it_is_flat() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut wave = Wave::default().follow(1.0, at(0));
        assert_eq!(wave.level, 0.0, "starts flat");
        for step in 1..=10 {
            wave = wave.follow(1.0, at(step * 33));
        }
        assert!(wave.level > 0.95);
        wave = wave.follow(0.0, at(363));
        assert!(wave.level > 0.85, "sinks slowly");
        for step in 12..=100 {
            wave = wave.follow(0.0, at(step * 33));
        }
        assert_eq!(wave.level, 0.0);
    }

    #[test]
    fn scrolling_adds_up_to_whole_notches() {
        assert_eq!(notches(0.0, 60.0), (1, 0.0));
        assert_eq!(notches(0.0, -180.0), (-3, 0.0));
        assert_eq!(notches(0.0, 25.0), (0, 25.0));
        assert_eq!(notches(50.0, 25.0), (1, 15.0));
        assert_eq!(notches(50.0, -25.0), (0, -25.0), "turned back");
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
