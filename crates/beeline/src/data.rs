//! Beeline's own files in `%LOCALAPPDATA%\Beeline`: the cached app list
//! (`apps.json`), app icons (`icons\*.png`), the launch history (`history.json`)
//! and the exchange rates (`rates.json`). Read and written on worker threads only.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::JoinHandle;

use beeline_currency::Rates;
use beeline_platform::{IconPixels, InstalledApp};
use beeline_search::History;
use serde::{Deserialize, Serialize};

/// Bump when the format of `apps.json` changes; older caches are then ignored.
const APPS_VERSION: u32 = 1;

pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("Beeline"))
}

/// An app as cached on disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppRecord {
    pub id: String,
    pub name: String,
    pub packaged: bool,
    pub can_elevate: bool,
}

impl From<InstalledApp> for AppRecord {
    fn from(app: InstalledApp) -> Self {
        Self { id: app.id, name: app.name, packaged: app.packaged, can_elevate: app.can_elevate }
    }
}

#[derive(Serialize, Deserialize)]
struct AppsFile {
    version: u32,
    apps: Vec<AppRecord>,
}

pub fn load_apps() -> Option<Vec<AppRecord>> {
    let bytes = fs::read(data_dir()?.join("apps.json")).ok()?;
    let file: AppsFile = serde_json::from_slice(&bytes).ok()?;
    (file.version == APPS_VERSION).then_some(file.apps)
}

pub fn save_apps(apps: &[AppRecord]) {
    let file = AppsFile { version: APPS_VERSION, apps: apps.to_vec() };
    if let (Some(dir), Ok(bytes)) = (data_dir(), serde_json::to_vec(&file)) {
        write_replacing(&dir.join("apps.json"), &bytes);
    }
}

/// The cached exchange rates and when they were downloaded (seconds since 1970).
pub fn load_rates() -> Option<(Rates, u64)> {
    let bytes = fs::read(data_dir()?.join("rates.json")).ok()?;
    Rates::from_cache_json(&bytes).ok()
}

pub fn save_rates(rates: &Rates, fetched: u64) {
    if let Some(dir) = data_dir() {
        write_replacing(&dir.join("rates.json"), rates.to_cache_json(fetched).as_bytes());
    }
}

pub fn load_history() -> History {
    data_dir()
        .and_then(|dir| fs::read(dir.join("history.json")).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Saves the launch history on its own thread, in order, without blocking the UI.
pub struct HistoryWriter {
    jobs: Option<mpsc::Sender<History>>,
    thread: Option<JoinHandle<()>>,
}

impl HistoryWriter {
    pub fn start() -> Self {
        let (jobs, queue) = mpsc::channel::<History>();
        let thread = std::thread::Builder::new()
            .name("beeline-history".into())
            .spawn(move || {
                while let Ok(mut history) = queue.recv() {
                    // Only the newest copy matters.
                    while let Ok(newer) = queue.try_recv() {
                        history = newer;
                    }
                    if let (Some(dir), Ok(bytes)) = (data_dir(), serde_json::to_vec(&history)) {
                        write_replacing(&dir.join("history.json"), &bytes);
                    }
                }
            })
            .ok();
        Self { jobs: thread.as_ref().map(|_| jobs), thread }
    }

    pub fn save(&self, history: History) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(history);
        }
    }
}

impl Drop for HistoryWriter {
    fn drop(&mut self) {
        // Closing the channel lets the thread write what is queued and end.
        self.jobs.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Version of the stored pixels, part of each file name: raise it when they change
/// so that icons cached by an older build are extracted again.
/// 2: premultiplied correctly (version 1 kept the shell's straight alpha).
const ICON_FORMAT: u32 = 2;

fn icon_path(id: &str, size: u32) -> Option<PathBuf> {
    Some(data_dir()?.join("icons").join(format!("{:016x}-{size}-v{ICON_FORMAT}.png", fnv1a(id))))
}

/// A stable hash for file names (std's hasher may change between Rust releases).
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// Icon pixels are stored exactly as used: RGBA with premultiplied alpha.
pub fn load_icon(id: &str, size: u32) -> Option<IconPixels> {
    let bytes = fs::read(icon_path(id, size)?).ok()?;
    let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().ok()?;
    let info = reader.info();
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let (width, height) = (info.width, info.height);
    let mut rgba = vec![0u8; reader.output_buffer_size()?];
    reader.next_frame(&mut rgba).ok()?;
    rgba.truncate((width * height * 4) as usize);
    Some(IconPixels { width, height, rgba })
}

pub fn save_icon(id: &str, size: u32, icon: &IconPixels) {
    let Some(path) = icon_path(id, size) else { return };
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, icon.width, icon.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let written = encoder.write_header().and_then(|mut writer| writer.write_image_data(&icon.rgba));
    if written.is_ok() {
        write_replacing(&path, &bytes);
    }
}

/// Writes a temporary file and renames it over `path`, so a crash never leaves
/// half a file behind. Returns whether it worked; most callers don't mind, as nearly
/// everything here is a cache or can be rebuilt.
pub fn write_replacing(path: &Path, bytes: &[u8]) -> bool {
    let Some(dir) = path.parent() else { return false };
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let temporary = path.with_extension("tmp");
    let done = fs::write(&temporary, bytes).is_ok() && fs::rename(&temporary, path).is_ok();
    if !done {
        let _ = fs::remove_file(&temporary);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_names_are_stable() {
        assert_eq!(fnv1a(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a("a"), 0xaf63_dc4c_8601_ec8c);
    }
}
