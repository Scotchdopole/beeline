//! The thread that talks to Spotify: one request after another, so a slow connection never
//! holds up the panel. Covers come on threads of their own, so that Enter doesn't wait for them.
//!
//! What is kept on disk is the key that renews the access, encrypted by Windows for
//! this user (`spotify.dat`), and with it the order in which playlists were played. Keys, songs and what was typed are never logged.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use beeline_platform::{
    ComApartment, HttpClient, HttpVerb, IconPixels, computer_name, decode_picture, open_spotify, protect, unprotect,
};
use beeline_spotify::{
    ACCOUNTS_HOST, API_HOST, Call, Found, Picture, Playable, Playlist, Queue, TOKEN_PATH, Tokens, Trouble, Verb,
    choose_device, devices, play, player, playlists, queue, read_context, read_found, read_playlists, read_queue,
    read_recent, read_saved, read_tokens, recent, refresh_form, save, saved, search, shuffle, skip, trouble,
};
use serde::{Deserialize, Serialize};

use super::sign_in::{FORM, MAX_TOKENS};
use crate::data::{data_dir, write_replacing};
use crate::logfile;

/// Typing goes on: only the last text is searched.
const TYPING: Duration = Duration::from_millis(250);
const TIMEOUT_MS: i32 = 10_000;
/// Playlists in the view, as many as Spotify allows to show at once.
const SHOWN: usize = 20;
/// Playlists whose order is remembered.
const REMEMBERED: usize = 50;
const MAX_ANSWER: usize = 2 * 1024 * 1024;
const MAX_COVER: usize = 4 * 1024 * 1024;
const COVER_THREADS: usize = 3;
/// How long a Spotify app that was just opened may take until it can play.
const APP_STARTS: Duration = Duration::from_secs(20);
const APP_LOOKED_AT: Duration = Duration::from_secs(1);
/// Between two skips, so that Spotify counts both.
const SKIP_PAUSE: Duration = Duration::from_millis(250);

pub enum Job {
    SignedIn(Tokens),
    SignOut,
    /// An empty text: nobody waits for songs any more.
    Search { run: u64, text: String },
    Playlists,
    Queue { run: u64 },
    Save { uri: String, on: bool },
    Skip(usize),
    Play { what: Playable, shuffled: bool },
}

pub enum News {
    /// There is a connection, or none any more.
    Connected(bool),
    Found { run: u64, found: Result<Found, Trouble> },
    Playlists(Result<Vec<Playlist>, Trouble>),
    /// The queue, and whether the song playing is among the liked ones.
    Queue { run: u64, queue: Result<(Queue, Option<bool>), Trouble> },
    Saved { uri: String, on: bool, done: Result<(), Trouble> },
    /// What was asked for plays.
    Playing,
    PlayFailed { trouble: Trouble, after: Duration },
    Cover { picture: Picture, size: u32, pixels: IconPixels },
}

type Deliver = Arc<dyn Fn(News) + Send + Sync>;

pub struct SpotifyService {
    jobs: mpsc::Sender<Job>,
    deliver: Deliver,
    /// Covers asked for before the last change of this are no longer wanted.
    covers: Arc<AtomicU64>,
}

impl SpotifyService {
    pub fn start(client_id: String, deliver: impl Fn(News) + Send + Sync + 'static) -> Option<Self> {
        let deliver: Deliver = Arc::new(deliver);
        let (jobs, inbox) = mpsc::channel();
        let news = deliver.clone();
        std::thread::Builder::new()
            .name("beeline-spotify".into())
            .spawn(move || Worker::new(client_id, inbox, news).run())
            .ok()?;
        Some(Self { jobs, deliver, covers: Arc::default() })
    }

    pub fn ask(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Downloads covers, `size` pixels wide and high, and delivers each as it comes.
    pub fn covers(&self, wanted: Vec<Picture>, size: u32) {
        if wanted.is_empty() {
            return;
        }
        let run = self.covers.load(Ordering::Relaxed);
        let threads = COVER_THREADS.min(wanted.len());
        let wanted = Arc::new(Mutex::new(VecDeque::from(wanted)));
        for _ in 0..threads {
            let (wanted, deliver, current) = (wanted.clone(), self.deliver.clone(), self.covers.clone());
            let _ = std::thread::Builder::new().name("beeline-covers".into()).spawn(move || {
                let mut client: Option<(String, HttpClient)> = None;
                loop {
                    // Taken in a statement of its own, so the lock isn't held during the download.
                    let next = wanted.lock().ok().and_then(|mut wanted| wanted.pop_front());
                    let Some(picture) = next.filter(|_| current.load(Ordering::Relaxed) == run) else { return };
                    if client.as_ref().is_none_or(|(host, _)| *host != picture.host) {
                        client = HttpClient::new(&picture.host, TIMEOUT_MS).ok().map(|c| (picture.host.clone(), c));
                    }
                    let Some((_, connection)) = &client else { continue };
                    let answer = connection.send(HttpVerb::Get, &picture.path, &[], &[], MAX_COVER);
                    let pixels =
                        answer.ok().filter(|answer| answer.status == 200).and_then(|a| decode_picture(&a.body, size));
                    if let Some(pixels) = pixels
                        && current.load(Ordering::Relaxed) == run
                    {
                        deliver(News::Cover { picture, size, pixels });
                    }
                }
            });
        }
    }

    pub fn stop_covers(&self) {
        self.covers.fetch_add(1, Ordering::Relaxed);
    }
}

/// `spotify.dat`, before Windows encrypts it.
#[derive(Serialize, Deserialize)]
struct Kept {
    client_id: String,
    refresh: String,
    /// Playlists, the last one played first.
    #[serde(default)]
    recent: Vec<String>,
}

fn path() -> Option<std::path::PathBuf> {
    data_dir().map(|dir| dir.join("spotify.dat"))
}

fn load(client_id: &str) -> Option<Kept> {
    let bytes = unprotect(&std::fs::read(path()?).ok()?)?;
    let kept: Kept = serde_json::from_slice(&bytes).ok()?;
    (kept.client_id == client_id).then_some(kept)
}

/// `newer` first, then what is left of `older`.
fn merge(newer: Vec<String>, older: &[String]) -> Vec<String> {
    let mut merged: Vec<String> = Vec::new();
    for uri in newer.iter().chain(older) {
        if merged.len() < REMEMBERED && !merged.contains(uri) {
            merged.push(uri.clone());
        }
    }
    merged
}

/// The last ones played first; the others stay in Spotify's order.
fn sort(playlists: &mut Vec<Playlist>, recent: &[String]) {
    playlists.sort_by_key(|playlist| recent.iter().position(|uri| *uri == playlist.uri).unwrap_or(usize::MAX));
    playlists.truncate(SHOWN);
}

struct Worker {
    client_id: String,
    inbox: mpsc::Receiver<Job>,
    /// Taken from the inbox, but not done yet.
    waiting: VecDeque<Job>,
    deliver: Deliver,
    refresh: Option<String>,
    recent: Vec<String>,
    /// The connection is from before Beeline asked for the songs played last.
    recent_refused: bool,
    access: Option<(String, Instant)>,
    api: Option<HttpClient>,
    /// Spotify asked for a pause until then.
    busy_until: Option<Instant>,
}

impl Worker {
    fn new(client_id: String, inbox: mpsc::Receiver<Job>, deliver: Deliver) -> Self {
        Self {
            client_id,
            inbox,
            waiting: VecDeque::new(),
            deliver,
            refresh: None,
            recent: Vec::new(),
            recent_refused: false,
            access: None,
            api: None,
            busy_until: None,
        }
    }

    fn run(mut self) {
        if let Some(kept) = load(&self.client_id) {
            self.refresh = Some(kept.refresh);
            self.recent = kept.recent;
        }
        (self.deliver)(News::Connected(self.refresh.is_some()));
        while let Some(job) = self.waiting.pop_front().or_else(|| self.inbox.recv().ok()) {
            if let Job::Search { run, text } = job {
                if text.is_empty() {
                    continue;
                }
                match self.inbox.recv_timeout(TYPING) {
                    // Another letter, or a choice was made: this text is out of date.
                    Ok(newer @ (Job::Search { .. } | Job::Play { .. } | Job::SignOut)) => self.waiting.push_back(newer),
                    Ok(other) => self.waiting.extend([other, Job::Search { run, text }]),
                    Err(mpsc::RecvTimeoutError::Timeout) => self.search(run, &text),
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
                continue;
            }
            self.work(job);
        }
    }

    fn search(&mut self, run: u64, text: &str) {
        let found = self.ask(&search(text)).and_then(|json| read_found(&json).ok_or(Trouble::Refused));
        (self.deliver)(News::Found { run, found });
    }

    fn work(&mut self, job: Job) {
        match job {
            Job::Search { .. } => {}
            Job::SignedIn(tokens) => {
                self.api = None;
                self.busy_until = None;
                self.recent_refused = false;
                self.keep(tokens);
                (self.deliver)(News::Connected(self.refresh.is_some()));
            }
            Job::SignOut => self.forget(),
            Job::Playlists => {
                self.look_at_recent();
                let list = self.ask(&playlists()).and_then(|json| read_playlists(&json).ok_or(Trouble::Refused));
                let list = list.map(|mut list| {
                    sort(&mut list, &self.recent);
                    list
                });
                (self.deliver)(News::Playlists(list));
            }
            Job::Queue { run } => {
                let queue = self.queue();
                (self.deliver)(News::Queue { run, queue });
            }
            Job::Save { uri, on } => {
                let done = self.ask(&save(&uri, on)).map(drop);
                (self.deliver)(News::Saved { uri, on, done });
            }
            Job::Skip(count) => {
                for step in 0..count {
                    if step > 0 {
                        std::thread::sleep(SKIP_PAUSE);
                    }
                    if let Err(trouble) = self.ask(&skip()) {
                        logfile::log(&format!("Spotify: skip failed ({trouble:?})"));
                        return;
                    }
                }
            }
            Job::Play { what, shuffled } => {
                let started = Instant::now();
                match self.play(&what, shuffled) {
                    Ok(()) => {
                        (self.deliver)(News::Playing);
                        if let Playable::Playlist { uri } = what {
                            self.remember(vec![uri]);
                        }
                    }
                    Err(trouble) => {
                        logfile::log(&format!("Spotify: play failed ({trouble:?})"));
                        (self.deliver)(News::PlayFailed { trouble, after: started.elapsed() });
                    }
                }
            }
        }
    }

    /// Playlists played in Spotify itself, here or on another device. Without an answer, the
    /// order stays as it was.
    fn look_at_recent(&mut self) {
        let mut played: Vec<String> = self.ask(&player()).ok().and_then(|json| read_context(&json)).into_iter().collect();
        if !self.recent_refused {
            match self.ask(&recent()) {
                Ok(json) => played.extend(read_recent(&json)),
                Err(trouble) => self.recent_refused = trouble == Trouble::Refused,
            }
        }
        self.remember(played);
    }

    fn remember(&mut self, played: Vec<String>) {
        let recent = merge(played, &self.recent);
        if recent != self.recent {
            self.recent = recent;
            self.store();
        }
    }

    fn queue(&mut self) -> Result<(Queue, Option<bool>), Trouble> {
        let queue = read_queue(&self.ask(&queue())?).ok_or(Trouble::Refused)?;
        let liked = match &queue.playing {
            Some(song) if song.uri.starts_with("spotify:track:") => {
                self.ask(&saved(&song.uri)).ok().and_then(|json| read_saved(&json))
            }
            _ => None,
        };
        Ok((queue, liked))
    }

    /// Plays on the device in use, or on this PC, whose Spotify app is opened if needed.
    fn play(&mut self, what: &Playable, shuffled: bool) -> Result<(), Trouble> {
        match self.play_on(what, shuffled, None) {
            Err(Trouble::NoDevice) => {
                let Some(device) = self.device()? else { return Ok(()) };
                self.play_on(what, shuffled, Some(&device))
            }
            done => done,
        }
    }

    fn play_on(&mut self, what: &Playable, shuffled: bool, device: Option<&str>) -> Result<(), Trouble> {
        let mixed = if shuffled { self.ask(&shuffle(true, device)).map(drop) } else { Ok(()) };
        if device.is_none() {
            // No device in use: one is looked for.
            mixed?;
        }
        self.ask(&play(what, device))?;
        // A device that wasn't playing yet may only shuffle now. The music matters more.
        if mixed.is_err()
            && let Err(trouble) = self.ask(&shuffle(true, device))
        {
            logfile::log(&format!("Spotify: shuffle failed ({trouble:?})"));
        }
        Ok(())
    }

    /// None: something else was chosen, or the connection ended, before the app was ready.
    fn device(&mut self) -> Result<Option<String>, Trouble> {
        let this_pc = computer_name().unwrap_or_default();
        if let Some(device) = choose_device(&self.ask(&devices())?, &this_pc) {
            return Ok(Some(device));
        }
        let opened = ComApartment::new().is_ok_and(|com| open_spotify(&com, "spotify:"));
        if !opened {
            return Err(Trouble::NoDevice);
        }
        let until = Instant::now() + APP_STARTS;
        let mut searched = None;
        while Instant::now() < until {
            match self.inbox.recv_timeout(APP_LOOKED_AT) {
                Ok(newer @ (Job::Play { .. } | Job::SignOut)) => {
                    self.waiting.push_back(newer);
                    return Ok(None);
                }
                Ok(Job::Search { run, text }) => searched = Some((run, text)).filter(|(_, text)| !text.is_empty()),
                Ok(other) => self.work(other),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if let Some((run, text)) = searched.take() {
                        self.search(run, &text);
                    }
                    if let Some(device) = choose_device(&self.ask(&devices())?, &this_pc) {
                        return Ok(Some(device));
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            }
        }
        if let Some((run, text)) = searched {
            self.waiting.push_back(Job::Search { run, text });
        }
        Err(Trouble::NoDevice)
    }

    /// Sends one request with the access key, which is renewed if it ran out.
    fn ask(&mut self, call: &Call) -> Result<Vec<u8>, Trouble> {
        if let Some(until) = self.busy_until {
            // Rounded up: asking a moment too early makes the pause longer.
            let left = until.saturating_duration_since(Instant::now()).as_millis().div_ceil(1000);
            if left > 0 {
                return Err(Trouble::Busy(u32::try_from(left).unwrap_or(u32::MAX)));
            }
            self.busy_until = None;
        }
        match self.send(call) {
            Err(Trouble::SignedOut) if self.refresh.is_some() => {
                // The access key ended early. A new one, once.
                self.access = None;
                match self.send(call) {
                    Err(Trouble::SignedOut) => {
                        self.forget();
                        Err(Trouble::SignedOut)
                    }
                    answer => answer,
                }
            }
            Err(Trouble::Busy(seconds)) => {
                self.busy_until = Some(Instant::now() + Duration::from_secs(u64::from(seconds)));
                Err(Trouble::Busy(seconds))
            }
            answer => answer,
        }
    }

    fn send(&mut self, call: &Call) -> Result<Vec<u8>, Trouble> {
        let key = format!("Bearer {}", self.access()?);
        if self.api.is_none() {
            self.api = Some(HttpClient::new(API_HOST, TIMEOUT_MS).map_err(|_| Trouble::Offline)?);
        }
        let Some(api) = &self.api else { return Err(Trouble::Offline) };
        let verb = match call.verb {
            Verb::Get => HttpVerb::Get,
            Verb::Post => HttpVerb::Post,
            Verb::Put => HttpVerb::Put,
            Verb::Delete => HttpVerb::Delete,
        };
        let json = [("Authorization", key.as_str()), ("Content-Type", "application/json")];
        let headers = if call.body.is_empty() { &json[..1] } else { &json[..] };
        match api.send(verb, &call.path, headers, call.body.as_bytes(), MAX_ANSWER) {
            Ok(answer) if (200..300).contains(&answer.status) => Ok(answer.body),
            Ok(answer) => Err(trouble(answer.status, answer.retry_after, &answer.body)),
            Err(_) => {
                self.api = None;
                Err(Trouble::Offline)
            }
        }
    }

    fn access(&mut self) -> Result<String, Trouble> {
        if let Some((key, until)) = &self.access
            && Instant::now() < *until
        {
            return Ok(key.clone());
        }
        let refresh = self.refresh.clone().ok_or(Trouble::SignedOut)?;
        let accounts = HttpClient::new(ACCOUNTS_HOST, TIMEOUT_MS).map_err(|_| Trouble::Offline)?;
        let form = refresh_form(&self.client_id, &refresh);
        let answer = accounts
            .send(HttpVerb::Post, TOKEN_PATH, &[FORM], form.as_bytes(), MAX_TOKENS)
            .map_err(|_| Trouble::Offline)?;
        match answer.status {
            200 => {}
            // The user took the access back, or deleted the app at Spotify.
            400 | 401 => {
                self.forget();
                return Err(Trouble::SignedOut);
            }
            status => return Err(trouble(status, answer.retry_after, &answer.body)),
        }
        let tokens = read_tokens(&answer.body).ok_or(Trouble::Refused)?;
        let key = tokens.access.clone();
        self.keep(tokens);
        Ok(key)
    }

    fn keep(&mut self, tokens: Tokens) {
        // Renewed a minute early, so it never runs out on the way.
        let lasts = Duration::from_secs(tokens.expires_in.clamp(60, 24 * 3600) - 60);
        self.access = Some((tokens.access, Instant::now() + lasts));
        let Some(refresh) = tokens.refresh else { return };
        if self.refresh.as_ref() == Some(&refresh) {
            return;
        }
        self.refresh = Some(refresh);
        self.store();
    }

    fn store(&self) {
        let Some(refresh) = self.refresh.clone() else { return };
        let kept = Kept { client_id: self.client_id.clone(), refresh, recent: self.recent.clone() };
        if let (Some(path), Some(bytes)) = (path(), serde_json::to_vec(&kept).ok().and_then(|json| protect(&json))) {
            // A virus scanner may hold the old file for a moment. Without the new key, the
            // connection would be gone at the next start.
            let written = (0..3).any(|again| {
                if again > 0 {
                    std::thread::sleep(Duration::from_millis(100));
                }
                write_replacing(&path, &bytes)
            });
            if !written {
                logfile::log("Spotify: the connection could not be saved");
            }
        }
    }

    fn forget(&mut self) {
        self.refresh = None;
        self.recent.clear();
        self.access = None;
        self.api = None;
        if let Some(path) = path() {
            let _ = std::fs::remove_file(path);
        }
        (self.deliver)(News::Connected(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_playlists_played_come_first() {
        let uris = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        let recent = merge(uris(&["b", "a"]), &uris(&["c", "b", "d"]));
        assert_eq!(recent, ["b", "a", "c", "d"]);
        let playlist = |uri: &str| Playlist { uri: uri.to_owned(), name: String::new(), songs: None, cover: None };
        let mut list: Vec<Playlist> = ["x", "a", "y", "b"].into_iter().map(playlist).collect();
        sort(&mut list, &recent);
        assert_eq!(list.iter().map(|playlist| playlist.uri.as_str()).collect::<Vec<_>>(), ["b", "a", "x", "y"]);
        let mut many = vec![playlist("x"); 50];
        many[49] = playlist("a");
        sort(&mut many, &recent);
        assert_eq!((many.len(), many[0].uri.as_str()), (SHOWN, "a"), "also from far down");
        assert_eq!(merge(Vec::new(), &recent), recent);
    }
}
