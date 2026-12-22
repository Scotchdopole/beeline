//! Beeline setup: installs Beeline for the current user.
//!
//! - Copies `beeline.exe` to `%LOCALAPPDATA%\Programs\Beeline` (replacing an older
//!   copy; a running Beeline is asked to quit first).
//! - Adds `Beeline` and `Uninstall Beeline` to the Start menu.
//! - Adds Beeline to Settings > Apps > Installed apps.
//! - Starts Beeline.
//!
//! No administrator rights. The only registry change is the per-user entry in
//! Settings > Apps > Installed apps ("Start with Windows" is a setting in
//! Beeline). `--silent` installs without dialogs and without starting Beeline.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![deny(unsafe_code)]

use std::process::{Command, ExitCode};

use beeline_platform::{
    ComApartment, Dialog, InstallPaths, add_to_installed_apps, create_shortcut, message, quit_running_instance,
};

/// The release `beeline.exe` (see build.rs).
const PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.bin"));
const VERSION: &str = env!("CARGO_PKG_VERSION");
const TITLE: &str = "Beeline setup";

fn main() -> ExitCode {
    let silent = std::env::args().any(|arg| arg == "--silent");
    let say = |text: &str, kind: Dialog| silent || message(TITLE, text, kind);
    if PAYLOAD.is_empty() {
        say("This setup was built without Beeline in it. Download the setup from Beeline\u{2019}s release page.", Dialog::Error);
        return ExitCode::FAILURE;
    }
    let Some(paths) = InstallPaths::for_current_user() else {
        say("Windows didn\u{2019}t say where your programs go, so Beeline can\u{2019}t be installed.", Dialog::Error);
        return ExitCode::FAILURE;
    };
    let question = format!(
        "Install Beeline {VERSION}?\n\nIt goes to {} for your account only; no administrator rights are needed.\n\n\
         Afterwards, tap the Windows key (or press Alt+Space) to open it.",
        paths.dir.display()
    );
    if !say(&question, Dialog::Confirm) {
        return ExitCode::SUCCESS;
    }
    match install(&paths) {
        Ok(()) => {
            if !silent {
                let _ = Command::new(&paths.exe).spawn();
            }
            ExitCode::SUCCESS
        }
        Err(problem) => {
            say(problem, Dialog::Error);
            ExitCode::FAILURE
        }
    }
}

fn install(paths: &InstallPaths) -> Result<(), &'static str> {
    const NOT_CLOSED: &str = "Beeline is running and didn\u{2019}t close. Quit it from its tray icon and run setup again.";
    if !quit_running_instance(5_000) {
        return Err(NOT_CLOSED);
    }
    std::fs::create_dir_all(&paths.dir).map_err(|_| "The program folder couldn\u{2019}t be created.")?;
    // Written next to the old copy first, then swapped in, so a failure leaves the old one working.
    let fresh = paths.dir.join("beeline.exe.new");
    std::fs::write(&fresh, PAYLOAD).map_err(|_| "Beeline couldn\u{2019}t be copied. Is the disk full?")?;
    // The old process may need a moment to let go of its file.
    let mut replaced = false;
    for _ in 0..30 {
        if std::fs::rename(&fresh, &paths.exe).is_ok() {
            replaced = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if !replaced {
        let _ = std::fs::remove_file(&fresh);
        return Err(NOT_CLOSED);
    }
    let com = ComApartment::new().map_err(|_| "The Start menu shortcuts couldn\u{2019}t be created.")?;
    let exe = paths.exe.to_string_lossy();
    let shortcuts = [
        (&paths.start_link, "", "Open Beeline"),
        (&paths.uninstall_link, "--uninstall", "Remove Beeline from this PC"),
    ];
    for (link, arguments, description) in shortcuts {
        if !create_shortcut(&com, &link.to_string_lossy(), &exe, arguments, description) {
            return Err("Beeline was installed, but its Start menu shortcuts couldn\u{2019}t be created.");
        }
    }
    add_to_installed_apps(paths, VERSION, PAYLOAD.len())
        .map_err(|_| "Beeline was installed, but it couldn\u{2019}t be added to Windows\u{2019} Installed apps list.")
}
