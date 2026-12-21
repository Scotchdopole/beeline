//! Notices when the Start menu's app list may have changed: shortcuts added or
//! removed in either Start Menu "Programs" folder, or a Store/MSIX package
//! installed, updated or removed. Waits on Windows notifications; no polling.

use std::thread::JoinHandle;
use std::time::Duration;

use windows::ApplicationModel::{
    PackageCatalog, PackageInstallingEventArgs, PackageStatusChangedEventArgs, PackageUninstallingEventArgs,
    PackageUpdatingEventArgs,
};
use windows::Foundation::TypedEventHandler;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::Win32::UI::Shell::{FOLDERID_CommonPrograms, FOLDERID_Programs, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows_core::{GUID, HSTRING};

use crate::PlatformError;

/// Changes usually come in bursts (an installer writes several shortcuts):
/// report once things have been quiet for this long.
const SETTLE: Duration = Duration::from_secs(2);

/// Watches until dropped. `on_change` runs on the watcher's own thread.
pub struct AppWatcher {
    stop: isize,
    thread: Option<JoinHandle<()>>,
}

impl AppWatcher {
    pub fn start(on_change: impl Fn() + Send + 'static) -> Result<Self, PlatformError> {
        let stop = manual_event()?;
        let thread = std::thread::Builder::new()
            .name("beeline-app-watch".into())
            .spawn(move || run(stop, &on_change))
            .map_err(|_| PlatformError::Thread)?;
        Ok(Self { stop, thread: Some(thread) })
    }
}

impl Drop for AppWatcher {
    fn drop(&mut self) {
        // SAFETY: `stop` is the event created in `start`; it stays open until the
        // thread has ended (joined here) and is closed once afterwards.
        unsafe {
            let _ = SetEvent(handle(self.stop));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        // SAFETY: see above.
        unsafe {
            let _ = CloseHandle(handle(self.stop));
        }
    }
}

fn handle(raw: isize) -> HANDLE {
    HANDLE(raw as *mut _)
}

/// A manual-reset event, returned as a plain number so it can cross threads.
fn manual_event() -> Result<isize, PlatformError> {
    // SAFETY: creates an unnamed event with default security; the caller owns it.
    let event = unsafe { CreateEventW(None, true, false, None) }.map_err(|_| PlatformError::Thread)?;
    Ok(event.0 as isize)
}

fn run(stop: isize, on_change: &dyn Fn()) {
    let Ok(packages) = manual_event() else { return };
    let catalog = watch_packages(packages);
    let folders: Vec<HANDLE> = [FOLDERID_Programs, FOLDERID_CommonPrograms]
        .iter()
        .filter_map(watch_folder)
        .collect();
    let mut waits = vec![handle(stop), handle(packages)];
    waits.extend(&folders);

    let mut pending = false;
    loop {
        // SAFETY: every handle in `waits` stays open for the whole loop.
        let woke = unsafe { WaitForMultipleObjects(&waits, false, if pending { SETTLE.as_millis() as u32 } else { INFINITE }) };
        if woke == WAIT_TIMEOUT {
            pending = false;
            on_change();
            continue;
        }
        let index = woke.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        match index {
            0 => break,
            1 => {
                pending = true;
                // SAFETY: a manual-reset event we own; re-armed for the next change.
                unsafe {
                    let _ = windows::Win32::System::Threading::ResetEvent(handle(packages));
                }
            }
            i if i < waits.len() => {
                pending = true;
                // SAFETY: re-arms a change notification handle we own.
                unsafe {
                    let _ = FindNextChangeNotification(waits[i]);
                }
            }
            // WAIT_FAILED or an abandoned handle: stop watching rather than spin.
            _ => break,
        }
    }

    if let Some((catalog, tokens)) = catalog {
        let _ = catalog.RemovePackageInstalling(tokens[0]);
        let _ = catalog.RemovePackageUpdating(tokens[1]);
        let _ = catalog.RemovePackageUninstalling(tokens[2]);
        let _ = catalog.RemovePackageStatusChanged(tokens[3]);
    }
    // SAFETY: closes the handles opened in this function, each exactly once.
    unsafe {
        for folder in folders {
            let _ = FindCloseChangeNotification(folder);
        }
        let _ = CloseHandle(handle(packages));
    }
}

/// Signals `event` whenever a package finishes installing, updating or uninstalling.
fn watch_packages(event: isize) -> Option<(PackageCatalog, [i64; 4])> {
    let catalog = PackageCatalog::OpenForCurrentUser().ok()?;
    let signal = move || {
        // SAFETY: the event outlives the handlers: they are removed before it is closed.
        unsafe {
            let _ = SetEvent(handle(event));
        }
    };
    let installing = catalog
        .PackageInstalling(&TypedEventHandler::<PackageCatalog, PackageInstallingEventArgs>::new(move |_, args| {
            if args.as_ref().is_some_and(|args| args.IsComplete().unwrap_or(false)) {
                signal();
            }
            Ok(())
        }))
        .ok()?;
    let updating = catalog
        .PackageUpdating(&TypedEventHandler::<PackageCatalog, PackageUpdatingEventArgs>::new(move |_, args| {
            if args.as_ref().is_some_and(|args| args.IsComplete().unwrap_or(false)) {
                signal();
            }
            Ok(())
        }))
        .ok()?;
    let uninstalling = catalog
        .PackageUninstalling(&TypedEventHandler::<PackageCatalog, PackageUninstallingEventArgs>::new(move |_, args| {
            if args.as_ref().is_some_and(|args| args.IsComplete().unwrap_or(false)) {
                signal();
            }
            Ok(())
        }))
        .ok()?;
    let status = catalog
        .PackageStatusChanged(&TypedEventHandler::<PackageCatalog, PackageStatusChangedEventArgs>::new(move |_, _| {
            signal();
            Ok(())
        }))
        .ok()?;
    Some((catalog, [installing, updating, uninstalling, status]))
}

/// A change notification for a known folder and everything below it.
fn watch_folder(folder: &GUID) -> Option<HANDLE> {
    // SAFETY: SHGetKnownFolderPath returns a CoTaskMem string that is copied and
    // freed here; the notification handle is closed by the caller.
    unsafe {
        let path = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None).ok()?;
        let owned = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        let owned = HSTRING::from(owned?);
        FindFirstChangeNotificationW(
            &owned,
            true,
            FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
        )
        .ok()
    }
}
