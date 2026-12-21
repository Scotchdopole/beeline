//! The background worker that keeps the app list and icons current: it loads
//! the caches first (so a restart is instant), then asks Windows for the real
//! list, extracts missing icons, and repeats whenever the app list may have
//! changed. Results go to the UI thread through `deliver`.

use std::collections::HashSet;
use std::sync::mpsc;

use beeline_platform::{AppWatcher, ComApartment, IconPixels, SETTINGS_APP_ID, app_icon, installed_apps};
use beeline_search::History;

use crate::data::{self, AppRecord};

pub enum Update {
    History(History),
    Apps(Vec<AppRecord>),
    Icons(Vec<(String, IconPixels)>),
}

enum Job {
    /// Read the app list again; `icons` also re-extracts every icon.
    Refresh { icons: bool },
    Stop,
}

/// Icons are handed to the UI in small batches so they appear progressively.
const ICON_BATCH: usize = 12;

pub struct Indexer {
    jobs: mpsc::Sender<Job>,
}

impl Indexer {
    /// `icon_size` is in physical pixels.
    pub fn start(icon_size: u32, deliver: impl Fn(Update) + Send + 'static) -> Option<Self> {
        let (jobs, queue) = mpsc::channel();
        let watcher_jobs = jobs.clone();
        std::thread::Builder::new()
            .name("beeline-indexer".into())
            .spawn(move || run(icon_size, &deliver, &queue, watcher_jobs))
            .ok()?;
        Some(Self { jobs })
    }

    /// Reads the app list again soon (after a launch failed, for example).
    pub fn refresh(&self) {
        let _ = self.jobs.send(Job::Refresh { icons: false });
    }
}

impl Drop for Indexer {
    fn drop(&mut self) {
        // Not joined: a refresh in progress may take seconds, and nothing is
        // lost if the process ends during it (every file is replaced atomically).
        let _ = self.jobs.send(Job::Stop);
    }
}

fn run(icon_size: u32, deliver: &dyn Fn(Update), queue: &mpsc::Receiver<Job>, jobs: mpsc::Sender<Job>) {
    let Ok(com) = ComApartment::new() else { return };
    deliver(Update::History(data::load_history()));

    let mut apps = data::load_apps().unwrap_or_default();
    let mut have_icon: HashSet<String> = HashSet::new();
    if !apps.is_empty() {
        deliver(Update::Apps(apps.clone()));
        let cached: Vec<(String, IconPixels)> = icon_ids(&apps)
            .filter_map(|id| data::load_icon(&id, icon_size).map(|icon| (id, icon)))
            .collect();
        have_icon.extend(cached.iter().map(|(id, _)| id.clone()));
        if !cached.is_empty() {
            deliver(Update::Icons(cached));
        }
    }

    // Keeps watching until this thread ends.
    let _watcher = AppWatcher::start(move || {
        let _ = jobs.send(Job::Refresh { icons: true });
    })
    .ok();

    let mut all_icons = false;
    loop {
        if let Ok(fresh) = installed_apps(&com) {
            let fresh: Vec<AppRecord> = fresh.into_iter().map(AppRecord::from).collect();
            if !fresh.is_empty() && fresh != apps {
                data::save_apps(&fresh);
                deliver(Update::Apps(fresh.clone()));
                apps = fresh;
            }
        }
        if all_icons {
            have_icon.clear();
        }
        let mut batch = Vec::new();
        for id in icon_ids(&apps) {
            if have_icon.contains(&id) {
                continue;
            }
            if let Some(icon) = app_icon(&com, &id, icon_size) {
                data::save_icon(&id, icon_size, &icon);
                have_icon.insert(id.clone());
                batch.push((id, icon));
                if batch.len() == ICON_BATCH {
                    deliver(Update::Icons(std::mem::take(&mut batch)));
                }
            }
        }
        if !batch.is_empty() {
            deliver(Update::Icons(batch));
        }

        // Wait for the next reason to look again; several at once count as one.
        all_icons = match queue.recv() {
            Ok(Job::Refresh { icons }) => icons,
            Ok(Job::Stop) | Err(_) => return,
        };
        while let Ok(job) = queue.try_recv() {
            match job {
                Job::Refresh { icons } => all_icons |= icons,
                Job::Stop => return,
            }
        }
    }
}

/// Every app's id, plus the Settings app (its icon stands for Settings pages).
fn icon_ids(apps: &[AppRecord]) -> impl Iterator<Item = String> + '_ {
    apps.iter()
        .map(|app| app.id.clone())
        .chain(std::iter::once(SETTINGS_APP_ID.to_owned()))
        .collect::<HashSet<_>>()
        .into_iter()
}
