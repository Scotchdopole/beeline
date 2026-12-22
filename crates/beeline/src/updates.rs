//! The update notice: once a day, and when the setting is turned on, Beeline asks GitHub for the latest
//! release of its repository and, if it is newer, says so (tray notice, settings
//! footer). It never downloads or installs anything itself.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use beeline_platform::https_get;
use serde::{Deserialize, Serialize};

use crate::data::{data_dir, write_replacing};
use crate::{logfile, now};

const HOST: &str = "api.github.com";
/// The answer for one release is a few KB (more with long notes).
const MAX_BYTES: usize = 512 * 1024;
const TIMEOUT_MS: i32 = 10_000;
const DAY: u64 = 24 * 60 * 60;
const RETRY_AFTER: Duration = Duration::from_secs(60 * 60);

/// `owner/name` from the `repository` field of Cargo.toml; `None` until the
/// project has a GitHub repository (then there is nothing to check).
pub fn repository() -> Option<&'static str> {
    env!("CARGO_PKG_REPOSITORY").strip_prefix("https://github.com/").map(|r| r.trim_end_matches('/')).filter(|r| {
        let mut parts = r.split('/');
        let valid = |part: Option<&str>| {
            part.is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)))
        };
        valid(parts.next()) && valid(parts.next()) && parts.next().is_none()
    })
}

/// The page the notice opens.
pub fn releases_page() -> Option<String> {
    repository().map(|repository| format!("https://github.com/{repository}/releases/latest"))
}

/// `1.2.3` or `v1.2.3` (a pre-release suffix like `-beta.1` is not an update).
pub fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let text = text.strip_prefix('v').unwrap_or(text);
    let mut parts = text.split('.');
    let version = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    parts.next().is_none().then_some(version)
}

/// The newer version from GitHub's "latest release" answer, if it is newer than `current`.
pub fn newer_release(json: &[u8], current: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
        #[serde(default)]
        draft: bool,
        #[serde(default)]
        prerelease: bool,
    }
    let release: Release = serde_json::from_slice(json).ok()?;
    if release.draft || release.prerelease {
        return None;
    }
    let latest = parse_version(&release.tag_name)?;
    (latest > parse_version(current)?).then(|| format!("{}.{}.{}", latest.0, latest.1, latest.2))
}

/// What the last check found, kept in `update.json` so a restart doesn't check again.
#[derive(Default, Serialize, Deserialize)]
struct Checked {
    /// When (seconds since 1970).
    at: u64,
    /// A newer version, if there was one.
    newer: Option<String>,
    /// The version the tray notice was already shown for.
    #[serde(default)]
    notified: Option<String>,
}

fn load() -> Checked {
    data_dir()
        .and_then(|dir| std::fs::read(dir.join("update.json")).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save(checked: &Checked) {
    if let (Some(dir), Ok(bytes)) = (data_dir(), serde_json::to_vec(checked)) {
        write_replacing(&dir.join("update.json"), &bytes);
    }
}

pub struct UpdateFound {
    pub version: String,
    /// Show the tray notice (first time for this version).
    pub notify: bool,
}

struct Job {
    /// The "Check for updates" setting.
    enabled: bool,
    /// Ask GitHub now, even if the last answer is less than a day old.
    at_once: bool,
}

pub struct UpdateService {
    jobs: mpsc::Sender<Job>,
}

impl UpdateService {
    /// `enabled`: the "Check for updates" setting. `None` when there is no repository.
    pub fn start(enabled: bool, deliver: impl Fn(UpdateFound) + Send + 'static) -> Option<Self> {
        let repository = repository()?;
        let (jobs, queue) = mpsc::channel();
        std::thread::Builder::new()
            .name("beeline-updates".into())
            .spawn(move || run(repository, enabled, &deliver, &queue))
            .ok()?;
        Some(Self { jobs })
    }

    /// On panel open: checks if a day has passed.
    pub fn check(&self, enabled: bool) {
        let _ = self.jobs.send(Job { enabled, at_once: false });
    }

    /// The setting changed: turned on, it checks at once.
    pub fn switch(&self, enabled: bool) {
        let _ = self.jobs.send(Job { enabled, at_once: enabled });
    }
}

fn run(repository: &str, mut enabled: bool, deliver: &dyn Fn(UpdateFound), queue: &mpsc::Receiver<Job>) {
    let mut checked = load();
    let current = env!("CARGO_PKG_VERSION");
    // A version saved earlier that this copy already is (or passed) isn't news.
    if checked.newer.as_deref().is_some_and(|v| parse_version(v) <= parse_version(current)) {
        checked.newer = None;
    }
    let mut last_failure: Option<Instant> = None;
    let mut at_once = false;
    let path = format!("/repos/{repository}/releases/latest");
    loop {
        let due = now().saturating_sub(checked.at) >= DAY && last_failure.is_none_or(|at| at.elapsed() >= RETRY_AFTER);
        if enabled && (due || at_once) {
            match https_get(HOST, &path, MAX_BYTES, TIMEOUT_MS) {
                Ok(json) => {
                    checked.at = now();
                    checked.newer = newer_release(&json, current);
                    last_failure = None;
                    save(&checked);
                    logfile::log("asked GitHub for the newest version");
                }
                // No release yet (404) counts as checked; anything else is tried again later.
                Err(beeline_platform::HttpError::Status(404)) => {
                    checked.at = now();
                    save(&checked);
                }
                Err(_) => {
                    last_failure = Some(Instant::now());
                    logfile::log("GitHub couldn't be asked for the newest version");
                }
            }
        }
        if enabled && let Some(version) = checked.newer.clone() {
            let notify = checked.notified.as_deref() != Some(version.as_str());
            if notify {
                checked.notified = Some(version.clone());
                save(&checked);
            }
            deliver(UpdateFound { version, notify });
        }
        match queue.recv() {
            Ok(job) => (enabled, at_once) = (job.enabled, job.at_once),
            Err(_) => return,
        }
        while let Ok(job) = queue.try_recv() {
            enabled = job.enabled;
            at_once |= job.at_once;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.10.0"), Some((0, 10, 0)));
        for bad in ["", "1.2", "1.2.3.4", "1.2.3-beta.1", "v", "a.b.c"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
        let release = |tag: &str| format!(r#"{{"tag_name":"{tag}","html_url":"x","draft":false,"prerelease":false}}"#);
        assert_eq!(newer_release(release("v0.2.0").as_bytes(), "0.1.0").as_deref(), Some("0.2.0"));
        assert_eq!(newer_release(release("v0.1.0").as_bytes(), "0.1.0"), None);
        assert_eq!(newer_release(release("v0.0.9").as_bytes(), "0.1.0"), None);
        assert_eq!(newer_release(release("nightly").as_bytes(), "0.1.0"), None);
        let pre = r#"{"tag_name":"v9.0.0","prerelease":true}"#;
        assert_eq!(newer_release(pre.as_bytes(), "0.1.0"), None);
        assert_eq!(newer_release(b"{}", "0.1.0"), None);
    }
}
