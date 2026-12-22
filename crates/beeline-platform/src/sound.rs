//! The alarm of a finished timer.

use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_NODEFAULT, SND_SYNC};
use windows_core::w;

/// Plays the alarm sound chosen in Windows (Control Panel > Sound) once and waits
/// until it ends: call it from a worker thread.
pub fn play_alarm() {
    // SAFETY: the name of a sound event, a constant; no module handle is involved.
    unsafe {
        let _ = PlaySoundW(w!("Notification.Looping.Alarm"), None, SND_ALIAS | SND_NODEFAULT | SND_SYNC);
    }
}
