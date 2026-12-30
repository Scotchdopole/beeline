//! The background thread that notices when the user wants Beeline: a lone tap of
//! the Windows key (low-level keyboard hook, ADR-001), the Alt+Space hotkey, the
//! tray icon, and a second copy of Beeline being started. It owns a hidden window
//! for the hotkey, the tray icon and messages from the hook.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, MOD_ALT, MOD_NOREPEAT, MOUSEINPUT,
    GetAsyncKeyState, RegisterHotKey, SendInput, UnregisterHotKey, VIRTUAL_KEY, VK_LWIN, VK_RWIN, VK_SPACE,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_NONE, NIIF_NOSOUND, NIIF_RESPECT_QUIET_TIME, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
    NOTIFY_ICON_INFOTIP_FLAGS, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallNextHookEx, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, HC_ACTION, HHOOK, HICON, ICONINFO, KBDLLHOOKSTRUCT, KillTimer, MF_CHECKED,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SM_CXSMICON, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowsHookExW,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_HOTKEY, WM_KEYDOWN, WM_NULL, WM_USER,
    WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};
use windows_core::{PCWSTR, w};

use crate::PlatformError;
use crate::start_menu::StartWatch;

/// Why the panel should open, close or the app quit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// A lone tap of the Windows key: toggle the panel.
    WinKey,
    /// The fallback shortcut (Alt+Space): toggle the panel.
    Hotkey,
    /// The tray icon or a second copy of Beeline: show the panel.
    Open,
    /// "Settings" in the tray menu.
    Settings,
    /// "How to use Beeline" in the tray menu.
    Tour,
    /// "Pause Windows key" in the tray menu was switched (`true`: paused).
    WinKeyPaused(bool),
    /// "Quit" in the tray menu.
    Quit,
}

/// Words the tray shows; they live with the rest of the UI text in the app.
#[derive(Clone, Copy, Debug)]
pub struct TrayText {
    pub tooltip: &'static str,
    pub open: &'static str,
    pub settings: &'static str,
    pub tour: &'static str,
    pub pause: &'static str,
    pub quit: &'static str,
    /// Notification when Alt+Space can't be registered: title and body.
    pub hotkey_taken: (&'static str, &'static str),
    /// Notification when the Windows key can't be watched: title and body.
    pub winkey_unavailable: (&'static str, &'static str),
    /// Notification that a newer version is out: title and body (a click opens settings).
    pub update_available: (&'static str, &'static str),
}

/// What the listener managed to set up.
#[derive(Clone, Copy, Debug)]
pub struct ListenerStatus {
    pub winkey: bool,
    pub hotkey: bool,
    pub tray: bool,
}

/// Runs until dropped. `on_trigger` is called on the listener thread.
pub struct Listener {
    window: isize,
    thread: Option<JoinHandle<()>>,
    status: ListenerStatus,
    alarm: Alarm,
}

/// Title and text of the next alarm notification, on their way to the listener thread.
type Alarm = Arc<Mutex<Option<(String, String)>>>;

/// Class name of the hidden window; a second copy of Beeline finds it by this name.
pub(crate) const CLASS_NAME: PCWSTR = w!("Beeline.Listener");
/// Posted by a second copy of Beeline: show the panel.
pub(crate) const WM_BEELINE_SHOW: u32 = WM_APP + 1;
const WM_BEELINE_TAP: u32 = WM_APP + 2;
const WM_BEELINE_TRAY: u32 = WM_APP + 3;
const WM_BEELINE_STOP: u32 = WM_APP + 4;
/// Pause (wparam 1) or resume (0) the Windows key.
const WM_BEELINE_PAUSE: u32 = WM_APP + 5;
/// Posted by the installer and uninstaller: quit.
pub(crate) const WM_BEELINE_QUIT: u32 = WM_APP + 6;
/// Show the update notification.
const WM_BEELINE_UPDATE: u32 = WM_APP + 7;
/// Show the notification waiting in `Alarm`.
const WM_BEELINE_ALARM: u32 = WM_APP + 8;
/// A click on the notification balloon (Shell_NotifyIcon, version 4).
const NIN_BALLOONUSERCLICK: u32 = WM_USER + 5;

const HOTKEY_ID: i32 = 1;
const WATCHDOG_TIMER: usize = 1;
/// Windows silently drops a low-level hook that once answered too slowly (for
/// example while the PC was under heavy load); re-installing it every 30 s puts
/// it back. Costs microseconds.
const WATCHDOG_MS: u32 = 30_000;

const MENU_OPEN: u32 = 1;
const MENU_PAUSE: u32 = 2;
const MENU_QUIT: u32 = 3;
const MENU_SETTINGS: u32 = 4;
const MENU_TOUR: u32 = 5;

/// dwExtraInfo marker on keys Beeline injects itself; the hook ignores them.
pub(crate) const SELF_MARKER: usize = 0xBEE1_0001;
/// An unassigned virtual key: "Win + this" keeps the Start menu closed.
const MASK_VK: u16 = 0xE8;

// Hook state. The hook callback must not allocate, lock or do I/O, so it
// only touches these atomics, SendInput and PostMessage.
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static OTHER_KEY: AtomicBool = AtomicBool::new(false);
static LISTENER_WINDOW: AtomicIsize = AtomicIsize::new(0);
static TRIGGER_TICKS: AtomicI64 = AtomicI64::new(0);

impl Listener {
    /// `paused`: start with the Windows key left to Windows (the saved setting).
    pub fn start(
        text: TrayText,
        paused: bool,
        on_trigger: impl Fn(Trigger) + Send + 'static,
    ) -> Result<Self, PlatformError> {
        let (ready, started) = mpsc::channel();
        let alarm = Alarm::default();
        let waiting = Arc::clone(&alarm);
        let thread = std::thread::Builder::new()
            .name("beeline-listener".into())
            .spawn(move || run(text, paused, Box::new(on_trigger), waiting, &ready))
            .map_err(|_| PlatformError::Thread)?;
        match started.recv() {
            Ok(Some((window, status))) => Ok(Self { window, thread: Some(thread), status, alarm }),
            _ => {
                let _ = thread.join();
                Err(PlatformError::Thread)
            }
        }
    }

    pub fn status(&self) -> ListenerStatus {
        self.status
    }

    /// Shows the "new version" tray notification.
    pub fn notify_update(&self) {
        // SAFETY: posts to the listener's own window; if it is already gone the call just fails.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.window as *mut _)), WM_BEELINE_UPDATE, WPARAM(0), LPARAM(0));
        }
    }

    /// Shows the tray notification of a finished timer. The caller plays the sound.
    pub fn notify_alarm(&self, title: &str, body: &str) {
        if let Ok(mut alarm) = self.alarm.lock() {
            *alarm = Some((title.to_owned(), body.to_owned()));
        }
        // SAFETY: posts to the listener's own window; if it is already gone the call just fails.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.window as *mut _)), WM_BEELINE_ALARM, WPARAM(0), LPARAM(0));
        }
    }

    /// Leaves the Windows key to Windows (`true`) or takes it back (`false`).
    pub fn set_winkey_paused(&self, paused: bool) {
        // SAFETY: posts to the listener's own window; if it is already gone the call just fails.
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.window as *mut _)),
                WM_BEELINE_PAUSE,
                WPARAM(usize::from(paused)),
                LPARAM(0),
            );
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: posts to the listener's own window; if it is already gone the
        // call just fails.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.window as *mut _)), WM_BEELINE_STOP, WPARAM(0), LPARAM(0));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Milliseconds since the last Windows-key or hotkey trigger (for timing logs).
pub fn ms_since_trigger() -> f64 {
    let then = TRIGGER_TICKS.load(Ordering::Relaxed);
    let (mut now, mut frequency) = (0i64, 0i64);
    // SAFETY: valid out-pointers.
    unsafe {
        let _ = QueryPerformanceCounter(&mut now);
        let _ = QueryPerformanceFrequency(&mut frequency);
    }
    if then == 0 || frequency == 0 { f64::NAN } else { (now - then) as f64 * 1000.0 / frequency as f64 }
}

fn mark_trigger() {
    let mut now = 0i64;
    // SAFETY: valid out-pointer.
    unsafe {
        let _ = QueryPerformanceCounter(&mut now);
    }
    TRIGGER_TICKS.store(now, Ordering::Relaxed);
}

struct State {
    on_trigger: Box<dyn Fn(Trigger) + Send>,
    text: TrayText,
    hook: Option<HHOOK>,
    /// For the Windows key where the hook can't see it. Only while not paused.
    start_watch: Option<StartWatch>,
    paused: bool,
    icon: Option<HICON>,
    /// The balloon showing is the update notice (its click opens settings).
    update_notice: bool,
    alarm: Alarm,
    taskbar_created: u32,
}

type Ready = mpsc::Sender<Option<(isize, ListenerStatus)>>;

fn run(text: TrayText, paused: bool, on_trigger: Box<dyn Fn(Trigger) + Send>, alarm: Alarm, ready: &Ready) {
    let Some(window) = create_window() else {
        let _ = ready.send(None);
        return;
    };
    LISTENER_WINDOW.store(window.0 as isize, Ordering::Relaxed);
    // SAFETY: registering a well-known shell message name.
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let hook = if paused { None } else { install_hook() };
    let start_watch = if paused { None } else { StartWatch::start(window) };
    let state = Box::new(State { on_trigger, text, hook, start_watch, paused, icon: tray_icon(), update_notice: false, alarm, taskbar_created });
    let winkey = paused || state.hook.is_some();
    // SAFETY: the hotkey is registered for our own window and unregistered on WM_DESTROY.
    let hotkey = unsafe { RegisterHotKey(Some(window), HOTKEY_ID, MOD_ALT | MOD_NOREPEAT, VK_SPACE.0 as u32) }.is_ok();
    let state = Box::into_raw(state);
    // SAFETY: the window keeps the State pointer until WM_DESTROY frees it; only
    // this thread runs the window procedure.
    let tray = unsafe {
        SetWindowLongPtrW(window, GWLP_USERDATA, state as isize);
        let _ = SetTimer(Some(window), WATCHDOG_TIMER, WATCHDOG_MS, None);
        let tray = add_tray_icon(window, &*state);
        if !hotkey {
            notify(window, (*state).text.hotkey_taken);
        } else if !winkey {
            notify(window, (*state).text.winkey_unavailable);
        }
        tray
    };
    let _ = ready.send(Some((window.0 as isize, ListenerStatus { winkey, hotkey, tray })));

    let mut message = MSG::default();
    // SAFETY: the standard message loop of this thread. Low-level hook callbacks
    // are delivered while it pumps.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    LISTENER_WINDOW.store(0, Ordering::Relaxed);
}

fn create_window() -> Option<HWND> {
    // SAFETY: registers a class with a static window procedure and creates a
    // hidden tool window owned by this thread. It is never shown.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        let class = WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance, lpszClassName: CLASS_NAME, ..Default::default() };
        RegisterClassW(&class);
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS_NAME,
            w!("Beeline"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
        .ok()
    }
}

fn install_hook() -> Option<HHOOK> {
    WIN_DOWN.store(false, Ordering::Relaxed);
    OTHER_KEY.store(false, Ordering::Relaxed);
    // SAFETY: installs a global low-level keyboard hook served by this thread's
    // message loop; removed with UnhookWindowsHookEx.
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), Some(module.into()), 0).ok()
    }
}

fn remove_hook(hook: HHOOK) {
    // SAFETY: a hook installed by `install_hook` on this thread.
    unsafe {
        let _ = UnhookWindowsHookEx(hook);
    }
}

/// Sends a press of the unassigned mask key, marked as our own input, so the
/// Windows key currently held counts as a shortcut and doesn't open Start.
pub(crate) fn inject_start_mask() {
    let batch = [key_input(MASK_VK, false), key_input(MASK_VK, true)];
    // SAFETY: a valid INPUT array.
    unsafe {
        SendInput(&batch, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Sends a mouse movement of nothing. Windows lets a program come to the front when the last
/// input was its own; anything the user does in between takes that away.
pub(crate) fn inject_nothing() {
    let nothing = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dwExtraInfo: SELF_MARKER, ..Default::default() } },
    };
    // SAFETY: a valid INPUT; without flags it neither moves the mouse nor presses anything.
    unsafe {
        SendInput(&[nothing], std::mem::size_of::<INPUT>() as i32);
    }
}

fn key_input(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: SELF_MARKER,
            },
        },
    }
}

/// Whether a Windows key is held according to Windows, which hasn't applied the event
/// being handled in the hook yet.
pub(crate) fn winkey_held() -> bool {
    // SAFETY: plain key state queries (no allocation or I/O, fine in the hook); a
    // negative value means the key is down.
    unsafe { GetAsyncKeyState(i32::from(VK_LWIN.0)) < 0 || GetAsyncKeyState(i32::from(VK_RWIN.0)) < 0 }
}

/// "Suppress and replay" (ADR-001): Win key-down always passes, so every Win+
/// shortcut works. On a lone Win key-up the real key-up is swallowed and
/// [mask down, mask up, Win up] injected in one batch, so the shell sees
/// "Win + another key" and keeps Start closed. No allocation, logging or I/O here.
unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lparam points to a KBDLLHOOKSTRUCT.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if key.dwExtraInfo != SELF_MARKER {
            let vk = key.vkCode as u16;
            let message = wparam.0 as u32;
            let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
            if vk == VK_LWIN.0 || vk == VK_RWIN.0 {
                if down {
                    // Auto-repeat sends more key-downs; only the first starts a press. Windows is
                    // asked too: the hook misses releases on the lock screen (Win+L) and over
                    // elevated windows, and WIN_DOWN alone would then spoil the next tap.
                    if !WIN_DOWN.swap(true, Ordering::Relaxed) || !winkey_held() {
                        OTHER_KEY.store(false, Ordering::Relaxed);
                    }
                } else if WIN_DOWN.swap(false, Ordering::Relaxed) && !OTHER_KEY.load(Ordering::Relaxed) {
                    let batch = [key_input(MASK_VK, false), key_input(MASK_VK, true), key_input(vk, true)];
                    mark_trigger();
                    // SAFETY: a valid INPUT array; posting to our own window.
                    unsafe {
                        SendInput(&batch, std::mem::size_of::<INPUT>() as i32);
                        let window = HWND(LISTENER_WINDOW.load(Ordering::Relaxed) as *mut _);
                        let _ = PostMessageW(Some(window), WM_BEELINE_TAP, WPARAM(0), LPARAM(0));
                    }
                    return LRESULT(1);
                }
            } else if WIN_DOWN.load(Ordering::Relaxed) {
                OTHER_KEY.store(true, Ordering::Relaxed);
            }
        }
    }
    // SAFETY: forwards the unmodified hook arguments.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: GWLP_USERDATA holds the State set up in `run` (or 0 before that);
    // it is only used on this thread and freed exactly once, on WM_DESTROY.
    let state = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *mut State;
    if state.is_null() {
        // SAFETY: default handling for messages before the state exists.
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    }
    // SAFETY: see above.
    let state = unsafe { &mut *state };
    match message {
        WM_BEELINE_TAP => (state.on_trigger)(Trigger::WinKey),
        WM_HOTKEY if wparam.0 == HOTKEY_ID as usize => {
            mark_trigger();
            (state.on_trigger)(Trigger::Hotkey);
        }
        WM_BEELINE_SHOW => (state.on_trigger)(Trigger::Open),
        WM_BEELINE_TRAY => match (lparam.0 & 0xFFFF) as u32 {
            NIN_SELECT | NIN_KEYSELECT => (state.on_trigger)(Trigger::Open),
            NIN_BALLOONUSERCLICK if state.update_notice => (state.on_trigger)(Trigger::Settings),
            WM_CONTEXTMENU => {
                let x = (wparam.0 & 0xFFFF) as i16 as i32;
                let y = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
                show_menu(window, state, POINT { x, y });
            }
            _ => {}
        },
        WM_TIMER if wparam.0 == WATCHDOG_TIMER => {
            if !state.paused {
                if let Some(hook) = state.hook.take() {
                    remove_hook(hook);
                }
                state.hook = install_hook();
            }
        }
        WM_BEELINE_PAUSE => set_paused(window, state, wparam.0 != 0),
        WM_BEELINE_QUIT => (state.on_trigger)(Trigger::Quit),
        WM_BEELINE_UPDATE => {
            state.update_notice = true;
            notify(window, state.text.update_available);
        }
        WM_BEELINE_ALARM => {
            let alarm = state.alarm.lock().ok().and_then(|mut alarm| alarm.take());
            if let Some((title, body)) = alarm {
                state.update_notice = false;
                // Asked for by the user, so not held back like Beeline's own notices.
                show_notification(window, (&title, &body), NIIF_NONE | NIIF_NOSOUND);
            }
        }
        WM_BEELINE_STOP => {
            // SAFETY: destroying our own window on its own thread.
            unsafe {
                let _ = DestroyWindow(window);
            }
        }
        WM_DESTROY => {
            // SAFETY: undoes everything `run` set up, then frees the State.
            unsafe {
                let _ = KillTimer(Some(window), WATCHDOG_TIMER);
                let _ = UnregisterHotKey(Some(window), HOTKEY_ID);
                if let Some(hook) = state.hook.take() {
                    remove_hook(hook);
                }
                let data = tray_data(window);
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
                if let Some(icon) = state.icon.take() {
                    let _ = DestroyIcon(icon);
                }
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                drop(Box::from_raw(state as *mut State));
                PostQuitMessage(0);
            }
        }
        _ if message == state.taskbar_created && message != 0 => {
            // Explorer restarted: the tray icon must be added again.
            add_tray_icon(window, state);
        }
        // SAFETY: default handling for everything else.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

fn show_menu(window: HWND, state: &mut State, at: POINT) {
    // SAFETY: a popup menu created, shown and destroyed here. Making our window
    // the foreground window first (and posting WM_NULL after) is the documented
    // way to let the menu close when the user clicks elsewhere.
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN as usize, &windows_core::HSTRING::from(state.text.open));
        let _ = AppendMenuW(menu, MF_STRING, MENU_SETTINGS as usize, &windows_core::HSTRING::from(state.text.settings));
        let _ = AppendMenuW(menu, MF_STRING, MENU_TOUR as usize, &windows_core::HSTRING::from(state.text.tour));
        let pause_flags = MF_STRING | if state.paused { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(menu, pause_flags, MENU_PAUSE as usize, &windows_core::HSTRING::from(state.text.pause));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT as usize, &windows_core::HSTRING::from(state.text.quit));
        let _ = SetForegroundWindow(window);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        chosen.0 as u32
    };
    match chosen {
        MENU_OPEN => (state.on_trigger)(Trigger::Open),
        MENU_SETTINGS => (state.on_trigger)(Trigger::Settings),
        MENU_TOUR => (state.on_trigger)(Trigger::Tour),
        MENU_PAUSE => {
            let paused = !state.paused;
            set_paused(window, state, paused);
            (state.on_trigger)(Trigger::WinKeyPaused(paused));
        }
        MENU_QUIT => (state.on_trigger)(Trigger::Quit),
        _ => {}
    }
}

fn set_paused(window: HWND, state: &mut State, paused: bool) {
    state.paused = paused;
    if paused {
        state.start_watch = None;
        if let Some(hook) = state.hook.take() {
            remove_hook(hook);
        }
    } else {
        if state.hook.is_none() {
            state.hook = install_hook();
        }
        if state.start_watch.is_none() {
            state.start_watch = StartWatch::start(window);
        }
    }
}

const TRAY_ID: u32 = 1;
/// The tray icon chosen with the keyboard (NIN_SELECT | NINF_KEY).
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

fn tray_data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: TRAY_ID,
        ..Default::default()
    }
}

fn copy_text(target: &mut [u16], text: &str) {
    let mut end = 0;
    let room = target.len().saturating_sub(1);
    for (slot, unit) in target.iter_mut().take(room).zip(text.encode_utf16()) {
        *slot = unit;
        end += 1;
    }
    if let Some(terminator) = target.get_mut(end) {
        *terminator = 0;
    }
}

fn add_tray_icon(window: HWND, state: &State) -> bool {
    let mut data = tray_data(window);
    data.uFlags = NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP | if state.icon.is_some() { NIF_ICON } else { Default::default() };
    data.uCallbackMessage = WM_BEELINE_TRAY;
    data.hIcon = state.icon.unwrap_or_default();
    copy_text(&mut data.szTip, state.text.tooltip);
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    // SAFETY: a fully initialised NOTIFYICONDATAW for our own window.
    unsafe { Shell_NotifyIconW(NIM_ADD, &data).as_bool() && Shell_NotifyIconW(NIM_SETVERSION, &data).as_bool() }
}

/// A quiet tray notification (respects Do not disturb).
fn notify(window: HWND, text: (&str, &str)) {
    show_notification(window, text, NIIF_NONE | NIIF_RESPECT_QUIET_TIME);
}

fn show_notification(window: HWND, (title, body): (&str, &str), flags: NOTIFY_ICON_INFOTIP_FLAGS) {
    let mut data = tray_data(window);
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = flags;
    copy_text(&mut data.szInfoTitle, title);
    copy_text(&mut data.szInfo, body);
    // SAFETY: a fully initialised NOTIFYICONDATAW for our existing tray icon.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

/// The tray icon: Beeline's logo in white (`assets/logo/beeline-mark.svg`), drawn at
/// the small-icon size Windows asks for (so it is sharp at any display scale).
fn tray_icon() -> Option<HICON> {
    // SAFETY: plain metric query.
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64);
    let pixels = logo(size as usize);
    let header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: a DIB section of exactly `size`×`size` 32-bit pixels is filled from
    // `pixels` (same length); both bitmaps are deleted after CreateIconIndirect,
    // which copies them.
    unsafe {
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(None, &header, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(color.into());
            return None;
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
        let mask_bits = vec![0u8; (size as usize).div_ceil(16) * 2 * size as usize];
        let mask = CreateBitmap(size, size, 1, 1, Some(mask_bits.as_ptr().cast()));
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

/// Premultiplied BGRA pixels of the logo, anti-aliased: a magnifier with a
/// honeycomb cell as its lens. Lengths are those of the SVG (64 units wide).
fn logo(size: usize) -> Vec<u8> {
    const CENTRE: f32 = 27.0;
    const RADIUS: f32 = 18.0;
    /// How far from a corner its rounding starts.
    const SOFT: f32 = 3.5;
    const HALF_STROKE: f32 = 4.25;
    // The logo's bounds, so that it fills the icon.
    const START: f32 = 4.5;
    const SPAN: f32 = 54.0;

    let corner = |i: usize| {
        let angle = (i as f32 * 60.0 + 15.0).to_radians();
        (CENTRE + RADIUS * angle.sin(), CENTRE - RADIUS * angle.cos())
    };
    let mut outline = Vec::with_capacity(19);
    for i in 0..6 {
        let (at, before, after) = (corner(i), corner(i + 5), corner(i + 1));
        // A side of a regular hexagon is as long as its radius.
        let toward = |p: (f32, f32)| (at.0 + (p.0 - at.0) * SOFT / RADIUS, at.1 + (p.1 - at.1) * SOFT / RADIUS);
        let (from, to) = (toward(before), toward(after));
        let middle = ((from.0 + 2.0 * at.0 + to.0) / 4.0, (from.1 + 2.0 * at.1 + to.1) / 4.0);
        outline.extend([from, middle, to]);
    }
    outline.push(outline[0]);
    let mut lines: Vec<_> = outline.windows(2).map(|pair| (pair[0], pair[1])).collect();
    lines.push(((41.0, 41.0), (53.0, 53.0)));

    let scale = size as f32 / SPAN;
    let mut out = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let (px, py) = ((x as f32 + 0.5) / scale + START, (y as f32 + 0.5) / scale + START);
            let distance = lines.iter().fold(f32::MAX, |nearest, &((x0, y0), (x1, y1))| {
                let (dx, dy) = (x1 - x0, y1 - y0);
                let t = (((px - x0) * dx + (py - y0) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                nearest.min((px - x0 - t * dx).hypot(py - y0 - t * dy))
            });
            let coverage = (0.5 - (distance - HALF_STROKE) * scale).clamp(0.0, 1.0);
            let value = (coverage * 255.0).round() as u8;
            let i = (y * size + x) * 4;
            out[i..i + 4].copy_from_slice(&[value, value, value, value]);
        }
    }
    out
}
