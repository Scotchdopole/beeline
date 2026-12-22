//! Regional number format chosen in Windows (Settings › Time & language › Language & region).

use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SDECIMAL, LOCALE_SGROUPING, LOCALE_SSHORTTIME, LOCALE_STHOUSAND};
use windows_core::PCWSTR;

/// How the user writes numbers, as Windows reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberSeparators {
    /// Decimal point, e.g. "," in Czech.
    pub decimal: String,
    /// Thousands separator, e.g. a no-break space in Czech.
    pub group: String,
    /// Digit grouping as Windows writes it, e.g. "3;0".
    pub grouping: String,
}

/// Reads the current user's number format. Anything Windows can't report falls
/// back to "." / "," / "3;0".
pub fn number_separators() -> NumberSeparators {
    NumberSeparators {
        decimal: locale_text(LOCALE_SDECIMAL).unwrap_or_else(|| ".".into()),
        group: locale_text(LOCALE_STHOUSAND).unwrap_or_else(|| ",".into()),
        grouping: locale_text(LOCALE_SGROUPING).unwrap_or_else(|| "3;0".into()),
    }
}

/// Whether times are written as `3:00 PM` rather than `15:00`.
pub fn twelve_hour_clock() -> bool {
    locale_text(LOCALE_SSHORTTIME).is_some_and(|pattern| pattern.contains('h'))
}

fn locale_text(kind: u32) -> Option<String> {
    // Windows limits these values to a few characters; 16 is plenty.
    let mut buffer = [0u16; 16];
    // SAFETY: a null locale name means the user's default locale; Windows writes
    // at most `buffer.len()` UTF-16 units, including the terminating 0.
    let written = unsafe { GetLocaleInfoEx(PCWSTR::null(), kind, Some(&mut buffer)) };
    let len = usize::try_from(written).ok()?.checked_sub(1)?;
    String::from_utf16(buffer.get(..len)?).ok()
}
