//! SPIKE (throwaway): can a WH_KEYBOARD_LL hook turn a lone Win-key tap into a
//! Beeline trigger without opening the Start menu, while leaving every
//! Win+combo untouched?
//!
//! Strategy ("suppress-and-replay"):
//!   * Win key-down always passes through, so Windows sees Win held and all
//!     Win+X combos keep working natively.
//!   * Any other key while Win is held marks the press as a combo -> we do nothing.
//!   * On Win key-up with no other key in between, we swallow the physical
//!     key-up and inject one atomic batch: [mask-key down, mask-key up, Win up].
//!     The shell now sees "Win + some key", so it does not open Start.
//!     The mask key is VK 0xE8, which is unassigned (same trick AutoHotkey uses).
//!
//! Alternative strategy "pass" (for comparison): inject only the mask key and
//! let the physical Win key-up through.
//!
//! Modes:
//!   winkey-hook selftest [suppress|pass]   automated test with synthetic key presses
//!   winkey-hook interactive [seconds]      hook installed for N seconds; press keys yourself

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// dwExtraInfo marker on events we inject ourselves; the hook ignores them.
const SELF_MARKER: usize = 0xBEE1_0001;
const MASK_VK: u16 = 0xE8;

static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static OTHER_KEY: AtomicBool = AtomicBool::new(false);
static SUPPRESS_STRATEGY: AtomicBool = AtomicBool::new(true);
static TRIGGERS: AtomicU32 = AtomicU32::new(0);
static MAX_HOOK_TICKS: AtomicU64 = AtomicU64::new(0);
static TOTAL_HOOK_TICKS: AtomicU64 = AtomicU64::new(0);
static HOOK_CALLS: AtomicU64 = AtomicU64::new(0);

fn key_input(vk: u16, up: bool, extra: usize) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: extra,
            },
        },
    }
}

fn now_ticks() -> i64 {
    let mut t = 0i64;
    // SAFETY: valid out-pointer; QPC cannot fail on XP+.
    unsafe {
        let _ = QueryPerformanceCounter(&mut t);
    }
    t
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let start = now_ticks();
    let mut swallow = false;

    if code == HC_ACTION as i32 {
        // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lparam points to a KBDLLHOOKSTRUCT.
        let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if kb.dwExtraInfo != SELF_MARKER {
            let vk = kb.vkCode as u16;
            let is_win = vk == VK_LWIN.0 || vk == VK_RWIN.0;
            let msg = wparam.0 as u32;
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;

            if is_win {
                if down {
                    // Auto-repeat sends repeated key-downs; only the first resets the combo flag.
                    if !WIN_DOWN.swap(true, Ordering::Relaxed) {
                        OTHER_KEY.store(false, Ordering::Relaxed);
                    }
                } else if WIN_DOWN.swap(false, Ordering::Relaxed)
                    && !OTHER_KEY.load(Ordering::Relaxed)
                {
                    // Lone tap.
                    if SUPPRESS_STRATEGY.load(Ordering::Relaxed) {
                        let batch = [
                            key_input(MASK_VK, false, SELF_MARKER),
                            key_input(MASK_VK, true, SELF_MARKER),
                            key_input(vk, true, SELF_MARKER),
                        ];
                        // SAFETY: batch is a valid slice of INPUT structs.
                        unsafe { SendInput(&batch, std::mem::size_of::<INPUT>() as i32) };
                        swallow = true;
                    } else {
                        let batch = [
                            key_input(MASK_VK, false, SELF_MARKER),
                            key_input(MASK_VK, true, SELF_MARKER),
                        ];
                        // SAFETY: as above.
                        unsafe { SendInput(&batch, std::mem::size_of::<INPUT>() as i32) };
                    }
                    TRIGGERS.fetch_add(1, Ordering::Relaxed);
                }
            } else if WIN_DOWN.load(Ordering::Relaxed) {
                OTHER_KEY.store(true, Ordering::Relaxed);
            }
        }
    }

    let elapsed = (now_ticks() - start) as u64;
    MAX_HOOK_TICKS.fetch_max(elapsed, Ordering::Relaxed);
    TOTAL_HOOK_TICKS.fetch_add(elapsed, Ordering::Relaxed);
    HOOK_CALLS.fetch_add(1, Ordering::Relaxed);

    if swallow {
        return LRESULT(1);
    }
    // SAFETY: forwarding the unmodified hook arguments.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Executable name of the process owning the foreground window.
fn foreground_exe() -> String {
    // SAFETY: plain Win32 queries with valid buffers; handle is closed.
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return format!("<pid {pid}>");
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            proc,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(proc);
        if ok.is_err() {
            return "<unknown>".into();
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit('\\').next().unwrap_or(&path).to_string()
    }
}

fn send(inputs: &[INPUT]) {
    // SAFETY: valid INPUT slice.
    unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
}

fn tap_win() {
    // No marker: the hook treats these like real key presses.
    send(&[key_input(VK_LWIN.0, false, 0)]);
    std::thread::sleep(Duration::from_millis(40));
    send(&[key_input(VK_LWIN.0, true, 0)]);
}

fn press_escape() {
    send(&[key_input(VK_ESCAPE.0, false, 0), key_input(VK_ESCAPE.0, true, 0)]);
}

fn is_start_like(exe: &str) -> bool {
    let e = exe.to_ascii_lowercase();
    e.contains("startmenuexperiencehost") || e.contains("searchhost") || e.contains("shellexperiencehost")
}

fn run_selftest(main_thread: u32) {
    std::thread::sleep(Duration::from_millis(300));
    let mut results = Vec::new();

    // 1. Lone Win taps -> expect trigger, no Start menu.
    for i in 0..5 {
        let before = TRIGGERS.load(Ordering::Relaxed);
        let t0 = Instant::now();
        tap_win();
        std::thread::sleep(Duration::from_millis(700));
        let fg = foreground_exe();
        let triggered = TRIGGERS.load(Ordering::Relaxed) > before;
        let start_opened = is_start_like(&fg);
        if start_opened {
            press_escape();
            std::thread::sleep(Duration::from_millis(400));
        }
        results.push(format!(
            "tap {i}: triggered={triggered} start_opened={start_opened} foreground={fg} ({} ms incl. wait)",
            t0.elapsed().as_millis()
        ));
    }

    // 2. Win+Shift combo (harmless) -> expect no trigger, no Start.
    let before = TRIGGERS.load(Ordering::Relaxed);
    send(&[key_input(VK_LWIN.0, false, 0)]);
    std::thread::sleep(Duration::from_millis(30));
    send(&[key_input(VK_LSHIFT.0, false, 0), key_input(VK_LSHIFT.0, true, 0)]);
    std::thread::sleep(Duration::from_millis(30));
    send(&[key_input(VK_LWIN.0, true, 0)]);
    std::thread::sleep(Duration::from_millis(700));
    let fg = foreground_exe();
    let combo_triggered = TRIGGERS.load(Ordering::Relaxed) > before;
    if is_start_like(&fg) {
        press_escape();
    }
    results.push(format!(
        "win+shift combo: triggered={combo_triggered} (expected false) start_opened={} foreground={fg}",
        is_start_like(&fg)
    ));

    for r in &results {
        println!("{r}");
    }
    // SAFETY: posting WM_QUIT to our own main thread's queue.
    unsafe {
        let _ = PostThreadMessageW(main_thread, WM_QUIT, WPARAM(0), LPARAM(0));
    }
}

fn baseline_check() {
    // Sanity check of the detection method: without the hook, a Win tap must open Start.
    tap_win();
    std::thread::sleep(Duration::from_millis(700));
    let fg = foreground_exe();
    println!("baseline (no hook): foreground after Win tap = {fg}, start_like={}", is_start_like(&fg));
    if is_start_like(&fg) {
        press_escape();
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("selftest");
    let strategy = args.get(2).map(String::as_str).unwrap_or("suppress");
    SUPPRESS_STRATEGY.store(strategy != "pass", Ordering::Relaxed);

    if mode == "selftest" {
        baseline_check();
    }

    let mut freq = 0i64;
    // SAFETY: valid out-pointer.
    unsafe {
        let _ = QueryPerformanceFrequency(&mut freq);
    }

    // SAFETY: installing a global LL hook with a valid module handle and callback.
    let hook = unsafe {
        let hmod = GetModuleHandleW(None).expect("module handle");
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), Some(hmod.into()), 0)
            .expect("SetWindowsHookExW")
    };
    println!("hook installed (strategy: {strategy})");

    // SAFETY: trivially safe.
    let main_thread = unsafe { GetCurrentThreadId() };
    match mode {
        "interactive" => {
            let secs: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(30);
            SUPPRESS_STRATEGY.store(true, Ordering::Relaxed);
            println!("interactive for {secs}s: tap Win alone (should NOT open Start), try Win+E etc. (should work)");
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(secs));
                // SAFETY: posting to our own main thread.
                unsafe {
                    let _ = PostThreadMessageW(main_thread, WM_QUIT, WPARAM(0), LPARAM(0));
                }
            });
        }
        _ => {
            std::thread::spawn(move || run_selftest(main_thread));
        }
    }

    // LL hooks are called on the installing thread, which must pump messages.
    let mut msg = MSG::default();
    // SAFETY: standard message loop.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = UnhookWindowsHookEx(hook);
    }

    let calls = HOOK_CALLS.load(Ordering::Relaxed).max(1);
    let to_us = |t: u64| t as f64 * 1_000_000.0 / freq as f64;
    println!(
        "triggers={} hook calls={} avg hook time={:.1} us max hook time={:.1} us",
        TRIGGERS.load(Ordering::Relaxed),
        calls,
        to_us(TOTAL_HOOK_TICKS.load(Ordering::Relaxed) / calls),
        to_us(MAX_HOOK_TICKS.load(Ordering::Relaxed)),
    );
}
