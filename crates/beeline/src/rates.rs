//! The exchange-rates thread: reads the cached rates, then downloads the
//! European Central Bank's rates from Frankfurter at most once a day (ADR-003).
//! A failed download is tried again when the panel opens, at most every 15 minutes.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use beeline_currency::Rates;
use beeline_platform::https_get;

use crate::{data, now};

const HOST: &str = "api.frankfurter.dev";
const PATH: &str = "/v1/latest";
/// The answer is about 600 bytes.
const MAX_BYTES: usize = 64 * 1024;
const TIMEOUT_MS: i32 = 10_000;
const RETRY_AFTER: Duration = Duration::from_secs(15 * 60);
const DAY: u64 = 24 * 60 * 60;

pub enum RatesUpdate {
    /// Rates from the cache or a fresh download.
    Rates(Rates),
    /// A download started.
    Fetching,
    /// A download failed; any rates already delivered stay in use.
    Failed,
}

pub struct RatesService {
    jobs: mpsc::Sender<()>,
}

impl RatesService {
    pub fn start(deliver: impl Fn(RatesUpdate) + Send + 'static) -> Option<Self> {
        let (jobs, queue) = mpsc::channel();
        std::thread::Builder::new().name("beeline-rates".into()).spawn(move || run(&deliver, &queue)).ok()?;
        Some(Self { jobs })
    }

    /// Downloads fresh rates if they are due (cheap to call on every panel open).
    pub fn check(&self) {
        let _ = self.jobs.send(());
    }
}

fn run(deliver: &dyn Fn(RatesUpdate), queue: &mpsc::Receiver<()>) {
    let mut fetched_day = None;
    if let Some((rates, fetched)) = data::load_rates() {
        fetched_day = Some(fetched / DAY);
        deliver(RatesUpdate::Rates(rates));
    }
    let mut last_failure: Option<Instant> = None;
    // The first check runs at once; later ones when asked. The thread ends with Beeline.
    loop {
        let today = now() / DAY;
        let due = fetched_day != Some(today) && last_failure.is_none_or(|at| at.elapsed() >= RETRY_AFTER);
        if due {
            deliver(RatesUpdate::Fetching);
            let rates = https_get(&host(), PATH, MAX_BYTES, TIMEOUT_MS)
                .ok()
                .and_then(|bytes| Rates::from_api_json(&bytes).ok());
            match rates {
                Some(rates) => {
                    let fetched = now();
                    data::save_rates(&rates, fetched);
                    fetched_day = Some(fetched / DAY);
                    last_failure = None;
                    deliver(RatesUpdate::Rates(rates));
                }
                None => {
                    last_failure = Some(Instant::now());
                    deliver(RatesUpdate::Failed);
                }
            }
        }
        if queue.recv().is_err() {
            return;
        }
        // Several panel opens while downloading count as one check.
        while queue.try_recv().is_ok() {}
    }
}

/// Debug builds can point the download elsewhere (`BEELINE_RATES_HOST`) to test
/// the offline states; release builds always use Frankfurter.
fn host() -> String {
    #[cfg(debug_assertions)]
    if let Ok(host) = std::env::var("BEELINE_RATES_HOST") {
        return host;
    }
    HOST.to_owned()
}
