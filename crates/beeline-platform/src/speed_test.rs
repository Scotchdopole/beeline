//! The speed of the internet connection, measured with the public servers of LibreSpeed:
//! the nearest one that works is chosen, then come its ping and a few seconds of downloading
//! and of uploading over several connections at once. The data is thrown away. Dropping [`SpeedTest`] stops it.

use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::http::{Connection, HttpError, https_get};

const LIST_HOST: &str = "librespeed.org";
const LIST_PATH: &str = "/backend-servers/servers.php";
/// The list has about 6 kB.
const LIST_BYTES: usize = 256 * 1024;
/// Most servers asked how near they are, and most tried until one works.
const MOST_SERVERS: usize = 64;
const MOST_TRIED: usize = 4;
const TIMEOUT_MS: i32 = 5_000;
const CHECK_TIMEOUT_MS: i32 = 2_000;
const PINGS: usize = 10;
const PING_TIMEOUT: Duration = Duration::from_secs(1);
/// Most addresses of one server tried: the first may be IPv6 on a line where that is broken.
const MOST_ADDRESSES: usize = 4;
/// One connection rarely fills a fast line.
const CONNECTIONS: usize = 4;
/// Each direction is measured this long, or shorter on a fast line: that is precise enough
/// sooner, and five seconds would use hundreds of megabytes.
const LENGTH: Duration = Duration::from_secs(5);
const SHORTEST: Duration = Duration::from_millis(2_500);
const ENOUGH_BYTES: u64 = 50_000_000;
/// Connections start slowly: what they carry in this time doesn't count in the result.
const WARM_UP: Duration = Duration::from_millis(1_000);
/// How far back the speed shown meanwhile looks.
const WINDOW: Duration = Duration::from_millis(1_000);
const REPORT_EVERY: Duration = Duration::from_millis(200);
/// Megabytes of one download; a connection asks again when it is through.
const DOWNLOAD_SIZE: u32 = 100;
/// Of one upload, as in LibreSpeed's own page: servers refuse much larger ones.
const UPLOAD_BYTES: u32 = 20_000_000;
const READ_BYTES: usize = 64 * 1024;
/// Small, so that a slow upload still moves evenly.
const WRITE_BYTES: usize = 16 * 1024;
/// Of the answer to an upload, which is empty on a working server.
const UPLOAD_ANSWER_BYTES: usize = 64 * 1024;
/// How long the connections of one direction get to end before the other one starts.
const ENDING: Duration = Duration::from_millis(500);
/// Of the bar, before the first direction starts.
const PING_PART: f32 = 0.06;

/// A server to test with, reached over HTTPS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeedServer {
    /// Where it is and who runs it.
    pub name: String,
    pub host: String,
    /// Starting with a slash.
    pub download: String,
    pub upload: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeedPhase {
    /// Finding a server and its ping.
    Ping,
    Download,
    Upload,
    Done,
}

/// How far the test is and what it found so far.
#[derive(Clone, Debug, PartialEq)]
pub struct SpeedProgress {
    pub phase: SpeedPhase,
    /// Of the whole test, 0 to 1.
    pub part: f32,
    pub ping_ms: Option<f64>,
    /// In megabits a second.
    pub download: Option<f64>,
    pub upload: Option<f64>,
    /// Data used so far, both ways.
    pub bytes: u64,
    /// The name of the server, once chosen.
    pub server: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeedError {
    /// No connection, or it was lost.
    Unreachable,
    /// No server works, or it refuses.
    Busy,
}

impl From<HttpError> for SpeedError {
    fn from(error: HttpError) -> Self {
        match error {
            HttpError::Status(_) | HttpError::TooLarge => Self::Busy,
            HttpError::Unreachable => Self::Unreachable,
        }
    }
}

/// A running test. It stops when this is dropped, and nothing is reported any more.
pub struct SpeedTest {
    stop: Arc<AtomicBool>,
}

impl SpeedTest {
    /// Starts at once, on a thread of its own. `read_list` reads the servers from the list
    /// that was downloaded. `report` is called there, a few times a second.
    /// The last call has [`SpeedPhase::Done`] or an error.
    pub fn start(
        read_list: fn(&[u8]) -> Vec<SpeedServer>,
        report: impl Fn(Result<SpeedProgress, SpeedError>) + Send + 'static,
    ) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let run = move || {
            let outcome = run(read_list, &stopped, &|progress| {
                if !stopped.load(Ordering::Relaxed) {
                    report(Ok(progress));
                }
            });
            if let Err(error) = outcome
                && !stopped.load(Ordering::Relaxed)
            {
                report(Err(error));
            }
        };
        std::thread::Builder::new().name("beeline-speed".into()).spawn(run).ok()?;
        Some(Self { stop })
    }
}

impl Drop for SpeedTest {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn run(
    read_list: fn(&[u8]) -> Vec<SpeedServer>,
    stop: &Arc<AtomicBool>,
    report: &dyn Fn(SpeedProgress),
) -> Result<(), SpeedError> {
    let mut now = SpeedProgress {
        phase: SpeedPhase::Ping,
        part: 0.0,
        ping_ms: None,
        download: None,
        upload: None,
        bytes: 0,
        server: String::new(),
    };
    report(now.clone());
    let list = https_get(LIST_HOST, LIST_PATH, LIST_BYTES, TIMEOUT_MS)?;
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    let Some(server) = nearest(read_list(&list), stop)? else { return Ok(()) };
    now.server.clone_from(&server.name);
    now.ping_ms = ping(&server.host, PINGS, stop);
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }

    for phase in [SpeedPhase::Download, SpeedPhase::Upload] {
        now.phase = phase;
        let (start, before) = if phase == SpeedPhase::Download { (PING_PART, 0) } else { ((1.0 + PING_PART) / 2.0, now.bytes) };
        let found = transfer(phase, &server, stop, &mut |part, bytes, speed| {
            now.part = start + part * (1.0 - PING_PART) / 2.0;
            now.bytes = before + bytes;
            // After a short stall the last number stays.
            let shown = if phase == SpeedPhase::Upload { &mut now.upload } else { &mut now.download };
            *shown = speed.or(*shown);
            report(now.clone());
        })?;
        if !found {
            return Ok(());
        }
    }
    now.phase = SpeedPhase::Done;
    now.part = 1.0;
    report(now);
    Ok(())
}

/// The time to the server and back, in milliseconds: how long a bare connection takes to be
/// accepted. A request would also count the time the server spends on its answer. Single
/// failures don't matter. `None`: not reached this way.
fn ping(host: &str, count: usize, stop: &AtomicBool) -> Option<f64> {
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    let connect = |address: &SocketAddr| {
        let started = Instant::now();
        TcpStream::connect_timeout(address, PING_TIMEOUT).ok()?;
        Some(started.elapsed().as_secs_f64() * 1000.0)
    };
    let mut addresses = (host, 443).to_socket_addrs().ok()?.filter(|address| is_public(address.ip())).take(MOST_ADDRESSES);
    let (address, first) = addresses.find_map(|address| {
        let time = if stop.load(Ordering::Relaxed) { None } else { connect(&address) };
        Some((address, time?))
    })?;
    let mut times = vec![first];
    for _ in 1..count {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        times.extend(connect(&address));
    }
    median(times)
}

/// Not this PC and not its own network: a server in the list must not lead there.
fn is_public(address: IpAddr) -> bool {
    let local = match address.to_canonical() {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_broadcast(),
        IpAddr::V6(v6) => v6.is_unique_local() || v6.is_unicast_link_local(),
    };
    let address = address.to_canonical();
    !(local || address.is_loopback() || address.is_unspecified() || address.is_multicast())
}

/// The server with the shortest ping that also works. `None`: stopped.
fn nearest(mut servers: Vec<SpeedServer>, stop: &AtomicBool) -> Result<Option<SpeedServer>, SpeedError> {
    servers.truncate(MOST_SERVERS);
    // All at once: one after another would take seconds.
    let pings: Vec<Option<f64>> = std::thread::scope(|scope| {
        let asked: Vec<_> = servers
            .iter()
            .map(|server| {
                let ask = || ping(&server.host, 2, stop);
                std::thread::Builder::new().name("beeline-speed-ping".into()).spawn_scoped(scope, ask).ok()
            })
            .collect();
        asked.into_iter().map(|asked| asked.and_then(|asked| asked.join().ok()).flatten()).collect()
    });
    let mut near: Vec<(f64, SpeedServer)> =
        pings.into_iter().zip(servers).filter_map(|(ping, server)| Some((ping?, server))).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, server) in near.into_iter().take(MOST_TRIED) {
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        if works(&server).is_ok() {
            return Ok(Some(server));
        }
    }
    if stop.load(Ordering::Relaxed) { Ok(None) } else { Err(SpeedError::Busy) }
}

/// Whether the server starts sending data. The rest of it isn't read.
fn works(server: &SpeedServer) -> Result<(), HttpError> {
    let connection = Connection::new(&server.host, CHECK_TIMEOUT_MS)?.without_redirects();
    let request = connection.get(&format!("{}?ckSize=1", server.download))?;
    request.answer()?;
    if request.read(&mut [0; 1024])? > 0 { Ok(()) } else { Err(HttpError::Unreachable) }
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}

/// How much of one direction is through, 0 to 1.
fn part_done(time: Duration, bytes: u64) -> f32 {
    let enough = (bytes as f32 / ENOUGH_BYTES as f32).min(time.as_secs_f32() / SHORTEST.as_secs_f32());
    enough.max(time.as_secs_f32() / LENGTH.as_secs_f32()).min(1.0)
}

/// Moves data over several connections until [`part_done`]. `each` gets that part, the
/// bytes so far and the speed; its last call has the result. `false`: stopped.
fn transfer(
    phase: SpeedPhase,
    server: &SpeedServer,
    stop: &Arc<AtomicBool>,
    each: &mut dyn FnMut(f32, u64, Option<f64>),
) -> Result<bool, SpeedError> {
    let moved = Arc::new(AtomicU64::new(0));
    let over = Arc::new(AtomicBool::new(false));
    let (tell, failures) = mpsc::channel();
    for _ in 0..CONNECTIONS {
        let (moved, ended, stopped, tell) = (moved.clone(), over.clone(), stop.clone(), tell.clone());
        let server = server.clone();
        let work = move || {
            let over = || ended.load(Ordering::Relaxed) || stopped.load(Ordering::Relaxed);
            let result = if phase == SpeedPhase::Upload { upload(&server, &moved, &over) } else { download(&server, &moved, &over) };
            if let Err(error) = result {
                let _ = tell.send(error);
            }
        };
        if std::thread::Builder::new().name("beeline-speed-line".into()).spawn(work).is_err() {
            over.store(true, Ordering::Relaxed);
            return Err(SpeedError::Unreachable);
        }
    }

    // From here on the channel closes when the last connection has ended.
    drop(tell);

    let started = Instant::now();
    let mut meter = Meter::default();
    let outcome = loop {
        // Waits for the next report, or less when a connection fails.
        let failure = failures.recv_timeout(REPORT_EVERY);
        if stop.load(Ordering::Relaxed) {
            break Ok(false);
        }
        match failure {
            Ok(error) => break Err(error.into()),
            Err(RecvTimeoutError::Disconnected) => break Err(SpeedError::Unreachable),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let (time, bytes) = (started.elapsed(), moved.load(Ordering::Relaxed));
        meter.add(time, bytes);
        let part = part_done(time, bytes);
        if part >= 1.0 {
            break match meter.result() {
                Some(speed) => {
                    each(1.0, bytes, Some(speed));
                    Ok(true)
                }
                None => Err(SpeedError::Unreachable),
            };
        }
        each(part, bytes, meter.speed_now());
    };
    // The connections notice it at their next piece of data and end by themselves.
    over.store(true, Ordering::Relaxed);
    if outcome == Ok(true) {
        // Their last data would slow down what is measured next.
        let ending = Instant::now();
        while let Some(left) = ENDING.checked_sub(ending.elapsed()) {
            if failures.recv_timeout(left).is_err() {
                break;
            }
        }
    }
    outcome
}

fn download(server: &SpeedServer, moved: &AtomicU64, over: &dyn Fn() -> bool) -> Result<(), HttpError> {
    let connection = Connection::new(&server.host, TIMEOUT_MS)?.without_redirects();
    let path = format!("{}?ckSize={DOWNLOAD_SIZE}", server.download);
    let mut buffer = vec![0; READ_BYTES];
    while !over() {
        let request = connection.get(&path)?;
        if over() {
            break;
        }
        request.answer()?;
        while !over() {
            let read = request.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            moved.fetch_add(read as u64, Ordering::Relaxed);
        }
    }
    Ok(())
}

fn upload(server: &SpeedServer, moved: &AtomicU64, over: &dyn Fn() -> bool) -> Result<(), HttpError> {
    let connection = Connection::new(&server.host, TIMEOUT_MS)?.without_redirects();
    let piece = vec![0; WRITE_BYTES];
    while !over() {
        let request = connection.post(&server.upload, UPLOAD_BYTES)?;
        let mut left = UPLOAD_BYTES as usize;
        while left > 0 {
            if over() {
                return Ok(());
            }
            let size = left.min(piece.len());
            request.write(&piece[..size])?;
            left -= size;
            moved.fetch_add(size as u64, Ordering::Relaxed);
        }
        if over() {
            break;
        }
        request.answer()?;
        // Read to its end, so that the connection can be used again.
        let mut answered = 0;
        while !over() {
            let read = request.read(&mut [0; 256])?;
            if read == 0 {
                break;
            }
            answered += read;
            if answered > UPLOAD_ANSWER_BYTES {
                return Err(HttpError::TooLarge);
            }
        }
    }
    Ok(())
}

/// Turns "so many bytes by then" into speeds.
#[derive(Default)]
struct Meter {
    samples: Vec<(Duration, u64)>,
}

impl Meter {
    fn add(&mut self, time: Duration, bytes: u64) {
        self.samples.push((time, bytes));
    }

    /// Over the last moment.
    fn speed_now(&self) -> Option<f64> {
        let (now, _) = *self.samples.last()?;
        self.since(now.saturating_sub(WINDOW))
    }

    /// Without the slow start. On a very slow line Windows may take all the data in that
    /// time and send it later; then everything counts.
    fn result(&self) -> Option<f64> {
        self.since(WARM_UP).or_else(|| {
            let (time, bytes) = *self.samples.last()?;
            speed(time, bytes)
        })
    }

    /// Megabits a second from the first sample at or after `from` to the last one.
    fn since(&self, from: Duration) -> Option<f64> {
        let first = self.samples.iter().find(|(time, _)| *time >= from)?;
        let last = self.samples.last()?;
        speed(last.0.saturating_sub(first.0), last.1.saturating_sub(first.1))
    }
}

/// In megabits a second. `None`: nothing moved.
fn speed(time: Duration, bytes: u64) -> Option<f64> {
    let seconds = time.as_secs_f64();
    (seconds > 0.0 && bytes > 0).then_some(bytes as f64 * 8.0 / 1_000_000.0 / seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_result_leaves_out_the_slow_start() {
        let mut meter = Meter::default();
        assert_eq!(meter.speed_now(), None);
        // 1 MB/s for the first second, then 10 MB/s.
        let mut bytes = 0;
        for step in 0..=25u64 {
            meter.add(Duration::from_millis(step * 200), bytes);
            bytes += if step < 5 { 200_000 } else { 2_000_000 };
        }
        assert_eq!(meter.result().map(f64::round), Some(80.0));
        assert_eq!(meter.speed_now().map(f64::round), Some(80.0));
    }

    #[test]
    fn a_fast_line_is_done_sooner() {
        let seconds = Duration::from_secs_f32;
        assert_eq!(part_done(seconds(5.0), 1_000), 1.0);
        assert_eq!(part_done(seconds(2.5), 1_000), 0.5);
        assert_eq!(part_done(seconds(2.5), 200_000_000), 1.0);
        assert!(part_done(seconds(1.0), 200_000_000) < 0.5, "never before the shortest time");
    }

    #[test]
    fn nothing_moved_is_no_speed() {
        let mut meter = Meter::default();
        for step in 0..=25 {
            meter.add(Duration::from_millis(step * 200), 0);
        }
        assert_eq!(meter.result(), None);
    }

    #[test]
    fn a_very_slow_line_still_has_a_result() {
        let mut meter = Meter::default();
        for step in 0..=25 {
            meter.add(Duration::from_millis(step * 200), if step == 0 { 0 } else { 125_000 });
        }
        assert_eq!(meter.speed_now(), None);
        assert_eq!(meter.result(), Some(0.2));
    }

    #[test]
    fn only_public_addresses_are_tried() {
        let public = |address: &str| address.parse().map(is_public);
        for address in ["195.113.144.1", "2001:718:1:1::1"] {
            assert_eq!(public(address), Ok(true), "{address}");
        }
        for address in [
            "127.0.0.1", "10.0.0.1", "172.16.0.1", "192.168.1.1", "169.254.1.1", "0.0.0.0", "224.0.0.1",
            "::1", "::", "fe80::1", "fd00::1", "ff02::1", "::ffff:192.168.1.1",
        ] {
            assert_eq!(public(address), Ok(false), "{address}");
        }
    }

    #[test]
    fn one_slow_ping_does_not_count() {
        assert_eq!(median(vec![12.0, 300.0, 11.0]), Some(12.0));
        assert_eq!(median(Vec::new()), None);
    }
}
