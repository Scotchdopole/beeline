//! All Windows interop for Beeline. This is the only crate that contains
//! `unsafe` code; every `unsafe` block states why it is sound.

mod backdrop;
mod panel;
mod system;
mod window;

pub use panel::{Motion, PanelGeometry, PanelHost, window_available};
pub use system::{SystemPreferences, system_preferences};

/// Errors from the platform layer.
#[derive(Debug)]
pub enum PlatformError {
    /// The UI window has no Win32 handle (not created yet, or not a Win32 window).
    NoWindow,
}

impl std::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoWindow => f.write_str("the window isn't available"),
        }
    }
}

impl std::error::Error for PlatformError {}
