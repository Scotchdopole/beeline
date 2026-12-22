//! A small log of what happened, for troubleshooting:
//! `%LOCALAPPDATA%\Beeline\logs\beeline.log`, kept under 256 KB (the previous
//! part is kept as `beeline.old.log`). Events only: never what was typed.
//! Written on its own thread, so logging never waits for the disk.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::data::data_dir;

const MAX_BYTES: u64 = 256 * 1024;

static LOG: OnceLock<mpsc::Sender<String>> = OnceLock::new();

/// Starts the writer; lines logged before this are dropped.
pub fn start() {
    let (lines, queue) = mpsc::channel::<String>();
    let started = std::thread::Builder::new().name("beeline-log".into()).spawn(move || {
        let Some(dir) = data_dir().map(|dir| dir.join("logs")) else { return };
        while let Ok(line) = queue.recv() {
            write(&dir, &line);
        }
    });
    if started.is_ok() {
        let _ = LOG.set(lines);
    }
    // A crash leaves a line in the log instead of vanishing (release builds have no console).
    std::panic::set_hook(Box::new(|info| {
        let place = info.location().map(|l| format!(" at {}:{}", l.file(), l.line())).unwrap_or_default();
        write_now(&format!("crashed{place}"));
    }));
}

/// Adds a line with the UTC time.
pub fn log(event: &str) {
    if let Some(lines) = LOG.get() {
        let _ = lines.send(format!("{} {event}", timestamp()));
    }
}

/// From the panic hook: the writer thread may never get to it.
fn write_now(event: &str) {
    if let Some(dir) = data_dir().map(|dir| dir.join("logs")) {
        write(&dir, &format!("{} {event}", timestamp()));
    }
}

fn write(dir: &PathBuf, line: &str) {
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let path = dir.join("beeline.log");
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let _ = fs::rename(&path, dir.join("beeline.old.log"));
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{line}");
    }
}

/// `2026-12-22 14:05:09` (UTC).
fn timestamp() -> String {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let (year, month, day) = civil_from_days(days as i64);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::civil_from_days;

    #[test]
    fn dates_from_days() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        // 1 797 906 085 s: the rates download of 22 Dec 2026.
        assert_eq!(civil_from_days(1_797_906_085 / 86_400), (2026, 12, 22));
    }
}
