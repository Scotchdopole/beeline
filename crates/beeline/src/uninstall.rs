//! `beeline.exe --uninstall` (the "Uninstall Beeline" Start menu shortcut, and
//! Uninstall in Settings > Apps > Installed apps).
//!
//! A program can't delete its own file while it runs, so the installed copy puts
//! a copy of itself in the temp folder and lets that one finish
//! (`--uninstall-finish`): quit the running Beeline, remove the sign-in entry,
//! the Start menu shortcuts, the program folder, the Installed apps entry and
//! Beeline's data. The temp copy stays in the temp folder
//! (`beeline-uninstall.exe`, cleaned up by Windows' storage tools; the next
//! uninstall replaces it).

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use beeline_platform::{Dialog, InstallPaths, message, quit_running_instance, remove_from_installed_apps, set_autostart};

use crate::text;

/// Handles the uninstall arguments; `None` when there are none (a normal start).
pub fn run(args: &[String]) -> Option<std::process::ExitCode> {
    let silent = args.iter().any(|a| a == "--silent");
    if args.iter().any(|a| a == "--uninstall-finish") {
        return Some(finish(silent));
    }
    if !args.iter().any(|a| a == "--uninstall") {
        return None;
    }
    if !silent && !message(text::UNINSTALL_TITLE, text::UNINSTALL_CONFIRM, Dialog::Question) {
        return Some(std::process::ExitCode::SUCCESS);
    }
    let helper = std::env::temp_dir().join("beeline-uninstall.exe");
    let started = std::env::current_exe()
        .and_then(|exe| std::fs::copy(exe, &helper))
        .and_then(|_| {
            let mut command = Command::new(&helper);
            command.arg("--uninstall-finish");
            if silent {
                command.arg("--silent");
            }
            command.spawn()
        });
    if started.is_err() {
        if !silent {
            message(text::UNINSTALL_TITLE, text::UNINSTALL_FAILED, Dialog::Error);
        }
        return Some(std::process::ExitCode::FAILURE);
    }
    Some(std::process::ExitCode::SUCCESS)
}

fn finish(silent: bool) -> std::process::ExitCode {
    let Some(paths) = InstallPaths::for_current_user() else { return std::process::ExitCode::FAILURE };
    quit_running_instance(5_000);
    let _ = set_autostart(false);
    let _ = std::fs::remove_file(&paths.start_link);
    let _ = std::fs::remove_file(&paths.uninstall_link);
    // The copy that started us may still be closing: try for a few seconds.
    let mut removed = !paths.dir.exists();
    for _ in 0..50 {
        if removed {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        removed = remove_program_dir(&paths.dir);
    }
    // Kept when the program is still there, so Settings can try again.
    if removed {
        let _ = remove_from_installed_apps();
    }
    for dir in &paths.data_dirs {
        let _ = std::fs::remove_dir_all(dir);
    }
    if !silent {
        if removed {
            message(text::UNINSTALL_TITLE, text::UNINSTALLED, Dialog::Info);
        } else {
            message(text::UNINSTALL_TITLE, text::UNINSTALL_FAILED, Dialog::Error);
        }
    }
    if removed { std::process::ExitCode::SUCCESS } else { std::process::ExitCode::FAILURE }
}

/// Removes the program folder, but only if it is Beeline's: named `Beeline` and
/// holding nothing but Beeline's program file (and leftovers of an update).
fn remove_program_dir(dir: &Path) -> bool {
    let ours = dir.file_name().is_some_and(|name| name == "Beeline")
        && std::fs::read_dir(dir).is_ok_and(|entries| {
            entries.flatten().all(|entry| {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                name == "beeline.exe" || name.starts_with("beeline.exe.")
            })
        });
    ours && std::fs::remove_dir_all(dir).is_ok()
}
