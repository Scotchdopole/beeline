//! SPIKE (throwaway): can Slint render a frameless, always-on-top panel with a
//! native Windows 11 acrylic backdrop, and how fast can it be shown/hidden?
//!
//! Measures: main() -> first frame, hide/show latency (show() call -> next
//! rendered frame), memory after startup.
//!
//! Usage: acrylic-window [seconds-visible] [hide-show-cycles]
//! Renderer is picked with SLINT_BACKEND (e.g. winit-femtovg, winit-software).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{ComponentHandle, RenderingState};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::*;

slint::slint! {
    import { ScrollView } from "std-widgets.slint";

    export component Panel inherits Window {
        no-frame: true;
        always-on-top: true;
        background: transparent;
        width: 680px;
        height: 300px;
        title: "Beeline spike";

        Rectangle {
            // Light tint over the acrylic; the DWM backdrop does the blur.
            background: #121214a8;
            border-radius: 8px;

            VerticalLayout {
                padding: 0px;
                Rectangle {
                    height: 64px;
                    HorizontalLayout {
                        padding-left: 22px;
                        padding-right: 22px;
                        alignment: stretch;
                        input := TextInput {
                            vertical-alignment: center;
                            font-size: 22px;
                            font-family: "Segoe UI Variable Display";
                            color: #f2f2f2;
                            text: "Calc";
                            single-line: true;
                        }
                    }
                }
                Rectangle { height: 1px; background: #ffffff14; }
                VerticalLayout {
                    padding: 8px;
                    spacing: 2px;
                    for item[i] in ["Calculator", "Calendar", "Camera", "Character Map"] : Rectangle {
                        height: 46px;
                        border-radius: 6px;
                        background: i == 0 ? #ffffff1f : transparent;
                        HorizontalLayout {
                            padding-left: 14px;
                            Text {
                                text: item;
                                vertical-alignment: center;
                                font-size: 15px;
                                font-family: "Segoe UI Variable Text";
                                color: i == 0 ? #ffffff : #d0d0d0;
                            }
                        }
                    }
                }
            }
        }

        init => { input.focus(); }
    }
}

fn hwnd_of(window: &slint::Window) -> Option<HWND> {
    let handle = window.window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

fn apply_backdrop(hwnd: HWND) {
    // SAFETY: documented DWM attributes on a window we own; pointers reference
    // correctly sized local values for the duration of each call.
    unsafe {
        let dark: i32 = 1;
        let r1 = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
        let corner = DWMWCP_ROUND;
        let r2 = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as _, 4);
        let backdrop = DWMSBT_TRANSIENTWINDOW; // acrylic
        let r3 = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const _ as _, 4);
        let m: i32 = std::env::var("BEE_MARGIN").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let margins = MARGINS { cxLeftWidth: m, cxRightWidth: m, cyTopHeight: m, cyBottomHeight: m };
        let r4 = DwmExtendFrameIntoClientArea(hwnd, &margins);
        // Keep it out of the taskbar / Alt+Tab like a launcher should be.
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_TOOLWINDOW.0 as isize);
        // Without a system menu / caption DWM draws no caption buttons into the
        // extended frame.
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let strip = (WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_THICKFRAME).0 as isize;
        SetWindowLongPtrW(hwnd, GWL_STYLE, (style & !strip) | WS_POPUP.0 as isize);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        println!(
            "style after: {:#x} ex: {:#x}",
            GetWindowLongPtrW(hwnd, GWL_STYLE),
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE)
        );
        println!(
            "dwm: dark={:?} corner={:?} backdrop={:?} extend={:?}",
            r1.is_ok(), r2.is_ok(), r3.is_ok(), r4.is_ok()
        );
    }
}

fn memory_mb() -> (f64, f64) {
    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
    // SAFETY: valid struct pointer and size.
    unsafe {
        let _ = GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut c as *mut _ as *mut _,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        );
    }
    (c.WorkingSetSize as f64 / 1048576.0, c.PrivateUsage as f64 / 1048576.0)
}

fn main() -> Result<(), slint::PlatformError> {
    let t0 = Instant::now();
    let args: Vec<String> = std::env::args().collect();
    let visible_secs: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(4);
    let cycles: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);

    let ui = Panel::new()?;

    // Center horizontally on the primary monitor, ~22% from the top.
    // SAFETY: trivial metric queries.
    let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let scale = ui.window().scale_factor();
    let w = (680.0 * scale) as i32;
    ui.window().set_position(slint::PhysicalPosition::new((sw - w) / 2, (sh as f32 * 0.22) as i32));

    let first_frame = Rc::new(Cell::new(false));
    let show_requested: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
    let show_latencies: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));

    {
        let weak = ui.as_weak();
        let first_frame = first_frame.clone();
        let show_requested = show_requested.clone();
        let show_latencies = show_latencies.clone();
        ui.window()
            .set_rendering_notifier(move |state, api| match state {
                RenderingState::RenderingSetup => {
                    println!("renderer: {:?}", api);
                    if let Some(ui) = weak.upgrade() {
                        if let Some(hwnd) = hwnd_of(ui.window()) {
                            apply_backdrop(hwnd);
                        }
                    }
                }
                RenderingState::AfterRendering => {
                    if !first_frame.replace(true) {
                        println!("first frame after {:.1} ms from main()", t0.elapsed().as_secs_f64() * 1000.0);
                    }
                    if let Some(req) = show_requested.take() {
                        show_latencies.borrow_mut().push(req.elapsed().as_secs_f64() * 1000.0);
                    }
                }
                _ => {}
            })
            .unwrap_or_else(|e| println!("rendering notifier unavailable: {e:?}"));
    }

    ui.show()?;
    println!("show() returned after {:.1} ms from main()", t0.elapsed().as_secs_f64() * 1000.0);
    if let Some(hwnd) = hwnd_of(ui.window()) {
        apply_backdrop(hwnd);
    }

    // After a short while: report memory, then run hide/show cycles, then keep
    // the panel visible for `visible_secs` (for a screenshot), then quit.
    let weak = ui.as_weak();
    let remaining = Rc::new(Cell::new(cycles * 2));
    let timer = slint::Timer::default();
    let show_requested2 = show_requested.clone();
    let weak_early = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(1), move || {
        if let Some(ui) = weak_early.upgrade() {
            match hwnd_of(ui.window()) {
                Some(hwnd) => {
                    println!("backdrop applied from first event-loop tick");
                    apply_backdrop(hwnd);
                }
                None => println!("no hwnd on first tick"),
            }
        }
    });
    slint::Timer::single_shot(Duration::from_millis(800), move || {
        let (ws, private) = memory_mb();
        println!("memory after startup: working set {ws:.1} MB, private {private:.1} MB");
        let weak2 = weak.clone();
        let remaining2 = remaining.clone();
        let show_latencies = show_latencies.clone();
        let show_requested = show_requested2.clone();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(150), move || {
            let Some(ui) = weak2.upgrade() else { return };
            let left = remaining2.get();
            if left == 0 {
                return;
            }
            remaining2.set(left - 1);
            if left % 2 == 0 {
                let _ = ui.hide();
            } else {
                show_requested.set(Some(Instant::now()));
                let _ = ui.show();
            }
            if left == 1 {
                let v = show_latencies.borrow();
                if !v.is_empty() {
                    let max = v.iter().cloned().fold(0.0, f64::max);
                    let avg = v.iter().sum::<f64>() / v.len() as f64;
                    println!("show() -> frame: n={} avg {avg:.1} ms, max {max:.1} ms", v.len());
                }
                let (ws, private) = memory_mb();
                println!("memory after cycles: working set {ws:.1} MB, private {private:.1} MB");
                println!("VISIBLE NOW for {visible_secs}s");
                slint::Timer::single_shot(Duration::from_secs(visible_secs), || {
                    let _ = slint::quit_event_loop();
                });
            }
        });
        // Keep the repeated timer alive for the lifetime of the event loop.
        std::mem::forget(timer);
    });

    slint::run_event_loop_until_quit()
}
