//! What other apps are playing, and their buttons and timeline, through the
//! media controls Windows itself shows (`Windows.Media.Control`). No account and no
//! network; nothing is read while nobody is watching.

use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Foundation::AsyncOperationCompletedHandler;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapBounds, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode,
};
use windows::Media::MediaPlaybackAutoRepeatMode as RepeatMode;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackControls as Controls,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

use crate::apps::IconPixels;

/// How often the player is looked at while watching, and right after a button.
const LOOK_EVERY: Duration = Duration::from_millis(500);
const LOOK_SOON: Duration = Duration::from_millis(100);
const SOON: Duration = Duration::from_millis(1500);
/// Players often send the new title first and its cover a moment later.
const COVER_SETTLES: Duration = Duration::from_secs(3);
/// A player that hangs must not hold up the thread for good.
const ANSWER_WITHIN: Duration = Duration::from_secs(1);

/// Windows counts time in steps of 100 ns, and dates from 1601.
const TICKS_PER_SECOND: i64 = 10_000_000;
const UNIX_EPOCH_SECONDS: i64 = 11_644_473_600;
/// Longer than this is a live stream, which has no length to show.
const LONGEST: i64 = 100 * 3600 * TICKS_PER_SECOND;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    Off,
    /// The album or playlist.
    All,
    /// The same song.
    One,
}

/// Where a song is, as its player last said. Players say so only now and then:
/// [`position`](Self::position) works out the time in between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timeline {
    pub length: Duration,
    position: Duration,
    /// When the player said so (Windows time).
    said_at: i64,
    /// Speed in percent: videos can run faster.
    rate: u32,
    /// The player can jump to another position.
    pub can_seek: bool,
}

impl Timeline {
    pub fn position(&self, playing: bool) -> Duration {
        self.position_at(windows_now(), playing)
    }

    fn position_at(&self, now: i64, playing: bool) -> Duration {
        let since = if playing { duration(now.saturating_sub(self.said_at)) } else { Duration::ZERO };
        (self.position + since * self.rate / 100).min(self.length)
    }

    /// This timeline after a jump, until the player confirms it.
    #[must_use]
    pub fn moved_to(&self, position: Duration) -> Self {
        Self { position: position.min(self.length), said_at: windows_now(), ..self.clone() }
    }
}

fn windows_now() -> i64 {
    let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    UNIX_EPOCH_SECONDS * TICKS_PER_SECOND + ticks(since_1970)
}

fn ticks(duration: Duration) -> i64 {
    i64::try_from(duration.as_nanos() / 100).unwrap_or(i64::MAX)
}

fn duration(ticks: i64) -> Duration {
    Duration::from_micros(u64::try_from(ticks / 10).unwrap_or(0))
}

/// The picture of a song, square, in the two sizes asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cover {
    pub small: IconPixels,
    pub large: IconPixels,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NowPlaying {
    /// The player, as it calls itself to Windows.
    pub app: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Not every player sends one.
    pub cover: Option<Cover>,
    /// `false`: paused.
    pub playing: bool,
    pub can_play_pause: bool,
    pub can_previous: bool,
    pub can_next: bool,
    /// `None`: the player has no such button.
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    /// `None`: a live stream, or the player doesn't say.
    pub timeline: Option<Timeline>,
}

/// Width and height of the covers in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CoverSizes {
    small: u32,
    large: u32,
}

enum Job {
    /// `None`: stop looking.
    Watch(Option<MediaSource>, CoverSizes),
    Order(Order),
}

/// Something for the player to do.
enum Order {
    Press(MediaKey),
    Shuffle(bool),
    Repeat(Repeat),
    Seek(Duration),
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

    /// `small` and `large`: width and height of the covers in pixels.
    pub fn watch(&self, source: Option<MediaSource>, small: u32, large: u32) {
        let _ = self.jobs.send(Job::Watch(source, CoverSizes { small, large }));
    }

    /// Presses a button of the player being watched.
    pub fn press(&self, key: MediaKey) {
        let _ = self.jobs.send(Job::Order(Order::Press(key)));
    }

    pub fn shuffle(&self, on: bool) {
        let _ = self.jobs.send(Job::Order(Order::Shuffle(on)));
    }

    pub fn repeat(&self, repeat: Repeat) {
        let _ = self.jobs.send(Job::Order(Order::Repeat(repeat)));
    }

    /// Jumps to a position in the song.
    pub fn seek(&self, position: Duration) {
        let _ = self.jobs.send(Job::Order(Order::Seek(position)));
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
    Song(Box<NowPlaying>),
}

fn run(queue: &mpsc::Receiver<Job>, changed: impl Fn(Option<NowPlaying>)) {
    let mut manager: Option<Manager> = None;
    let mut watching: Option<MediaSource> = None;
    let mut last_source: Option<MediaSource> = None;
    let mut last: Option<NowPlaying> = None;
    let mut soon_until = Instant::now();
    let mut cover_sizes = CoverSizes::default();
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
        let mut refused = false;
        match job {
            Some(Job::Watch(source, sizes)) => {
                watching = source;
                cover_sizes = sizes;
                report = true;
            }
            Some(Job::Order(order)) => {
                let done = watching
                    .and_then(|source| session(manager.as_ref()?, source))
                    .is_some_and(|session| obey(&session, &order));
                // The panel already shows a jump: put it back if the player refused.
                refused = !done;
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
        let seen = session.map_or(Seen::Nothing, |session| look(&session, cover_sizes, known));
        let now = match seen {
            Seen::Nothing => None,
            Seen::Changing => last.clone(),
            Seen::Song(song) => Some(*song),
        };
        if let Some(now) = &now
            && last.as_ref().is_none_or(|last| !same_song(last, &now.title, &now.artist))
        {
            cover_until = Instant::now() + COVER_SETTLES;
        }
        if report || refused || now != last {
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
pub fn is_spotify(app_id: &str) -> bool {
    let id = app_id.to_lowercase();
    id == "spotify.exe" || id.starts_with("spotifyab.spotifymusic_")
}

fn same_song(playing: &NowPlaying, title: &str, artist: &str) -> bool {
    playing.title == title && playing.artist == artist
}

/// `known`: as last seen; the cover isn't read again while the song is the same.
fn look(session: &Session, cover_sizes: CoverSizes, known: Option<&NowPlaying>) -> Seen {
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
    let album = song.AlbumTitle().map(|album| album.to_string_lossy()).unwrap_or_default();
    let cover = match known {
        Some(known) if same_song(known, &title, &artist) => known.cover.clone(),
        _ => cover(&song, cover_sizes),
    };
    let playing = status == Status::Playing;
    let controls = info.Controls().ok();
    let can = |enabled: fn(&Controls) -> windows_core::Result<bool>| {
        controls.as_ref().is_some_and(|controls| enabled(controls).unwrap_or(false))
    };
    let shuffle = can(Controls::IsShuffleEnabled)
        .then(|| info.IsShuffleActive().and_then(|active| active.Value()).unwrap_or(false));
    let repeat = can(Controls::IsRepeatEnabled).then(|| {
        match info.AutoRepeatMode().and_then(|mode| mode.Value()) {
            Ok(RepeatMode::List) => Repeat::All,
            Ok(RepeatMode::Track) => Repeat::One,
            _ => Repeat::Off,
        }
    });
    let rate = info.PlaybackRate().and_then(|rate| rate.Value()).ok().filter(|rate| *rate > 0.0).unwrap_or(1.0);
    Seen::Song(Box::new(NowPlaying {
        app: session.SourceAppUserModelId().map(|id| id.to_string_lossy()).unwrap_or_default(),
        title,
        artist,
        album,
        cover,
        playing,
        can_play_pause: can(if playing { Controls::IsPauseEnabled } else { Controls::IsPlayEnabled }),
        can_previous: can(Controls::IsPreviousEnabled),
        can_next: can(Controls::IsNextEnabled),
        shuffle,
        repeat,
        timeline: timeline(session, rate, can(Controls::IsPlaybackPositionEnabled)),
    }))
}

fn timeline(session: &Session, rate: f64, can_seek: bool) -> Option<Timeline> {
    let timeline = session.GetTimelineProperties().ok()?;
    let start = timeline.StartTime().ok()?.duration;
    let length = timeline.EndTime().ok()?.duration.checked_sub(start)?;
    if !(TICKS_PER_SECOND..=LONGEST).contains(&length) {
        return None;
    }
    let position = timeline.Position().ok()?.duration.saturating_sub(start);
    Some(Timeline {
        length: duration(length),
        position: duration(position),
        said_at: timeline.LastUpdatedTime().ok()?.universal_time,
        rate: (rate.min(16.0) * 100.0).round() as u32,
        can_seek,
    })
}

/// Decodes a downloaded JPEG/PNG and scales it to a square of `size` pixels (premultiplied RGBA), through Windows.
pub fn decode_picture(bytes: &[u8], size: u32) -> Option<IconPixels> {
    if bytes.is_empty() || size == 0 || u32::try_from(bytes.len()).is_err() {
        return None;
    }
    // `windows-core` initialises the process MTA on demand when activating WinRT classes,
    // so this works on worker threads that have not initialised COM or WinRT.
    let stream = InMemoryRandomAccessStream::new().ok()?;
    let writer = DataWriter::CreateDataWriter(&stream).ok()?;
    writer.WriteBytes(bytes).ok()?;
    finish!(writer.StoreAsync())?;
    let _ = writer.DetachStream();
    stream.Seek(0).ok()?;
    let decoder = finish!(BitmapDecoder::CreateAsync(&stream))?;
    square(&decoder, size)
}

fn cover(song: &Properties, sizes: CoverSizes) -> Option<Cover> {
    let stream = finish!(song.Thumbnail().and_then(|picture| picture.OpenReadAsync()))?;
    let decoder = finish!(BitmapDecoder::CreateAsync(&stream))?;
    Some(Cover { small: square(&decoder, sizes.small)?, large: square(&decoder, sizes.large)? })
}

/// The middle of the picture, `size` pixels wide and high. Video pictures are wider.
fn square(decoder: &BitmapDecoder, size: u32) -> Option<IconPixels> {
    let expected = (size as usize).checked_mul(size as usize)?.checked_mul(4)?;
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
    (rgba.len() == expected).then_some(IconPixels { width: size, height: size, rgba })
}

/// The scaled width and height that just cover a square of `size`. Not for extremely long
/// pictures: Windows scales the whole picture, which would take a lot of memory.
fn fill(width: u32, height: u32, size: u32) -> Option<(u32, u32)> {
    let short = u64::from(width.min(height));
    if short == 0 || size == 0 || u64::from(width.max(height)) > 16 * short {
        return None;
    }
    let scale = |side: u32| u32::try_from((u64::from(side) * u64::from(size)).div_ceil(short)).ok();
    Some((scale(width)?, scale(height)?))
}

/// Whether the player did it.
fn obey(session: &Session, order: &Order) -> bool {
    finish!(match order {
        Order::Press(MediaKey::Previous) => session.TrySkipPreviousAsync(),
        Order::Press(MediaKey::Play) => session.TryPlayAsync(),
        Order::Press(MediaKey::Pause) => session.TryPauseAsync(),
        Order::Press(MediaKey::Next) => session.TrySkipNextAsync(),
        Order::Shuffle(on) => session.TryChangeShuffleActiveAsync(*on),
        Order::Repeat(repeat) => session.TryChangeAutoRepeatModeAsync(match repeat {
            Repeat::Off => RepeatMode::None,
            Repeat::All => RepeatMode::List,
            Repeat::One => RepeatMode::Track,
        }),
        Order::Seek(position) => session
            .GetTimelineProperties()
            .and_then(|timeline| timeline.StartTime())
            .and_then(|start| session.TryChangePlaybackPositionAsync(start.duration.saturating_add(ticks(*position)))),
    })
    .unwrap_or(false)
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
        assert_eq!(fill(65_535, 1, 28), None);
    }

    #[test]
    fn works_out_the_position_between_two_reports() {
        let second = TICKS_PER_SECOND;
        let song = Timeline {
            length: Duration::from_secs(200),
            position: Duration::from_secs(50),
            said_at: 1000 * second,
            rate: 100,
            can_seek: true,
        };
        assert_eq!(song.position_at(1010 * second, true), Duration::from_secs(60));
        assert_eq!(song.position_at(1010 * second, false), Duration::from_secs(50), "paused");
        assert_eq!(song.position_at(9000 * second, true), Duration::from_secs(200), "not past the end");
        assert_eq!(song.position_at(990 * second, true), Duration::from_secs(50), "clock set back");
        let fast = Timeline { rate: 150, ..song.clone() };
        assert_eq!(fast.position_at(1010 * second, true), Duration::from_secs(65));
        let moved = song.moved_to(Duration::from_secs(500));
        assert_eq!(moved.position(false), Duration::from_secs(200));
        assert!(song.moved_to(Duration::from_secs(20)).position(true) < Duration::from_secs(21));
    }

    #[test]
    fn knows_spotify() {
        assert!(is_spotify("Spotify.exe"));
        assert!(is_spotify("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"));
        assert!(!is_spotify("Chrome"));
        assert!(!is_spotify("NotSpotify.exe"));
        assert!(!is_spotify(""));
    }

    #[test]
    fn decodes_a_tiny_png_and_refuses_garbage() {
        // 2x2 solid red RGBA PNG.
        const RED_PNG: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
            0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x08, 0x06, 0x00, 0x00, 0x00, 0x72, 0xB6, 0x0D,
            0x24, 0x00, 0x00, 0x00, 0x01, 0x73, 0x52, 0x47, 0x42, 0x00, 0xAE, 0xCE, 0x1C, 0xE9, 0x00, 0x00,
            0x00, 0x04, 0x67, 0x41, 0x4D, 0x41, 0x00, 0x00, 0xB1, 0x8F, 0x0B, 0xFC, 0x61, 0x05, 0x00, 0x00,
            0x00, 0x09, 0x70, 0x48, 0x59, 0x73, 0x00, 0x00, 0x0E, 0xC3, 0x00, 0x00, 0x0E, 0xC3, 0x01, 0xC7,
            0x6F, 0xA8, 0x64, 0x00, 0x00, 0x00, 0x11, 0x49, 0x44, 0x41, 0x54, 0x18, 0x57, 0x63, 0xF8, 0xCF,
            0xC0, 0xF0, 0x1F, 0x84, 0x19, 0x60, 0x0C, 0x00, 0x47, 0xCA, 0x07, 0xF9, 0x3C, 0xE4, 0x09, 0x0A,
            0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        // Run on a fresh thread without COM/WinRT initialisation.
        let Ok(Some(picture)) = std::thread::spawn(|| decode_picture(RED_PNG, 4)).join() else {
            panic!("valid png should decode");
        };
        assert_eq!((picture.width, picture.height), (4, 4));
        assert_eq!(picture.rgba.len(), 4 * 4 * 4);
        assert!(picture.rgba.as_chunks::<4>().0.iter().all(|px| *px == [255, 0, 0, 255]));

        assert_eq!(decode_picture(b"not an image at all", 16), None);
        assert_eq!(decode_picture(&RED_PNG[..20], 16), None);
        assert_eq!(decode_picture(b"", 16), None);
        assert_eq!(decode_picture(RED_PNG, 0), None);
    }
}
