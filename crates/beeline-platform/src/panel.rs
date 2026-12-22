//! The search panel's two windows, kept in step: the content window (Slint)
//! and, when transparency effects are on, the live-blur backdrop window under it.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;

use crate::backdrop::Backdrop;
use crate::window::{self, ContentSubclass};
use crate::PlatformError;

/// Panel measurements in logical pixels (see `docs/design-system.md`).
#[derive(Clone, Copy, Debug)]
pub struct PanelGeometry {
    /// Panel width.
    pub width: f32,
    /// Height of the panel with nothing but the search field.
    pub min_height: f32,
    /// Tallest the panel can get; the windows are sized for it.
    pub max_height: f32,
    /// Transparent space around the panel, where the shadow is drawn.
    pub margin: f32,
    /// Corner radius of the panel.
    pub radius: f32,
    /// Panel top, as a fraction of the primary monitor's work-area height.
    pub top_fraction: f32,
}

/// Duration and cubic-bezier easing `[x1, y1, x2, y2]` of one transition.
/// A duration of 0 applies the change at once.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub duration_ms: u32,
    pub easing: [f32; 4],
}

/// Owns the platform side of the panel for the lifetime of the content window.
pub struct PanelHost {
    content: HWND,
    geometry: PanelGeometry,
    scale: f32,
    backdrop: Option<Backdrop>,
    _subclass: Option<ContentSubclass>,
}

impl PanelHost {
    /// Takes over the already created content window.
    ///
    /// `live_backdrop` asks for the blurred backdrop; if Windows can't provide it,
    /// the host carries on without one and [`has_backdrop`](Self::has_backdrop)
    /// reports `false`, so the caller paints a solid panel instead.
    /// `on_deactivate` runs (on the UI thread) whenever the panel loses focus, and
    /// `on_win_tap` when the Windows key is tapped while the panel has the keyboard.
    pub fn attach(
        content: &impl HasWindowHandle,
        geometry: PanelGeometry,
        scale: f32,
        live_backdrop: bool,
        on_deactivate: impl Fn() + 'static,
        on_win_tap: impl Fn() + 'static,
    ) -> Result<Self, PlatformError> {
        let handle = content.window_handle().map_err(|_| PlatformError::NoWindow)?;
        let RawWindowHandle::Win32(raw) = handle.as_raw() else {
            return Err(PlatformError::NoWindow);
        };
        let content = HWND(raw.hwnd.get() as *mut _);
        window::style_content(content);
        let backdrop = if live_backdrop { Backdrop::create(content, geometry, scale).ok() } else { None };
        let subclass = ContentSubclass::install(content, Box::new(on_deactivate), Box::new(on_win_tap));
        Ok(Self { content, geometry, scale, backdrop, _subclass: subclass })
    }

    pub fn has_backdrop(&self) -> bool {
        self.backdrop.is_some()
    }

    /// Places both windows on the primary monitor.
    pub fn place_on_primary(&self) {
        let width = ((self.geometry.width + 2.0 * self.geometry.margin) * self.scale).round() as i32;
        let margin = (self.geometry.margin * self.scale).round() as i32;
        let (x, y) = window::primary_origin(width, margin, self.geometry.top_fraction);
        let rect = window::move_to(self.content, x, y);
        if let Some(backdrop) = &self.backdrop {
            backdrop.set_bounds(rect);
        }
    }

    /// Shows or hides the backdrop window. Show it before the content window
    /// and hide it after, so the content never appears without its surface.
    pub fn set_backdrop_visible(&self, visible: bool) {
        if let Some(backdrop) = &self.backdrop {
            backdrop.set_visible(visible);
        }
    }

    /// Shows both windows (backdrop first) and gives the panel keyboard focus.
    /// Returns `false` if Windows refused the focus.
    ///
    /// Beeline shows and hides the windows itself instead of through Slint: the
    /// windowing library would re-apply its own window styles on every show and
    /// undo [`window::style_content`] (for example, a taskbar button would appear).
    pub fn show(&self) -> bool {
        self.set_backdrop_visible(true);
        window::set_visible(self.content, true);
        window::activate(self.content)
    }

    /// Hides both windows (content first).
    pub fn hide(&self) {
        window::set_visible(self.content, false);
        self.set_backdrop_visible(false);
    }

    /// Gives the panel keyboard focus. Returns `false` if Windows refused.
    pub fn activate(&self) -> bool {
        window::activate(self.content)
    }

    /// Fades the backdrop in or out; the caller animates the content the same way.
    pub fn animate_visibility(&self, visible: bool, motion: Motion) {
        if let Some(backdrop) = &self.backdrop {
            let _ = backdrop.animate_visibility(visible, motion);
        }
    }

    /// Puts `text` on the clipboard. Returns `false` if another app held it.
    pub fn copy_text(&self, text: &str) -> bool {
        crate::clipboard::set_text(self.content, text)
    }

    /// While the closed panel finishes its last frame: clicks go to the windows
    /// underneath (a 1 px corner in the transparent margin stays ours, so Windows
    /// still delivers the paint).
    pub fn set_click_through(&self) {
        window::set_region(self.content, 1, 1);
        if let Some(backdrop) = &self.backdrop {
            window::set_region(backdrop.hwnd(), 1, 1);
        }
    }

    /// Display scale the windows were set up for.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Clicks below a panel of `height` logical px (and its shadow margin) go to the
    /// windows underneath instead of closing Beeline. Call it before the panel grows
    /// and after it has shrunk.
    pub fn set_hit_height(&self, height: f32) {
        let width = ((self.geometry.width + 2.0 * self.geometry.margin) * self.scale).round() as i32;
        let height = ((height + 2.0 * self.geometry.margin) * self.scale).round() as i32;
        window::set_region(self.content, width, height);
        if let Some(backdrop) = &self.backdrop {
            window::set_region(backdrop.hwnd(), width, height);
        }
    }

    /// Resizes the backdrop to a panel `height` (logical px).
    pub fn animate_height(&self, height: f32, motion: Motion) {
        if let Some(backdrop) = &self.backdrop {
            let _ = backdrop.animate_height(height, motion);
        }
    }
}

/// Whether the UI window already has its Win32 handle.
pub fn window_available(content: &impl HasWindowHandle) -> bool {
    matches!(content.window_handle().map(|handle| handle.as_raw()), Ok(RawWindowHandle::Win32(_)))
}
