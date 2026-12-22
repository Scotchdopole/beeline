//! What other apps are playing, and their play, pause and skip buttons, through the
//! media controls Windows itself shows (`Windows.Media.Control`). No account and no
//! network; nothing is read while nobody is watching.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows::Foundation::AsyncOperationCompletedHandler;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapBounds, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode,
};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackControls as Controls,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

use crate::apps::IconPixels;

/// How often the player is looked at while watching, and right after a button.
const LOOK_EVERY: Duration = Duration::from_millis(500);
const LOOK_SOON: Duration = Duration::from_millis(100);
const SOON: Duration = Duration::from_millis(1500);
/// Players often send the new title first and its cover a moment later.
const COVER_SETTLES: Duration = Duration::from_secs(3);
/// A player that hangs must not hold up the thread for good.
const ANSWER_WITHIN: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaSource {
    /// The player Windows treats as the current one.
    System,
    /// Only the Spotify app.
    Spotify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKey {
    Previous,
    Play,
    Pause,
    Next,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    /// Square, in the size asked for. Not every player sends one.
    pub cover: Option<IconPixels>,
    /// `false`: paused.
    pub playing: bool,
    pub can_play_pause: bool,
    pub can_previous: bool,
    pub can_next: bool,
}

enum Job {
    /// `None`: stop looking. With the size of the covers in pixels.
    Watch(Option<MediaSource>, u32),
    Press(MediaKey),
}

/// Watches the players on its own thread, which sleeps while there is nothing to watch.
pub struct MediaPlayers {
    jobs: mpsc::Sender<Job>,
}

impl MediaPlayers {
    /// `changed` runs on the media thread: once after each [`watch`](Self::watch), then
    /// whenever something changes.
    pub fn start(changed: impl Fn(Option<NowPlaying>) + Send + 'static) -> Option<Self> {
        let (jobs, queue) = mpsc::channel();
        std::thread::Builder::new().name("beeline-media".into()).spawn(move || run(&queue, changed)).ok()?;
        Some(Self { jobs })
    }

    /// `cover_size`: width and height of the covers in pixels.
    pub fn watch(&self, source: Option<MediaSource>, cover_size: u32) {
        let _ = self.jobs.send(Job::Watch(source, cover_size));
    }

    /// Presses a button of the player being watched.
    pub fn press(&self, key: MediaKey) {
        let _ = self.jobs.send(Job::Press(key));
    }
}

/// Waits for a WinRT operation, but not forever.
macro_rules! finish {
    ($operation:expr) => {{
        let (done, finished) = mpsc::channel();
        $operation.ok().and_then(|operation| {
            // Only the signal crosses threads; the result is taken on this one.
            let handler = AsyncOperationCompletedHandler::new(move |_, _| {
                let _ = done.send(());
                Ok(())
            });
            operation.SetCompleted(&handler).ok()?;
            finished.recv_timeout(ANSWER_WITHIN).ok()?;
            operation.GetResults().ok()
        })
    }};
}

enum Seen {
    Nothing,
    /// Between two songs: whatever was shown stays.
    Changing,
    Song(NowPlaying),
}

fn run(queue: &mpsc::Receiver<Job>, changed: impl Fn(Option<NowPlaying>)) {
    let mut manager: Option<Manager> = None;
    let mut watching: Option<MediaSource> = None;
    let mut last_source: Option<MediaSource> = None;
    let mut last: Option<NowPlaying> = None;
    let mut soon_until = Instant::now();
    let mut cover_size = 0;
    let mut cover_until = Instant::now();
    loop {
        let job = if watching.is_some() {
            let wait = if Instant::now() < soon_until { LOOK_SOON } else { LOOK_EVERY };
            match queue.recv_timeout(wait) {
                Ok(job) => Some(job),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match queue.recv() {
                Ok(job) => Some(job),
                Err(mpsc::RecvError) => return,
            }
        };
        let mut report = false;
        match job {
            Some(Job::Watch(source, size)) => {
                watching = source;
                cover_size = size;
                report = true;
            }
            Some(Job::Press(key)) => {
                if let (Some(manager), Some(source)) = (&manager, watching)
                    && let Some(session) = session(manager, source)
                {
                    press(&session, key);
                }
                soon_until = Instant::now() + SOON;
            }
            None => {}
        }
        let Some(source) = watching else { continue };
        if last_source != Some(source) {
            // Another player's song must not stand in for this one.
            last_source = Some(source);
            last = None;
        }
        if manager.is_none() {
            manager = finish!(Manager::RequestAsync());
        }
        let known = if report || Instant::now() < cover_until { None } else { last.as_ref() };
        let session = manager.as_ref().and_then(|manager| session(manager, source));
        let seen = session.map_or(Seen::Nothing, |session| look(&session, cover_size, known));
        let now = match seen {
            Seen::Nothing => None,
            Seen::Changing => last.clone(),
            Seen::Song(song) => Some(song),
        };
        if let Some(now) = &now
            && last.as_ref().is_none_or(|last| !same_song(last, &now.title, &now.artist))
        {
            cover_until = Instant::now() + COVER_SETTLES;
        }
        if report || now != last {
            changed(now.clone());
            last = now;
        }
    }
}

fn session(manager: &Manager, source: MediaSource) -> Option<Session> {
    match source {
        MediaSource::System => manager.GetCurrentSession().ok(),
        MediaSource::Spotify => {
            let sessions = manager.GetSessions().ok()?;
            sessions.into_iter().find(|s| s.SourceAppUserModelId().is_ok_and(|id| is_spotify(&id.to_string_lossy())))
        }
    }
}

/// The app from Spotify's website or the one from the Microsoft Store.
fn is_spotify(app_id: &str) -> bool {
    let id = app_id.to_lowercase();
    id == "spotify.exe" || id.starts_with("spotifyab.spotifymusic_")
}

fn same_song(playing: &NowPlaying, title: &str, artist: &str) -> bool {
    playing.title == title && playing.artist == artist
}

/// `known`: as last seen; the cover isn't read again while the song is the same.
fn look(session: &Session, cover_size: u32, known: Option<&NowPlaying>) -> Seen {
    let Ok(info) = session.GetPlaybackInfo() else { return Seen::Nothing };
    let status = info.PlaybackStatus().unwrap_or(Status::Closed);
    if status == Status::Closed || status == Status::Stopped {
        return Seen::Nothing;
    }
    let Some(song) = finish!(session.TryGetMediaPropertiesAsync()) else { return Seen::Changing };
    let title = song.Title().map(|title| title.to_string_lossy()).unwrap_or_default();
    if status == Status::Changing || title.trim().is_empty() {
        return Seen::Changing;
    }
    let artist = song.Artist().map(|artist| artist.to_string_lossy()).unwrap_or_default();
    let cover = match known {
        Some(known) if same_song(known, &title, &artist) => known.cover.clone(),
        _ => cover(&song, cover_size),
    };
    let playing = status == Status::Playing;
    let controls = info.Controls().ok();
    let can = |enabled: fn(&Controls) -> windows_core::Result<bool>| {
        controls.as_ref().is_some_and(|controls| enabled(controls).unwrap_or(false))
    };
    Seen::Song(NowPlaying {
        title,
        artist,
        cover,
        playing,
        can_play_pause: can(if playing { Controls::IsPauseEnabled } else { Controls::IsPlayEnabled }),
        can_previous: can(Controls::IsPreviousEnabled),
        can_next: can(Controls::IsNextEnabled),
    })
}

/// The middle of the song's picture, `size` pixels wide and high. Video pictures are wider.
fn cover(song: &Properties, size: u32) -> Option<IconPixels> {
    let stream = finish!(song.Thumbnail().and_then(|picture| picture.OpenReadAsync()))?;
    let decoder = finish!(BitmapDecoder::CreateAsync(&stream))?;
    let (width, height) = fill(decoder.PixelWidth().ok()?, decoder.PixelHeight().ok()?, size)?;
    let transform = BitmapTransform::new().ok()?;
    transform.SetScaledWidth(width).ok()?;
    transform.SetScaledHeight(height).ok()?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant).ok()?;
    let middle = BitmapBounds { X: (width - size) / 2, Y: (height - size) / 2, Width: size, Height: size };
    transform.SetBounds(middle).ok()?;
    let pixels = finish!(decoder.GetPixelDataTransformedAsync(
        BitmapPixelFormat::Rgba8,
        BitmapAlphaMode::Premultiplied,
        &transform,
        ExifOrientationMode::IgnoreExifOrientation,
        ColorManagementMode::DoNotColorManage,
    ))?;
    let rgba = pixels.DetachPixelData().ok()?.to_vec();
    (rgba.len() == size as usize * size as usize * 4).then_some(IconPixels { width: size, height: size, rgba })
}

/// The scaled width and height that just cover a square of `size`.
fn fill(width: u32, height: u32, size: u32) -> Option<(u32, u32)> {
    let short = u64::from(width.min(height));
    if short == 0 || size == 0 {
        return None;
    }
    let scale = |side: u32| u32::try_from((u64::from(side) * u64::from(size)).div_ceil(short)).ok();
    Some((scale(width)?, scale(height)?))
}

fn press(session: &Session, key: MediaKey) {
    // A player that refuses simply goes on as before, which the next look shows.
    let _: Option<bool> = finish!(match key {
        MediaKey::Previous => session.TrySkipPreviousAsync(),
        MediaKey::Play => session.TryPlayAsync(),
        MediaKey::Pause => session.TryPauseAsync(),
        MediaKey::Next => session.TrySkipNextAsync(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_fill_the_square() {
        assert_eq!(fill(300, 300, 28), Some((28, 28)));
        assert_eq!(fill(150, 83, 28), Some((51, 28)));
        assert_eq!(fill(83, 150, 28), Some((28, 51)));
        assert_eq!(fill(10, 10, 42), Some((42, 42)));
        assert_eq!(fill(0, 10, 28), None);
    }

    #[test]
    fn knows_spotify() {
        assert!(is_spotify("Spotify.exe"));
        assert!(is_spotify("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"));
        assert!(!is_spotify("Chrome"));
        assert!(!is_spotify("NotSpotify.exe"));
        assert!(!is_spotify(""));
    }
}
