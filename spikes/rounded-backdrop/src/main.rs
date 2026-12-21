//! SPIKE (throwaway): a 24 px rounded, live-blurred panel on Windows 11.
//!
//! DWM can only round windows by its own fixed radius, so here DWM rounding and
//! the system backdrop are off and the panel shape is drawn with documented
//! Windows.UI.Composition on the Win32 window (ICompositorDesktopInterop):
//!   shadow  : LayerVisual + DropShadow around a rounded ShapeVisual
//!   backdrop: SpriteVisual with Compositor.CreateHostBackdropBrush(), clipped
//!             to a 24 px rounded rectangle, plus a #1E1E22 tint at 60 %
//!   content : Slint (software renderer) on top, transparent outside the panel
//! The window is larger than the panel by MARGIN on each side so the shadow fits.
//!
//! Usage: rounded-backdrop [seconds-visible] [hide-show-cycles]
//! BEE_SOLID=1 forces the fallback (no composition, solid panel drawn by Slint).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::ComponentHandle;
use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::Compositor;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::ViewManagement::UISettings;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{w, Interface};
use windows_numerics::{Vector2, Vector3};

const PANEL_W: f32 = 680.0;
const PANEL_H: f32 = 280.0;
const MARGIN: f32 = 56.0;
const RADIUS: f32 = 24.0;

slint::slint! {
    export component Panel inherits Window {
        no-frame: true;
        always-on-top: true;
        background: transparent;
        width: 792px;   // PANEL_W + 2 * MARGIN
        height: 392px;  // PANEL_H + 2 * MARGIN
        title: "Beeline spike";
        in property <bool> solid;

        Rectangle {
            x: 56px; y: 56px; width: 680px; height: 280px;
            border-radius: 24px;
            border-width: 1px;
            border-color: #ffffff1a;
            background: solid ? #1f1f23 : transparent;
            clip: true;

            VerticalLayout {
                Rectangle {
                    height: 64px;
                    HorizontalLayout {
                        padding-left: 24px;
                        padding-right: 24px;
                        input := TextInput {
                            vertical-alignment: center;
                            font-size: 24px;
                            font-family: "Segoe UI Variable Display";
                            color: #fffffff2;
                            text: "te";
                            single-line: true;
                        }
                    }
                }
                Rectangle { height: 1px; background: #ffffff14; }
                VerticalLayout {
                    padding: 8px;
                    spacing: 2px;
                    for item[i] in ["Terminál", "Task Manager", "Steam", "Date & time"] : Rectangle {
                        height: 48px;
                        border-radius: 16px;
                        background: i == 0 ? #ffffff1c : transparent;
                        HorizontalLayout {
                            padding-left: 12px;
                            spacing: 12px;
                            alignment: start;
                            Rectangle {
                                width: 28px; height: 28px; y: 10px;
                                border-radius: 6px;
                                background: #ffffff24;
                            }
                            Text {
                                text: item;
                                vertical-alignment: center;
                                font-size: 15px;
                                font-weight: 600;
                                font-family: "Segoe UI Variable Text";
                                color: i == 0 ? #ffffff : #ffffffdb;
                            }
                        }
                    }
                }
            }
        }

        init => { input.focus(); }
    }
}

/// A back window that carries only the composition visuals (shadow, blur, tint).
/// The Slint window is owned by it, so Windows always keeps Slint above it.
/// (Composition visuals on the Slint window itself were drawn over the Slint
/// content whatever `isTopmost` said, so they live in their own window.)
struct Backdrop {
    hwnd: HWND,
    _queue: DispatcherQueueController,
    _compositor: Compositor,
    _target: DesktopWindowTarget,
}

impl Backdrop {
    fn set_visible(&self, visible: bool) {
        // SAFETY: our own live window.
        unsafe {
            let _ = ShowWindow(self.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
}

extern "system" fn backdrop_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    // SAFETY: default processing for our own window class.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn create_backdrop_window(content: HWND) -> windows_core::Result<HWND> {
    // SAFETY: registers a class with a static wndproc and creates a popup window
    // with the same rectangle as our content window; all pointers are valid
    // for the duration of each call.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = w!("BeelineBackdropSpike");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(backdrop_proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let mut r = RECT::default();
        GetWindowRect(content, &mut r)?;
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class,
            w!(""),
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
}

fn hwnd_of(window: &slint::Window) -> Option<HWND> {
    let handle = window.window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

fn set_dwm<T>(hwnd: HWND, attr: DWMWINDOWATTRIBUTE, value: T) -> bool {
    // SAFETY: documented DWM attribute on a window we own; the pointer refers to
    // a local value of exactly the passed size for the duration of the call.
    unsafe {
        DwmSetWindowAttribute(hwnd, attr, &value as *const T as _, std::mem::size_of::<T>() as u32).is_ok()
    }
}

fn style_window(hwnd: HWND, composition: bool) {
    let dark = set_dwm(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, 1i32);
    // The panel draws its own 24 px shape: no DWM rounding, border or backdrop.
    let corner = set_dwm(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND);
    let border = set_dwm(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
    let host = composition && set_dwm(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, 1i32);
    // SAFETY: style changes on a window we own, followed by SWP_FRAMECHANGED.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_TOOLWINDOW.0 as isize);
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
    }
    println!("dwm: dark={dark} donotround={corner} noborder={border} hostbackdrop={host}");
}

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}

fn build_backdrop(content: HWND, scale: f32) -> windows_core::Result<Backdrop> {
    let hwnd = create_backdrop_window(content)?;
    style_window(hwnd, true);
    let options = DispatcherQueueOptions {
        dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
        threadType: DQTYPE_THREAD_CURRENT,
        // winit already initialised OLE (STA) on this thread.
        apartmentType: DQTAT_COM_NONE,
    };
    // SAFETY: called once on the UI thread, which pumps messages (winit loop).
    let queue = unsafe { CreateDispatcherQueueController(options)? };
    let compositor = Compositor::new()?;
    let interop: ICompositorDesktopInterop = compositor.cast()?;
    // SAFETY: hwnd is our live backdrop window, which has no other content.
    let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, true)? };

    let (m, w, h, r) = (MARGIN * scale, PANEL_W * scale, PANEL_H * scale, RADIUS * scale);
    let panel_offset = Vector3 { x: m, y: m, z: 0.0 };

    let root = compositor.CreateContainerVisual()?;
    root.SetSize(v2(w + 2.0 * m, h + 2.0 * m))?;
    target.SetRoot(&root)?;

    let shape = compositor.CreateRoundedRectangleGeometry()?;
    shape.SetSize(v2(w, h))?;
    shape.SetCornerRadius(v2(r, r))?;

    // Shadow: a DropShadow whose mask is the rounded shape (rendered through a
    // CompositionVisualSurface), cast by an empty sprite the size of the panel.
    // (A LayerVisual shadow filled the whole window black.)
    let shape_visual = compositor.CreateShapeVisual()?;
    shape_visual.SetSize(v2(w, h))?;
    let sprite_shape = compositor.CreateSpriteShapeWithGeometry(&shape)?;
    sprite_shape.SetFillBrush(&compositor.CreateColorBrushWithColor(Color { A: 255, R: 0, G: 0, B: 0 })?)?;
    shape_visual.Shapes()?.Append(&sprite_shape)?;
    let surface = compositor.CreateVisualSurface()?;
    surface.SetSourceVisual(&shape_visual)?;
    surface.SetSourceSize(v2(w, h))?;
    let shadow = compositor.CreateDropShadow()?;
    shadow.SetMask(&compositor.CreateSurfaceBrushWithSurface(&surface)?)?;
    shadow.SetBlurRadius(50.0 * scale)?;
    shadow.SetOffset(Vector3 { x: 0.0, y: 18.0 * scale, z: 0.0 })?;
    shadow.SetColor(Color { A: 255, R: 0, G: 0, B: 0 })?;
    shadow.SetOpacity(0.45)?;
    let shadow_caster = compositor.CreateSpriteVisual()?;
    shadow_caster.SetSize(v2(w, h))?;
    shadow_caster.SetOffset(panel_offset)?;
    shadow_caster.SetShadow(&shadow)?;
    if std::env::var("BEE_NOSHADOW").is_err() {
        root.Children()?.InsertAtTop(&shadow_caster)?;
    }

    // Backdrop: live blur of what is behind the window, then the tint, both
    // clipped to the antialiased 24 px rounded rectangle.
    let panel = compositor.CreateContainerVisual()?;
    panel.SetSize(v2(w, h))?;
    panel.SetOffset(panel_offset)?;
    panel.SetClip(&compositor.CreateGeometricClipWithGeometry(&shape)?)?;
    let blur = compositor.CreateSpriteVisual()?;
    blur.SetSize(v2(w, h))?;
    blur.SetBrush(&compositor.CreateHostBackdropBrush()?)?;
    let tint = compositor.CreateSpriteVisual()?;
    tint.SetSize(v2(w, h))?;
    tint.SetBrush(&compositor.CreateColorBrushWithColor(Color { A: 153, R: 30, G: 30, B: 34 })?)?;
    if std::env::var("BEE_NOBLUR").is_err() {
        panel.Children()?.InsertAtTop(&blur)?;
    }
    if std::env::var("BEE_NOTINT").is_err() {
        panel.Children()?.InsertAtTop(&tint)?;
    }
    root.Children()?.InsertAtTop(&panel)?;

    // Own the content window (owned windows always stay above their owner),
    // then show the backdrop under it.
    // SAFETY: both are our live windows on this thread.
    unsafe {
        SetWindowLongPtrW(content, GWLP_HWNDPARENT, hwnd.0 as isize);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(content, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }

    Ok(Backdrop { hwnd, _queue: queue, _compositor: compositor, _target: target })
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

    let effects = UISettings::new().and_then(|s| s.AdvancedEffectsEnabled());
    println!("transparency effects enabled: {effects:?}");
    let composition = std::env::var("BEE_SOLID").is_err() && effects.unwrap_or(false);
    println!("mode: {}", if composition { "composition backdrop" } else { "solid fallback" });

    let ui = Panel::new()?;
    ui.set_solid(!composition);

    // Panel centred on the primary monitor, ~22 % from the top (window includes the shadow margin).
    // SAFETY: trivial metric queries.
    let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let scale = ui.window().scale_factor();
    let win_w = ((PANEL_W + 2.0 * MARGIN) * scale) as i32;
    let top = (sh as f32 * 0.22 - MARGIN * scale) as i32;
    ui.window().set_position(slint::PhysicalPosition::new((sw - win_w) / 2, top));

    ui.show()?;
    println!("show() returned after {:.1} ms from main()", t0.elapsed().as_secs_f64() * 1000.0);

    let backdrop: Rc<RefCell<Option<Backdrop>>> = Rc::new(RefCell::new(None));
    {
        let weak = ui.as_weak();
        let backdrop = backdrop.clone();
        slint::Timer::single_shot(Duration::from_millis(1), move || {
            let Some(ui) = weak.upgrade() else { return };
            let Some(hwnd) = hwnd_of(ui.window()) else {
                println!("no hwnd on first tick");
                return;
            };
            style_window(hwnd, false);
            if composition {
                let tb = Instant::now();
                match build_backdrop(hwnd, ui.window().scale_factor()) {
                    Ok(b) => {
                        println!("composition backdrop built in {:.1} ms", tb.elapsed().as_secs_f64() * 1000.0);
                        *backdrop.borrow_mut() = Some(b);
                    }
                    Err(e) => {
                        println!("composition backdrop failed: {e:?}; falling back to solid");
                        ui.set_solid(true);
                    }
                }
            }
            println!("styled after {:.1} ms from main()", t0.elapsed().as_secs_f64() * 1000.0);
        });
    }

    let weak = ui.as_weak();
    let remaining = Rc::new(Cell::new(cycles * 2));
    let backdrop_for_cycles = backdrop.clone();
    slint::Timer::single_shot(Duration::from_millis(800), move || {
        let (ws, private) = memory_mb();
        println!("memory after startup: working set {ws:.1} MB, private {private:.1} MB");
        let timer = slint::Timer::default();
        let weak2 = weak.clone();
        let remaining2 = remaining.clone();
        let backdrop = backdrop_for_cycles.clone();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(150), move || {
            let Some(ui) = weak2.upgrade() else { return };
            let left = remaining2.get();
            if left == 0 {
                return;
            }
            remaining2.set(left - 1);
            let showing = left % 2 == 1;
            if let Some(b) = backdrop.borrow().as_ref() {
                b.set_visible(showing);
            }
            let _ = if showing { ui.show() } else { ui.hide() };
            if left == 1 {
                let (ws, private) = memory_mb();
                println!("memory after {cycles} hide/show cycles: working set {ws:.1} MB, private {private:.1} MB");
                println!("VISIBLE NOW for {visible_secs}s");
                slint::Timer::single_shot(Duration::from_secs(visible_secs), || {
                    let _ = slint::quit_event_loop();
                });
            }
        });
        // Keep the repeated timer alive for the lifetime of the event loop.
        std::mem::forget(timer);
    });

    let result = slint::run_event_loop_until_quit();
    drop(backdrop);
    result
}
