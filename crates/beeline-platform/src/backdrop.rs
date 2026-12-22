//! The live-blurred, 24 px rounded panel surface (ADR-006).
//!
//! DWM can only round a window by its own fixed radius, so the panel surface is
//! drawn by a separate *backdrop window* with Windows.UI.Composition:
//! a `HostBackdropBrush` (the blurred desktop, as acrylic uses) plus a tint,
//! clipped to an antialiased rounded rectangle, and a `DropShadow` masked by the
//! same shape. The content window (Slint) is owned by this window, so Windows
//! always keeps the content directly above it.

use windows::Foundation::TimeSpan;
use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::{
    CompositionRoundedRectangleGeometry, Compositor, ContainerVisual, CubicBezierEasingFunction,
};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_USE_HOSTBACKDROPBRUSH, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_HWNDPARENT, GetWindowRect, MA_NOACTIVATE,
    RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, WM_MOUSEACTIVATE, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows_core::{HSTRING, Interface, w};
use windows_numerics::{Vector2, Vector3};

use crate::panel::{Motion, PanelGeometry};
use crate::window::set_dwm_attribute;

/// Live tint over the blur: `surface.acrylic`, #1E1E22 at 60 %.
const TINT: Color = Color { A: 153, R: 30, G: 30, B: 34 };
const SHADOW_BLUR: f32 = 50.0;
const SHADOW_OFFSET_Y: f32 = 18.0;
const SHADOW_OPACITY: f32 = 0.45;
/// The panel rises by this much (logical px) while it opens.
pub(crate) const OPEN_LIFT: f32 = 4.0;
/// Slint's frame lag on the shrinking panel (measured), in 100 ns ticks.
const FRAME_TICKS: i64 = 70_000;

pub(crate) struct Backdrop {
    hwnd: HWND,
    /// The owned content window, released again before the backdrop is destroyed.
    content: HWND,
    compositor: Compositor,
    root: ContainerVisual,
    shape: CompositionRoundedRectangleGeometry,
    width: f32,
    scale: f32,
    /// The height last asked for (logical px), to tell growing from shrinking.
    height: std::cell::Cell<f32>,
    _target: DesktopWindowTarget,
    _queue: DispatcherQueueController,
}

impl Backdrop {
    /// Creates the backdrop window behind `content`, which becomes owned by it.
    pub(crate) fn create(content: HWND, geometry: PanelGeometry, scale: f32) -> windows_core::Result<Self> {
        let hwnd = create_window(content)?;
        match Self::compose(hwnd, content, geometry, scale) {
            Ok(backdrop) => Ok(backdrop),
            Err(error) => {
                // SAFETY: `hwnd` is the window created above, on this thread, and
                // nothing else refers to it.
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                Err(error)
            }
        }
    }

    fn compose(hwnd: HWND, content: HWND, geometry: PanelGeometry, scale: f32) -> windows_core::Result<Self> {
        set_dwm_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, 1i32);
        set_dwm_attribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND);
        set_dwm_attribute(hwnd, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
        if !set_dwm_attribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, 1i32) {
            return Err(windows_core::Error::from_hresult(E_FAIL));
        }

        let options = DispatcherQueueOptions {
            dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            // The UI event loop already initialised COM (OLE, STA) on this thread.
            apartmentType: DQTAT_COM_NONE,
        };
        // SAFETY: called on the UI thread, whose message loop services the queue.
        let queue = unsafe { CreateDispatcherQueueController(options)? };
        let compositor = Compositor::new()?;
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        // SAFETY: `hwnd` is our live backdrop window; it has no other content.
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, true)? };

        let m = geometry.margin * scale;
        let w = geometry.width * scale;
        let max_h = geometry.max_height * scale;
        let r = geometry.radius * scale;
        let panel_offset = Vector3 { x: m, y: m, z: 0.0 };
        let full = v2(w, max_h);

        let root = compositor.CreateContainerVisual()?;
        root.SetSize(v2(w + 2.0 * m, max_h + 2.0 * m))?;
        target.SetRoot(&root)?;

        // The one shape everything follows: clip, shadow mask. Animating its size
        // animates the panel height.
        let shape = compositor.CreateRoundedRectangleGeometry()?;
        shape.SetSize(v2(w, geometry.min_height * scale))?;
        shape.SetCornerRadius(v2(r, r))?;

        // Shadow, masked by the rounded shape rendered through a visual surface.
        let shape_visual = compositor.CreateShapeVisual()?;
        shape_visual.SetSize(full)?;
        let sprite_shape = compositor.CreateSpriteShapeWithGeometry(&shape)?;
        sprite_shape.SetFillBrush(&compositor.CreateColorBrushWithColor(Color { A: 255, R: 0, G: 0, B: 0 })?)?;
        shape_visual.Shapes()?.Append(&sprite_shape)?;
        let mask_surface = compositor.CreateVisualSurface()?;
        mask_surface.SetSourceVisual(&shape_visual)?;
        mask_surface.SetSourceSize(full)?;
        let shadow = compositor.CreateDropShadow()?;
        shadow.SetMask(&compositor.CreateSurfaceBrushWithSurface(&mask_surface)?)?;
        shadow.SetBlurRadius(SHADOW_BLUR * scale)?;
        shadow.SetOffset(Vector3 { x: 0.0, y: SHADOW_OFFSET_Y * scale, z: 0.0 })?;
        shadow.SetColor(Color { A: 255, R: 0, G: 0, B: 0 })?;
        shadow.SetOpacity(SHADOW_OPACITY)?;
        let shadow_caster = compositor.CreateSpriteVisual()?;
        shadow_caster.SetSize(full)?;
        shadow_caster.SetOffset(panel_offset)?;
        shadow_caster.SetShadow(&shadow)?;
        root.Children()?.InsertAtTop(&shadow_caster)?;

        // Surface: live blur, then the tint, clipped to the rounded shape.
        let panel = compositor.CreateContainerVisual()?;
        panel.SetSize(full)?;
        panel.SetOffset(panel_offset)?;
        panel.SetClip(&compositor.CreateGeometricClipWithGeometry(&shape)?)?;
        let blur = compositor.CreateSpriteVisual()?;
        blur.SetSize(full)?;
        blur.SetBrush(&compositor.CreateHostBackdropBrush()?)?;
        let tint = compositor.CreateSpriteVisual()?;
        tint.SetSize(full)?;
        tint.SetBrush(&compositor.CreateColorBrushWithColor(TINT)?)?;
        panel.Children()?.InsertAtTop(&blur)?;
        panel.Children()?.InsertAtTop(&tint)?;
        root.Children()?.InsertAtTop(&panel)?;
        root.SetOpacity(0.0)?;

        // Owned windows always stay above their owner.
        // SAFETY: both are live windows created on this thread.
        unsafe {
            SetWindowLongPtrW(content, GWLP_HWNDPARENT, hwnd.0 as isize);
        }

        Ok(Self {
            hwnd,
            content,
            compositor,
            root,
            shape,
            width: w,
            scale,
            height: std::cell::Cell::new(geometry.min_height),
            _target: target,
            _queue: queue,
        })
    }

    /// Moves and sizes the backdrop window to exactly cover `rect` (physical px).
    pub(crate) fn set_bounds(&self, rect: RECT) {
        // SAFETY: our own live window.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(crate) fn set_visible(&self, visible: bool) {
        // SAFETY: our own live window.
        unsafe {
            let _ = ShowWindow(self.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }

    /// Fades the panel in (rising by `OPEN_LIFT`) or out.
    pub(crate) fn animate_visibility(&self, visible: bool, motion: Motion) -> windows_core::Result<()> {
        let opacity = HSTRING::from("Opacity");
        let offset = HSTRING::from("Offset");
        let rest = Vector3 { x: 0.0, y: 0.0, z: 0.0 };
        if visible {
            self.root.StopAnimation(&opacity)?;
            self.root.StopAnimation(&offset)?;
            self.root.SetOpacity(0.0)?;
            self.root.SetOffset(Vector3 { x: 0.0, y: -OPEN_LIFT * self.scale, z: 0.0 })?;
        }
        let target_opacity = if visible { 1.0 } else { 0.0 };
        if motion.duration_ms == 0 {
            self.root.StopAnimation(&opacity)?;
            self.root.SetOpacity(target_opacity)?;
            if visible {
                self.root.SetOffset(rest)?;
            }
            return Ok(());
        }
        let easing = self.easing(motion)?;
        let fade = self.compositor.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrameWithEasingFunction(1.0, target_opacity, &easing)?;
        fade.SetDuration(duration(motion))?;
        self.root.StartAnimation(&opacity, &fade)?;
        if visible {
            let lift = self.compositor.CreateVector3KeyFrameAnimation()?;
            lift.InsertKeyFrameWithEasingFunction(1.0, rest, &easing)?;
            lift.SetDuration(duration(motion))?;
            self.root.StartAnimation(&offset, &lift)?;
        }
        Ok(())
    }

    /// Resizes the rounded panel to `height` logical px.
    pub(crate) fn animate_height(&self, height: f32, motion: Motion) -> windows_core::Result<()> {
        let size = HSTRING::from("Size");
        let target = v2(self.width, height * self.scale);
        if motion.duration_ms == 0 {
            self.height.set(height);
            self.shape.StopAnimation(&size)?;
            return self.shape.SetSize(target);
        }
        let shrinking = height < self.height.get();
        self.height.set(height);
        let resize = self.compositor.CreateVector2KeyFrameAnimation()?;
        resize.InsertKeyFrameWithEasingFunction(1.0, target, &self.easing(motion)?)?;
        resize.SetDuration(duration(motion))?;
        if shrinking {
            // The content (and its border) is drawn by Slint, one frame behind the
            // compositor: shrinking the blur a frame later keeps it under the border.
            resize.SetDelayTime(TimeSpan { duration: FRAME_TICKS })?;
        }
        self.shape.StartAnimation(&size, &resize)
    }

    fn easing(&self, motion: Motion) -> windows_core::Result<CubicBezierEasingFunction> {
        let [x1, y1, x2, y2] = motion.easing;
        self.compositor.CreateCubicBezierEasingFunction(v2(x1, y1), v2(x2, y2))
    }
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        // SAFETY: both are our windows, on the thread that created them. The
        // content window is released first: destroying an owner window would
        // destroy the windows it owns.
        unsafe {
            SetWindowLongPtrW(self.content, GWLP_HWNDPARENT, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}

fn duration(motion: Motion) -> TimeSpan {
    // TimeSpan counts 100 ns ticks.
    TimeSpan { duration: i64::from(motion.duration_ms) * 10_000 }
}

extern "system" fn backdrop_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        // The backdrop never takes focus; the content window keeps it.
        return LRESULT(MA_NOACTIVATE as isize);
    }
    // SAFETY: default processing for a message sent to our own window class.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn create_window(content: HWND) -> windows_core::Result<HWND> {
    let class = w!("BeelineBackdrop");
    // SAFETY: registers a class with a static window procedure and creates a
    // popup window covering the content window's rectangle; every pointer passed
    // stays valid for the duration of its call.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(backdrop_proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        // Returns 0 if the class already exists, which is fine.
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
