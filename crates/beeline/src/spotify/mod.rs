//! Spotify, connected through the user's own Spotify app (its Client ID is a setting): "play"
//! and a few letters searches songs and playlists, the opened song has a like button and shows
//! what comes next, and "spotify" shows the playlists as covers. Without a connection nothing
//! of this is shown and nothing is sent.

mod service;
mod sign_in;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use beeline_platform::{ComApartment, NowPlaying, is_spotify, open_spotify};
use beeline_spotify::{Found, Picture, Playable, Playlist, Queue, REGISTERED_REDIRECT, Song, Trouble, client_id};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};

use crate::catalog::Target;
use crate::media::{cover_image, notches};
use crate::ui::{PlaylistCard, SearchPanel};
use crate::{App, BACK_MS, EXPAND_MS, HEIGHT_MS, ICON_SIZE, ResultRow, State, layout, logfile, on_ui, text, with_app};
use service::{Job, News, SpotifyService};
pub use sign_in::SignInError;
use sign_in::sign_in;

/// Covers in the playlists view.
const SHELF_COVER: f32 = 112.0;
/// Corners as Spotify asks for: 4 px on small covers, 8 px on large ones.
const SMALL_CORNER: f32 = 4.0;
const LARGE_CORNER: f32 = 8.0;
/// Most songs among the results; playlists take the rows left.
const SONGS: usize = 4;
/// Windows tells about a new song a little earlier than Spotify does.
const SONG_SETTLES: Duration = Duration::from_millis(900);
const SONG_TRIES: u32 = 4;
const NOTE_SHOWN: Duration = Duration::from_millis(2500);
/// A failure later than this isn't shown: the panel would open over something else.
const FAILURE_COUNTS: Duration = Duration::from_secs(4);
/// A jump that didn't arrive by then: what really plays is shown again.
const JUMP_TAKES: Duration = Duration::from_secs(4);
const DASHBOARD: &str = "https://developer.spotify.com/dashboard";

/// A song or playlist among the results.
#[derive(Clone)]
enum Entry {
    Song(Song),
    Playlist(Playlist),
}

impl Entry {
    fn uri(&self) -> &str {
        match self {
            Self::Song(song) => &song.uri,
            Self::Playlist(playlist) => &playlist.uri,
        }
    }

    fn cover(&self) -> Option<&Picture> {
        match self {
            Self::Song(song) => song.cover.as_ref(),
            Self::Playlist(playlist) => playlist.cover.as_ref(),
        }
    }

    fn playable(&self) -> Playable {
        match self {
            Self::Song(song) => Playable::Song { uri: song.uri.clone(), album: song.album.clone() },
            Self::Playlist(playlist) => Playable::Playlist { uri: playlist.uri.clone() },
        }
    }
}

#[derive(Default)]
pub struct SpotifyState {
    service: RefCell<Option<SpotifyService>>,
    /// Counts the services: a replaced one may still have something to say.
    service_run: Cell<u64>,
    connected: Cell<bool>,
    /// Set while the browser is open for the sign-in; setting the flag inside ends it.
    signing_in: RefCell<Option<Arc<AtomicBool>>>,
    /// By picture and size in pixels; emptied when the panel closes.
    covers: RefCell<HashMap<(Picture, u32), Image>>,

    /// Counts the searches: answers to an earlier one no longer matter.
    search: Cell<u64>,
    /// What the results are for.
    text: RefCell<String>,
    searching: Cell<bool>,
    /// Enter was pressed before the answer came.
    enter_waits: Cell<bool>,
    found: RefCell<Vec<Entry>>,

    /// Counts the questions about the queue.
    look: Cell<u64>,
    /// How often Spotify named another song than Windows does.
    tries: Cell<u32>,
    /// The song playing as Spotify knows it, and those after it.
    queue: RefCell<Option<Queue>>,
    liked: Cell<Option<bool>>,
    up_next: Rc<VecModel<ResultRow>>,
    /// How many of the next songs slid away since one was clicked; the new ones aren't known yet.
    jumped: Cell<usize>,
    /// The title of the song clicked, until it plays. Songs skipped on the way aren't shown.
    jump_to: RefCell<Option<String>>,
    /// The last song that wasn't shown for that reason.
    skipped: RefCell<Option<NowPlaying>>,
    jump_timer: slint::Timer,
    note_timer: slint::Timer,

    playlists: RefCell<Vec<Playlist>>,
    /// The playlist that was asked for last, until it plays.
    starting: RefCell<String>,
    status_timer: slint::Timer,
    scrolled: Cell<f32>,
    /// The song was opened when the view replaced it.
    song_open: Cell<bool>,
}

/// "play golden" is about "golden".
fn wanted_song(query: &str) -> Option<&str> {
    let (word, rest) = query.trim_start().split_once(char::is_whitespace)?;
    let rest = rest.trim();
    (word.eq_ignore_ascii_case("play") && !rest.is_empty()).then_some(rest)
}

/// Up to six rows: songs first, and always room for two playlists if there are any.
fn mix(found: Found, room: usize) -> Vec<Entry> {
    let playlists = found.playlists.len().min(room.saturating_sub(SONGS));
    let songs = found.songs.into_iter().take(room - playlists).map(Entry::Song);
    let mut entries: Vec<Entry> = songs.collect();
    let left = room - entries.len();
    entries.extend(found.playlists.into_iter().take(left).map(Entry::Playlist));
    entries
}

/// Where the choice goes in rows of five covers. Up and down stay in their column if they can.
fn step(selected: usize, across: i32, down: i32, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    let columns = layout::SHELF_COLUMNS as i32;
    let (selected, last) = (selected as i32, count as i32 - 1);
    let next = selected + across;
    if down == 0 {
        return next.clamp(0, last) as usize;
    }
    let target = selected + down * columns;
    if target < 0 {
        selected as usize
    } else if target > last {
        // The last row is shorter: its last cover, unless this is that row already.
        if selected / columns < last / columns { last as usize } else { selected as usize }
    } else {
        target as usize
    }
}

fn clock(seconds: u64) -> String {
    crate::timers::countdown(seconds)
}

/// The keys go to the field of the setup, or to the covers. Next turn: Slint ignores focus for
/// an item that only just became visible.
fn focus_view() {
    slint::Timer::single_shot(Duration::ZERO, || {
        with_app(|app| {
            if let Some(ui) = app.ui.upgrade().filter(SearchPanel::get_spotify_open) {
                ui.invoke_focus_spotify();
            }
        });
    });
}

impl App {
    fn pixels(&self, size: f32) -> u32 {
        let scale = self.ui.upgrade().map_or(1.0, |ui| ui.window().scale_factor());
        (size * scale).round() as u32
    }

    // ---- connection ----

    /// Talks to Spotify only if a Client ID is set.
    pub(crate) fn start_spotify(&self) {
        let id = self.config.borrow().spotify_client.clone();
        if id.is_empty() {
            return;
        }
        let run = self.spotify.service_run.get() + 1;
        self.spotify.service_run.set(run);
        *self.spotify.service.borrow_mut() = SpotifyService::start(id, move |news| {
            on_ui(move |app| {
                if app.spotify.service_run.get() == run {
                    app.spotify_news(news);
                }
            });
        });
    }

    fn ask_spotify(&self, job: Job) {
        if let Some(service) = self.spotify.service.borrow().as_ref() {
            service.ask(job);
        }
    }

    fn spotify_news(self: &Rc<Self>, news: News) {
        match news {
            News::Connected(on) => self.spotify_connected(on),
            News::Found { run, found } => self.spotify_found(run, found),
            News::Playlists(list) => self.show_playlists(list),
            News::Playing => self.spotify_playing(),
            News::Queue { run, queue } => self.show_queue(run, queue),
            News::Saved { uri, on, done } => self.song_liked(&uri, on, done),
            News::PlayFailed { trouble, after } => self.spotify_play_failed(trouble, after),
            News::Cover { picture, size, pixels } => self.spotify_cover(picture, size, pixels),
        }
    }

    fn spotify_connected(self: &Rc<Self>, on: bool) {
        let state = &self.spotify;
        if state.connected.replace(on) != on {
            logfile::log(if on { "Spotify connected" } else { "Spotify not connected" });
        }
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_spotify_connected(on);
        if !on {
            let rows = !std::mem::take(&mut *state.found.borrow_mut()).is_empty();
            state.queue.borrow_mut().take();
            state.playlists.borrow_mut().clear();
            state.covers.borrow_mut().clear();
            self.hide_up_next(&ui);
            if rows && self.state.get() == State::Open && !self.view_open(&ui) {
                self.update(&ui.get_query());
            }
        }
        if ui.get_spotify_open() {
            if on { self.load_playlists(&ui) } else { self.show_setup(&ui) }
        }
    }

    /// Something else than the search takes the whole panel.
    fn view_open(&self, ui: &SearchPanel) -> bool {
        ui.get_settings_open()
            || ui.get_mixer_open()
            || ui.get_spotify_open()
            || ui.get_calc_open()
            || self.tour_running()
    }

    /// The setting's button: sets the connection up, or ends it.
    pub(crate) fn spotify_setting(self: &Rc<Self>) {
        if self.spotify.connected.get() {
            self.ask_spotify(Job::SignOut);
        } else {
            self.open_spotify_view();
        }
    }

    /// "Connect", with the Client ID from the field.
    pub(crate) fn connect_spotify(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.spotify.signing_in.borrow().is_some() {
            return;
        }
        let Some(id) = client_id(&ui.get_spotify_id()) else {
            ui.set_spotify_note(text::SPOTIFY_WRONG_ID.into());
            return;
        };
        ui.set_spotify_id(id.as_str().into());
        if self.config.borrow().spotify_client != id || self.spotify.service.borrow().is_none() {
            self.config.borrow_mut().spotify_client = id.clone();
            self.config_writer.save(self.config.borrow().clone());
            self.start_spotify();
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let started = std::thread::Builder::new().name("beeline-sign-in".into()).spawn(move || {
            let done = sign_in(&id, &flag);
            on_ui(move |app| {
                // Cancelled: another sign-in may be under way already.
                if !flag.load(Ordering::Relaxed) {
                    app.signed_in(done);
                }
            });
        });
        if started.is_err() {
            ui.set_spotify_note(text::sign_in_failed(SignInError::Failed).into());
            return;
        }
        *self.spotify.signing_in.borrow_mut() = Some(cancel);
        ui.set_spotify_waiting(true);
        ui.set_spotify_note(text::SPOTIFY_WAITING.into());
        logfile::log("Spotify: signing in");
    }

    pub(crate) fn cancel_spotify(&self) {
        let Some(cancel) = self.spotify.signing_in.borrow_mut().take() else { return };
        cancel.store(true, Ordering::Relaxed);
        logfile::log("Spotify: sign-in cancelled");
        if let Some(ui) = self.ui.upgrade() {
            ui.set_spotify_waiting(false);
            ui.set_spotify_note(SharedString::new());
        }
    }

    fn signed_in(self: &Rc<Self>, done: Result<beeline_spotify::Tokens, SignInError>) {
        self.spotify.signing_in.borrow_mut().take();
        let note = match done {
            Ok(tokens) => {
                self.ask_spotify(Job::SignedIn(tokens));
                ""
            }
            Err(error) => {
                logfile::log(&format!("Spotify: sign-in ended ({error:?})"));
                text::sign_in_failed(error)
            }
        };
        if let Some(ui) = self.ui.upgrade() {
            ui.set_spotify_waiting(false);
            ui.set_spotify_note(note.into());
        }
    }

    pub(crate) fn spotify_dashboard(self: &Rc<Self>) {
        self.show_in_spotify(DASHBOARD.to_owned());
    }

    /// The address to register in Spotify's dashboard.
    pub(crate) fn copy_redirect(&self) {
        if self.copy(REGISTERED_REDIRECT)
            && let Some(ui) = self.ui.upgrade()
        {
            ui.set_spotify_note(text::SPOTIFY_COPIED.into());
        }
    }

    /// Opens a page of Spotify, in its app or the browser; the panel closes by itself then.
    fn show_in_spotify(self: &Rc<Self>, address: String) {
        let _ = std::thread::Builder::new().name("beeline-launch".into()).spawn(move || {
            if let Ok(com) = ComApartment::new() {
                open_spotify(&com, &address);
            }
        });
        self.close();
    }

    /// "Open Spotify": at the playlist or result in question.
    pub(crate) fn open_in_spotify(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        let state = &self.spotify;
        let address = if ui.get_spotify_open() {
            let selected = usize::try_from(ui.get_playlist_selected()).unwrap_or(0);
            state.playlists.borrow().get(selected).map(|playlist| playlist.uri.clone())
        } else {
            let selected = usize::try_from(ui.get_selected()).unwrap_or(0).checked_sub(self.results.borrow().len());
            selected.and_then(|selected| state.found.borrow().get(selected).map(|entry| entry.uri().to_owned()))
        };
        self.show_in_spotify(address.unwrap_or_else(|| "spotify:".to_owned()));
    }

    // ---- covers ----

    fn load_covers<'a>(&self, pictures: impl Iterator<Item = &'a Picture>, size: u32) {
        let known = self.spotify.covers.borrow();
        let mut wanted: Vec<Picture> = Vec::new();
        for picture in pictures {
            if !wanted.contains(picture) && !known.contains_key(&(picture.clone(), size)) {
                wanted.push(picture.clone());
            }
        }
        if let Some(service) = self.spotify.service.borrow().as_ref() {
            service.covers(wanted, size);
        }
    }

    fn cover(&self, picture: Option<&Picture>, size: u32) -> Option<Image> {
        self.spotify.covers.borrow().get(&(picture?.clone(), size)).cloned()
    }

    fn spotify_cover(&self, picture: Picture, size: u32, pixels: beeline_platform::IconPixels) {
        if self.state.get() != State::Open {
            return;
        }
        let large = size == self.pixels(SHELF_COVER);
        let corner = if large { LARGE_CORNER / SHELF_COVER } else { SMALL_CORNER / ICON_SIZE };
        self.spotify.covers.borrow_mut().insert((picture, size), cover_image(pixels, corner));
        let Some(ui) = self.ui.upgrade() else { return };
        if large {
            self.show_cards(&ui);
        } else if ui.get_song_spotify() && ui.get_media_open() {
            self.show_up_next(&ui);
        } else {
            self.refresh_rows();
        }
    }

    /// The panel closed: nothing of Spotify's stays in memory.
    pub(crate) fn release_spotify(&self) {
        let state = &self.spotify;
        if let Some(service) = state.service.borrow().as_ref() {
            service.stop_covers();
        }
        self.stop_spotify_search();
        state.look.set(state.look.get() + 1);
        state.queue.borrow_mut().take();
        state.liked.set(None);
        state.up_next.set_vec(Vec::new());
        state.jumped.set(0);
        state.jump_to.borrow_mut().take();
        state.skipped.borrow_mut().take();
        state.jump_timer.stop();
        state.playlists.borrow_mut().clear();
        state.covers.borrow_mut().clear();
    }

    /// Together with [`Self::release_spotify`], once the panel has faded out.
    pub(crate) fn reset_spotify(&self, ui: &SearchPanel) {
        ui.set_spotify_open(false);
        ui.set_spotify_mark(false);
        ui.set_song_spotify(false);
        ui.set_song_note(SharedString::new());
        ui.set_up_next(ModelRc::default());
        ui.set_up_next_gone(0);
        ui.set_song_leaving(false);
        ui.set_playlists(ModelRc::default());
    }

    // ---- "play …" ----

    fn stop_spotify_search(&self) {
        let state = &self.spotify;
        if state.searching.replace(false) {
            self.ask_spotify(Job::Search { run: 0, text: String::new() });
        }
        state.search.set(state.search.get() + 1);
        state.enter_waits.set(false);
        state.text.borrow_mut().clear();
        state.found.borrow_mut().clear();
    }

    /// At every change of the text: what was found belongs to "play …" only.
    pub(crate) fn leave_spotify_search(&self, ui: &SearchPanel, query: &str) {
        if wanted_song(query).is_none() {
            self.stop_spotify_search();
            ui.set_spotify_mark(false);
        }
    }

    /// Whether `query` asks for a song. Then the search is on its way, and `found` (positions in
    /// the catalog) keeps only what is really meant by the whole text, such as "play music".
    pub(crate) fn search_spotify(&self, ui: &SearchPanel, query: &str, found: &mut Vec<usize>) -> bool {
        let state = &self.spotify;
        let wanted = wanted_song(query).filter(|_| state.connected.get() && !self.tour_running());
        ui.set_spotify_mark(wanted.is_some());
        let Some(wanted) = wanted else {
            self.stop_spotify_search();
            return false;
        };
        {
            let catalog = self.catalog.borrow();
            let typed = beeline_search::fold(query);
            found.retain(|&position| {
                let named = catalog.index.items().get(position).is_some_and(|i| beeline_search::fold(&i.name).starts_with(&typed));
                named || matches!(catalog.targets.get(position), Some(Target::Media(_)))
            });
            found.truncate(2);
        }
        // What was found for fewer letters stays until the answer comes, but never past six rows.
        state.found.borrow_mut().truncate(layout::MAX_RESULTS - found.len());
        if *state.text.borrow() != wanted {
            *state.text.borrow_mut() = wanted.to_owned();
            state.search.set(state.search.get() + 1);
            state.searching.set(true);
            state.enter_waits.set(false);
            self.ask_spotify(Job::Search { run: state.search.get(), text: wanted.to_owned() });
        }
        true
    }

    /// What to say while there are no rows.
    pub(crate) fn spotify_message(&self) -> &'static str {
        if self.spotify.searching.get() { text::SPOTIFY_SEARCHING } else { text::SPOTIFY_NOTHING }
    }

    fn spotify_found(self: &Rc<Self>, run: u64, found: Result<Found, Trouble>) {
        let state = &self.spotify;
        if state.search.get() != run || self.state.get() != State::Open {
            return;
        }
        let Some(ui) = self.ui.upgrade() else { return };
        state.searching.set(false);
        let enter = state.enter_waits.replace(false);
        match found {
            Ok(found) => {
                let room = layout::MAX_RESULTS - self.results.borrow().len().min(layout::MAX_RESULTS);
                *state.found.borrow_mut() = mix(found, room);
                let entries = state.found.borrow().clone();
                self.load_covers(entries.iter().filter_map(Entry::cover), self.pixels(ICON_SIZE));
                if !self.view_open(&ui) {
                    self.update(&ui.get_query());
                    if enter && !entries.is_empty() {
                        self.play_found(0);
                    }
                }
            }
            Err(trouble) => {
                state.found.borrow_mut().clear();
                if !self.view_open(&ui) {
                    self.update(&ui.get_query());
                    self.show_trouble(&ui, trouble);
                }
            }
        }
    }

    fn show_trouble(&self, ui: &SearchPanel, trouble: Trouble) {
        let (title, detail) = text::spotify_trouble(trouble);
        ui.set_message(SharedString::new());
        ui.set_notice_title(title.into());
        ui.set_notice_detail(detail.into());
        ui.set_notice_offline(trouble == Trouble::Offline);
        // Leaves room for the notice.
        self.results.borrow_mut().truncate(layout::MAX_RESULTS - 2);
        self.refresh_rows();
        let rows = self.results.borrow().len() + self.spotify_row_count();
        self.set_height(layout::panel_height(rows, false, true), HEIGHT_MS, false);
    }

    pub(crate) fn spotify_row_count(&self) -> usize {
        self.spotify.found.borrow().len()
    }

    pub(crate) fn spotify_rows(&self) -> Vec<ResultRow> {
        self.spotify.found.borrow().iter().map(|entry| self.spotify_row(entry)).collect()
    }

    fn spotify_row(&self, entry: &Entry) -> ResultRow {
        let (name, detail, note) = match entry {
            Entry::Song(song) => (&song.title, song.artist.clone(), clock(song.seconds)),
            Entry::Playlist(playlist) => (&playlist.name, text::playlist(playlist.songs), String::new()),
        };
        let cover = self.cover(entry.cover(), self.pixels(ICON_SIZE));
        ResultRow {
            name: name.as_str().into(),
            detail: detail.into(),
            has_icon: cover.is_some(),
            icon: cover.unwrap_or_default(),
            initial: name.chars().next().map(String::from).unwrap_or_default().into(),
            note: note.into(),
            action: text::PLAY.into(),
            ..Default::default()
        }
    }

    /// Enter or a click on a result: whether it was one of Spotify's.
    pub(crate) fn activate_spotify(self: &Rc<Self>, index: i32) -> bool {
        let state = &self.spotify;
        let local = self.results.borrow().len();
        let Some(index) = usize::try_from(index).ok().and_then(|index| index.checked_sub(local)) else { return false };
        if index == 0 && state.searching.get() {
            // The rows belong to fewer letters: the answer to all of them plays.
            state.enter_waits.set(true);
            return true;
        }
        self.play_found(index)
    }

    fn play_found(self: &Rc<Self>, index: usize) -> bool {
        let Some(what) = self.spotify.found.borrow().get(index).map(Entry::playable) else { return false };
        self.ask_spotify(Job::Play { what, shuffled: false });
        self.close();
        true
    }

    fn spotify_play_failed(self: &Rc<Self>, trouble: Trouble, after: Duration) {
        let view = self.ui.upgrade().filter(|ui| ui.get_spotify_open() && self.state.get() == State::Open);
        if let Some(ui) = view {
            if !ui.get_spotify_setup() {
                ui.set_spotify_note(text::spotify_trouble(trouble).0.into());
            }
            return;
        }
        if after > FAILURE_COUNTS {
            return;
        }
        if self.state.get() != State::Open {
            self.show(false);
        }
        let Some(ui) = self.ui.upgrade() else { return };
        if ui.get_query().is_empty() && !self.view_open(&ui) {
            ui.set_media_open(false);
            self.show_trouble(&ui, trouble);
        }
    }

    // ---- the opened song ----

    fn song_is_spotifys(&self) -> bool {
        self.spotify.connected.get() && self.song_app().is_some_and(|app| is_spotify(&app))
    }

    /// The song was opened, or another one started while it is open.
    pub(crate) fn look_at_queue(&self, soon: bool) {
        let state = &self.spotify;
        state.look.set(state.look.get() + 1);
        state.tries.set(0);
        let look = state.look.get();
        // Until the answer comes, the plus would be about the song before.
        state.liked.set(None);
        if let Some(ui) = self.ui.upgrade() {
            ui.set_song_can_like(false);
        }
        if !self.song_is_spotifys() {
            if let Some(ui) = self.ui.upgrade() {
                self.hide_up_next(&ui);
            }
            return;
        }
        if soon {
            self.ask_spotify(Job::Queue { run: look });
        } else {
            self.look_later(look, SONG_SETTLES);
        }
    }

    fn hide_up_next(&self, ui: &SearchPanel) {
        if !ui.get_song_spotify() {
            return;
        }
        ui.set_song_spotify(false);
        self.spotify.jumped.set(0);
        ui.set_up_next_gone(0);
        if ui.get_media_open() && self.state.get() == State::Open {
            self.set_height(self.base_height.get(), HEIGHT_MS, false);
        }
    }

    fn look_later(&self, look: u64, wait: Duration) {
        slint::Timer::single_shot(wait, move || {
            with_app(|app| {
                let open = app.ui.upgrade().is_some_and(|ui| ui.get_media_open());
                if app.spotify.look.get() == look && open && app.state.get() == State::Open {
                    app.ask_spotify(Job::Queue { run: look });
                }
            });
        });
    }

    fn show_queue(&self, run: u64, answer: Result<(Queue, Option<bool>), Trouble>) {
        let state = &self.spotify;
        let Some(ui) = self.ui.upgrade() else { return };
        if state.look.get() != run || self.state.get() != State::Open || !ui.get_media_open() {
            return;
        }
        let Ok((queue, liked)) = answer else {
            self.hide_up_next(&ui);
            return;
        };
        // Spotify may play on a phone while this PC shows its own last song, or be a moment behind.
        let same = queue.playing.as_ref().is_some_and(|song| self.song_title().as_deref() == Some(song.title.as_str()));
        if !same {
            self.look_again_at_queue(&ui);
            return;
        }
        state.tries.set(0);
        self.load_covers(queue.next.iter().filter_map(|song| song.cover.as_ref()), self.pixels(ICON_SIZE));
        // Songs that slid up stay where they are; the ones after them fade in.
        let jumped = state.jumped.replace(0);
        let stay = state.queue.borrow().as_ref().map_or(0, |old| {
            let left = old.next.get(jumped..).unwrap_or_default();
            if queue.next.starts_with(left) { left.len() } else { 0 }
        });
        *state.queue.borrow_mut() = Some(queue);
        state.liked.set(liked);
        ui.set_song_spotify(true);
        if jumped > 0 {
            ui.set_up_next_fresh(i32::try_from(stay).unwrap_or(0));
            state.up_next.set_vec(Vec::new());
        }
        self.show_up_next(&ui);
        ui.set_up_next_gone(0);
        self.set_height(self.base_height.get(), HEIGHT_MS, false);
    }

    fn look_again_at_queue(&self, ui: &SearchPanel) {
        let state = &self.spotify;
        state.tries.set(state.tries.get() + 1);
        if state.tries.get() < SONG_TRIES {
            self.look_later(state.look.get(), SONG_SETTLES);
        } else {
            state.tries.set(0);
            self.hide_up_next(ui);
        }
    }

    fn show_up_next(&self, ui: &SearchPanel) {
        let state = &self.spotify;
        let rows: Vec<ResultRow> = match state.queue.borrow().as_ref() {
            Some(queue) => queue.next.iter().map(|song| self.spotify_row(&Entry::Song(song.clone()))).collect(),
            None => Vec::new(),
        };
        // Rows for the same songs only get their covers: new ones would fade in again.
        let same = state.up_next.row_count() == rows.len() && state.up_next.iter().zip(&rows).all(|(old, new)| old.name == new.name);
        if same {
            for (index, row) in rows.into_iter().enumerate() {
                state.up_next.set_row_data(index, row);
            }
        } else {
            state.up_next.set_vec(rows);
        }
        ui.set_up_next(state.up_next.clone().into());
        ui.set_song_can_like(state.liked.get().is_some());
        ui.set_song_liked(state.liked.get() == Some(true));
    }

    /// What the opened song takes in addition, once the songs after it are known.
    pub(crate) fn up_next_height(&self, ui: &SearchPanel) -> f32 {
        if !(ui.get_media_open() && ui.get_song_spotify()) {
            return 0.0;
        }
        layout::up_next_height(self.spotify.queue.borrow().as_ref().map_or(0, |queue| queue.next.len()))
    }

    /// The plus: adds the song to the liked ones or takes it out.
    pub(crate) fn like_song(&self) {
        let state = &self.spotify;
        let Some(liked) = state.liked.get() else { return };
        let Some(uri) = state.queue.borrow().as_ref().and_then(|q| q.playing.as_ref()).map(|song| song.uri.clone())
        else {
            return;
        };
        // Shown at once; taken back if Spotify refuses.
        state.liked.set(Some(!liked));
        if let Some(ui) = self.ui.upgrade() {
            ui.set_song_liked(!liked);
        }
        self.ask_spotify(Job::Save { uri, on: !liked });
    }

    fn song_liked(&self, uri: &str, on: bool, done: Result<(), Trouble>) {
        let state = &self.spotify;
        let current = state.queue.borrow().as_ref().and_then(|q| q.playing.as_ref()).is_some_and(|song| song.uri == uri);
        let Some(ui) = self.ui.upgrade().filter(|_| current) else { return };
        let note = match done {
            Ok(()) if on => text::LIKED,
            Ok(()) => text::NOT_LIKED,
            Err(trouble) => {
                state.liked.set(Some(!on));
                ui.set_song_liked(!on);
                text::spotify_trouble(trouble).0
            }
        };
        ui.set_song_note(note.into());
        state.note_timer.start(slint::TimerMode::SingleShot, NOTE_SHOWN, || {
            with_app(|app| {
                if let Some(ui) = app.ui.upgrade() {
                    ui.set_song_note(SharedString::new());
                }
            });
        });
    }

    /// A click on one of the next songs: skips up to it, so the list goes on from there.
    /// The rows slide up at once, and the song that ends steps back until the new one is here.
    pub(crate) fn jump_to_song(&self, index: i32) {
        let state = &self.spotify;
        let jumped = state.jumped.get();
        let Some(index) = usize::try_from(index).ok().filter(|index| *index >= jumped) else { return };
        let Some(title) = state.queue.borrow().as_ref().and_then(|queue| queue.next.get(index)).map(|song| song.title.clone())
        else {
            return;
        };
        self.ask_spotify(Job::Skip(index + 1 - jumped));
        state.jumped.set(index + 1);
        *state.jump_to.borrow_mut() = Some(title);
        if let Some(ui) = self.ui.upgrade() {
            ui.set_up_next_gone(i32::try_from(index + 1).unwrap_or(0));
            ui.set_song_leaving(true);
        }
        state.jump_timer.start(slint::TimerMode::SingleShot, JUMP_TAKES, || with_app(|app| app.jump_over()));
    }

    /// Whether this is only a song on the way to the one that was clicked.
    pub(crate) fn on_the_way(&self, playing: &Option<NowPlaying>) -> bool {
        let state = &self.spotify;
        let Some(now) = playing else {
            self.arrived();
            return false;
        };
        let waits = state.jump_to.borrow().as_ref().is_some_and(|title| *title != now.title);
        if waits {
            *state.skipped.borrow_mut() = Some(now.clone());
        } else {
            self.arrived();
        }
        waits
    }

    fn arrived(&self) {
        self.spotify.jump_to.borrow_mut().take();
        self.spotify.skipped.borrow_mut().take();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_song_leaving(false);
        }
    }

    /// Time is up for a jump: if anything is still missing, asks what really plays.
    fn jump_over(&self) {
        let skipped = self.spotify.skipped.borrow_mut().take();
        self.arrived();
        if skipped.is_some() {
            self.media_changed(skipped);
        }
        if self.spotify.jumped.get() > 0 && self.ui.upgrade().is_some_and(|ui| ui.get_media_open()) {
            self.look_at_queue(true);
        }
    }

    // ---- the view with the playlists, or the steps to connect ----

    pub(crate) fn open_spotify_view(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.state.get() != State::Open || self.tour_running() || ui.get_spotify_open() {
            return;
        }
        self.spotify.song_open.set(ui.get_media_open());
        ui.set_settings_open(false);
        ui.set_spotify_open(true);
        if self.spotify.connected.get() { self.load_playlists(&ui) } else { self.show_setup(&ui) }
    }

    fn show_setup(&self, ui: &SearchPanel) {
        ui.set_spotify_setup(true);
        ui.set_spotify_step(2);
        if ui.get_spotify_id().is_empty() {
            ui.set_spotify_id(self.config.borrow().spotify_client.as_str().into());
        }
        let waiting = self.spotify.signing_in.borrow().is_some();
        ui.set_spotify_waiting(waiting);
        ui.set_spotify_note(if waiting { text::SPOTIFY_WAITING.into() } else { SharedString::new() });
        self.set_height(layout::spotify_setup_height(), EXPAND_MS, false);
        focus_view();
    }

    fn load_playlists(&self, ui: &SearchPanel) {
        ui.set_spotify_setup(false);
        ui.set_spotify_note(SharedString::new());
        ui.set_playlist_selected(0);
        ui.set_playlist_row(0);
        self.spotify.scrolled.set(0.0);
        self.show_cards(ui);
        self.set_height(layout::shelf_height(self.spotify.playlists.borrow().len()), EXPAND_MS, false);
        self.ask_spotify(Job::Playlists);
        focus_view();
    }

    fn show_playlists(&self, list: Result<Vec<Playlist>, Trouble>) {
        let Some(ui) = self.ui.upgrade() else { return };
        if !ui.get_spotify_open() || ui.get_spotify_setup() || self.state.get() != State::Open {
            return;
        }
        match list {
            Ok(list) => {
                self.load_covers(list.iter().filter_map(|playlist| playlist.cover.as_ref()), self.pixels(SHELF_COVER));
                ui.set_spotify_note(if list.is_empty() { text::NO_PLAYLISTS.into() } else { SharedString::new() });
                *self.spotify.playlists.borrow_mut() = list;
            }
            Err(trouble) => ui.set_spotify_note(text::spotify_trouble(trouble).0.into()),
        }
        self.show_cards(&ui);
        self.set_height(layout::shelf_height(self.spotify.playlists.borrow().len()), HEIGHT_MS, false);
    }

    fn show_cards(&self, ui: &SearchPanel) {
        let size = self.pixels(SHELF_COVER);
        let cards: Vec<PlaylistCard> = self
            .spotify
            .playlists
            .borrow()
            .iter()
            .map(|playlist| {
                let cover = self.cover(playlist.cover.as_ref(), size);
                PlaylistCard {
                    name: playlist.name.as_str().into(),
                    detail: playlist.songs.map(text::songs).unwrap_or_default().into(),
                    has_cover: cover.is_some(),
                    cover: cover.unwrap_or_default(),
                }
            })
            .collect();
        ui.set_playlists(ModelRc::new(VecModel::from(cards)));
    }

    pub(crate) fn move_playlist(&self, across: i32, down: i32) {
        let Some(ui) = self.ui.upgrade() else { return };
        let count = self.spotify.playlists.borrow().len();
        let selected = step(usize::try_from(ui.get_playlist_selected()).unwrap_or(0), across, down, count);
        ui.set_playlist_selected(i32::try_from(selected).unwrap_or(0));
        let first = usize::try_from(ui.get_playlist_row()).unwrap_or(0);
        ui.set_playlist_row(i32::try_from(layout::shelf_row(first, Some(selected), count)).unwrap_or(0));
    }

    pub(crate) fn scroll_playlists(&self, distance: f32) {
        let Some(ui) = self.ui.upgrade() else { return };
        let (steps, rest) = notches(self.spotify.scrolled.get(), distance);
        self.spotify.scrolled.set(rest);
        let first = usize::try_from((ui.get_playlist_row() - steps).max(0)).unwrap_or(0);
        let row = layout::shelf_row(first, None, self.spotify.playlists.borrow().len());
        ui.set_playlist_row(i32::try_from(row).unwrap_or(0));
    }

    /// The view stays open, so that another one can be tried.
    pub(crate) fn play_playlist(&self, index: i32, shuffled: bool) {
        let place = usize::try_from(index).unwrap_or(0);
        let Some(playlist) = self.spotify.playlists.borrow().get(place).cloned() else { return };
        self.ask_spotify(Job::Play { what: Playable::Playlist { uri: playlist.uri }, shuffled });
        self.spotify.status_timer.stop();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_playlist_selected(index);
            ui.set_spotify_note(text::starting(&playlist.name).into());
        }
        *self.spotify.starting.borrow_mut() = playlist.name;
    }

    fn spotify_playing(&self) {
        let name = std::mem::take(&mut *self.spotify.starting.borrow_mut());
        let Some(ui) = self.ui.upgrade() else { return };
        // Not over something said since.
        if name.is_empty() || ui.get_spotify_note() != text::starting(&name) {
            return;
        }
        let note = text::playing(&name);
        ui.set_spotify_note(note.as_str().into());
        self.spotify.status_timer.start(slint::TimerMode::SingleShot, NOTE_SHOWN, move || {
            with_app(|app| {
                if let Some(ui) = app.ui.upgrade().filter(|ui| ui.get_spotify_note() == note.as_str()) {
                    ui.set_spotify_note(SharedString::new());
                }
            });
        });
    }

    pub(crate) fn spotify_back(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        if !ui.get_spotify_open() {
            return;
        }
        // A sign-in goes on: the browser may be waiting for the answer.
        ui.set_spotify_open(false);
        ui.set_media_open(self.spotify.song_open.get());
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_and_a_text_asks_for_a_song() {
        assert_eq!(wanted_song("play golden"), Some("golden"));
        assert_eq!(wanted_song("  Play  half moon "), Some("half moon"));
        assert_eq!(wanted_song("play"), None);
        assert_eq!(wanted_song("play "), None);
        assert_eq!(wanted_song("playlist golden"), None);
        assert_eq!(wanted_song("player settings"), None);
    }

    fn found(songs: usize, playlists: usize) -> Found {
        let song = Song {
            uri: "spotify:track:1".into(),
            title: String::new(),
            artist: String::new(),
            album: None,
            seconds: 1,
            cover: None,
        };
        let playlist = Playlist { uri: "spotify:playlist:1".into(), name: String::new(), songs: None, cover: None };
        Found { songs: vec![song; songs], playlists: vec![playlist; playlists] }
    }

    #[test]
    fn playlists_get_the_last_two_rows() {
        let count = |entries: &[Entry]| entries.iter().filter(|entry| matches!(entry, Entry::Song(_))).count();
        for (songs, playlists, room, rows, of_songs) in
            [(5, 5, 6, 6, 4), (5, 0, 6, 5, 5), (1, 5, 6, 6, 1), (5, 5, 4, 4, 4), (0, 0, 6, 0, 0), (5, 1, 6, 6, 5), (5, 5, 0, 0, 0)]
        {
            let entries = mix(found(songs, playlists), room);
            assert_eq!((entries.len(), count(&entries)), (rows, of_songs), "{songs} songs, {playlists} playlists");
        }
    }

    #[test]
    fn arrows_walk_through_the_covers() {
        assert_eq!(step(0, 1, 0, 12), 1);
        assert_eq!(step(0, -1, 0, 12), 0);
        assert_eq!(step(11, 1, 0, 12), 11);
        assert_eq!(step(4, 1, 0, 12), 5, "on to the next row");
        assert_eq!(step(1, 0, 1, 12), 6);
        assert_eq!(step(9, 0, 1, 12), 11, "the last row is shorter");
        assert_eq!(step(11, 0, 1, 12), 11);
        assert_eq!(step(3, 0, -1, 12), 3);
        assert_eq!(step(0, 1, 0, 0), 0);
    }
}
