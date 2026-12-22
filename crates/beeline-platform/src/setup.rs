//! What the installer and uninstaller need from Windows: simple dialogs, Start
//! menu shortcuts, asking a running Beeline to quit, and opening the release page.

use windows::Win32::Foundation::{CloseHandle, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::Shell::{IShellLinkW, SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW, ShellExecuteExW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, IDOK, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK,
    MB_OKCANCEL, MB_SETFOREGROUND, MB_YESNO, MESSAGEBOX_STYLE, MessageBoxW, PostMessageW, SW_SHOWNORMAL,
};
use windows_core::{HSTRING, Interface, PCWSTR};

use crate::apps::ComApartment;
use crate::listener::{CLASS_NAME, WM_BEELINE_QUIT};

/// Kind of a [`message`] box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog {
    /// OK only, information icon.
    Info,
    /// OK only, error icon.
    Error,
    /// OK and Cancel; `true` for OK.
    Confirm,
    /// Yes and No; `true` for Yes.
    Question,
}

/// A standard Windows message box. Returns whether the user agreed (OK or Yes).
pub fn message(title: &str, text: &str, kind: Dialog) -> bool {
    let style: MESSAGEBOX_STYLE = MB_SETFOREGROUND
        | match kind {
            Dialog::Info => MB_OK | MB_ICONINFORMATION,
            Dialog::Error => MB_OK | MB_ICONERROR,
            Dialog::Confirm => MB_OKCANCEL | MB_ICONQUESTION,
            Dialog::Question => MB_YESNO | MB_ICONQUESTION,
        };
    // SAFETY: a modal message box without an owner; both strings outlive the call.
    let answer = unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(title), style) };
    answer == IDOK || answer == IDYES
}

/// Asks the running Beeline to quit and waits up to `timeout_ms` for it to end.
/// Returns `true` when none runs any more.
pub fn quit_running_instance(timeout_ms: u32) -> bool {
    // SAFETY: finds the listener window by its class, opens its process only to wait
    // for it (handle closed below) and posts it the quit message.
    unsafe {
        let Ok(window) = FindWindowW(CLASS_NAME, PCWSTR::null()) else { return true };
        let mut id = 0u32;
        GetWindowThreadProcessId(window, Some(&mut id));
        let process = OpenProcess(PROCESS_SYNCHRONIZE, false, id).ok();
        if PostMessageW(Some(window), WM_BEELINE_QUIT, WPARAM(0), LPARAM(0)).is_err() {
            if let Some(process) = process {
                let _ = CloseHandle(process);
            }
            return false;
        }
        let Some(process) = process else { return false };
        let ended = WaitForSingleObject(process, timeout_ms) == WAIT_OBJECT_0;
        let _ = CloseHandle(process);
        ended
    }
}

/// Writes a `.lnk` shortcut at `link` that starts `target` with `arguments`.
pub fn create_shortcut(_com: &ComApartment, link: &str, target: &str, arguments: &str, description: &str) -> bool {
    // SAFETY: COM is initialised on this thread (`ComApartment`); the shell link object
    // and its IPersistFile are released when dropped; all strings outlive the calls.
    unsafe {
        let Ok(shell_link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) else {
            return false;
        };
        let set = shell_link.SetPath(&HSTRING::from(target)).is_ok()
            && shell_link.SetArguments(&HSTRING::from(arguments)).is_ok()
            && shell_link.SetDescription(&HSTRING::from(description)).is_ok();
        if let Some(folder) = std::path::Path::new(target).parent() {
            let _ = shell_link.SetWorkingDirectory(&HSTRING::from(folder.as_os_str()));
        }
        let Ok(file) = shell_link.cast::<IPersistFile>() else { return false };
        set && file.Save(&HSTRING::from(link), true).is_ok()
    }
}

/// Opens a page of Beeline's GitHub repository in the default browser. Only
/// `https://github.com/` addresses are opened.
pub fn open_github_page(_com: &ComApartment, url: &str) -> bool {
    if !url.starts_with("https://github.com/") || url.chars().any(|c| c.is_whitespace() || c == '"') {
        return false;
    }
    let file = HSTRING::from(url);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: a fully initialised SHELLEXECUTEINFOW whose string outlives the call.
    unsafe { ShellExecuteExW(&mut info) }.is_ok()
}

/// Where the installer puts Beeline (per user, no administrator rights).
#[derive(Clone, Debug)]
pub struct InstallPaths {
    /// `%LOCALAPPDATA%\Programs\Beeline`
    pub dir: std::path::PathBuf,
    /// `…\Programs\Beeline\beeline.exe`
    pub exe: std::path::PathBuf,
    /// Start menu shortcuts: `Beeline.lnk` and `Uninstall Beeline.lnk`.
    pub start_link: std::path::PathBuf,
    pub uninstall_link: std::path::PathBuf,
    /// Beeline's own data: caches and log (`%LOCALAPPDATA%\Beeline`), settings (`%APPDATA%\Beeline`).
    pub data_dirs: [std::path::PathBuf; 2],
}

impl InstallPaths {
    pub fn for_current_user() -> Option<Self> {
        let local = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        let roaming = std::path::PathBuf::from(std::env::var_os("APPDATA")?);
        let dir = local.join("Programs").join("Beeline");
        let programs = roaming.join("Microsoft").join("Windows").join("Start Menu").join("Programs");
        Some(Self {
            exe: dir.join("beeline.exe"),
            dir,
            start_link: programs.join("Beeline.lnk"),
            uninstall_link: programs.join("Uninstall Beeline.lnk"),
            data_dirs: [local.join("Beeline"), roaming.join("Beeline")],
        })
    }
}
