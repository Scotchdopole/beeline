//! Windows' time zones: how far each is ahead of UTC, daylight saving time included.

use std::collections::HashMap;

use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation, FileTimeToSystemTime, GetDynamicTimeZoneInformation,
    GetTimeZoneInformationForYear, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime, TIME_ZONE_ID_INVALID,
    TIME_ZONE_INFORMATION,
};

/// Minutes from 1601 (where Windows' file time starts) to 1970.
const EPOCH_1601: i64 = 11_644_473_600 / 60;
/// File time counts in 100 ns.
const TICKS_PER_MINUTE: i64 = 60 * 10_000_000;

/// This year's rules of the zones asked for and of this PC, in memory.
#[derive(Clone)]
pub struct TimeZones {
    here: TIME_ZONE_INFORMATION,
    zones: HashMap<String, TIME_ZONE_INFORMATION>,
}

impl TimeZones {
    /// Reads the rules from Windows (the registry, a few milliseconds): call it from
    /// a worker thread. `keys` are Windows' own names ("Tokyo Standard Time"), `now`
    /// is in minutes since 1970, UTC.
    pub fn read(keys: &[&str], now: i64) -> Option<Self> {
        let year = system_time(now)?.wYear;
        let mut here = DYNAMIC_TIME_ZONE_INFORMATION::default();
        // SAFETY: the pointer is to a local structure of the right type.
        if unsafe { GetDynamicTimeZoneInformation(&mut here) } == TIME_ZONE_ID_INVALID {
            return None;
        }
        let here = rules(&here, year)?;
        let mut zones = HashMap::new();
        for index in 0.. {
            let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
            // SAFETY: as above; an index past the end returns an error code.
            if unsafe { EnumDynamicTimeZoneInformation(index, &mut zone) } != ERROR_SUCCESS.0 {
                break;
            }
            let end = zone.TimeZoneKeyName.iter().position(|&c| c == 0).unwrap_or(zone.TimeZoneKeyName.len());
            let key = String::from_utf16_lossy(&zone.TimeZoneKeyName[..end]);
            if keys.contains(&key.as_str())
                && let Some(rules) = rules(&zone, year)
            {
                zones.insert(key, rules);
            }
        }
        Some(Self { here, zones })
    }

    /// Minutes ahead of UTC at `utc` (minutes since 1970): of the zone with this
    /// Windows name, or of this PC for `None`.
    pub fn offset(&self, key: Option<&str>, utc: i64) -> Option<i64> {
        let rules = match key {
            Some(key) => self.zones.get(key)?,
            None => &self.here,
        };
        let universal = system_time(utc)?;
        let mut local = SYSTEMTIME::default();
        // SAFETY: all three pointers are to live structures of the right types.
        unsafe { SystemTimeToTzSpecificLocalTime(Some(rules), &universal, &mut local) }.ok()?;
        Some(minutes(&local)? - utc)
    }
}

fn rules(zone: &DYNAMIC_TIME_ZONE_INFORMATION, year: u16) -> Option<TIME_ZONE_INFORMATION> {
    let mut rules = TIME_ZONE_INFORMATION::default();
    // SAFETY: both pointers are to live structures of the right types.
    unsafe { GetTimeZoneInformationForYear(year, Some(zone), &mut rules) }.ok()?;
    Some(rules)
}

/// Minutes since 1970 as a date and time.
fn system_time(minutes: i64) -> Option<SYSTEMTIME> {
    let ticks = u64::try_from(minutes.checked_add(EPOCH_1601)?.checked_mul(TICKS_PER_MINUTE)?).ok()?;
    let file_time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut time = SYSTEMTIME::default();
    // SAFETY: both pointers are to live structures of the right types.
    unsafe { FileTimeToSystemTime(&file_time, &mut time) }.ok()?;
    Some(time)
}

/// A date and time as minutes since 1970.
fn minutes(time: &SYSTEMTIME) -> Option<i64> {
    let mut file_time = FILETIME::default();
    // SAFETY: both pointers are to live structures of the right types.
    unsafe { SystemTimeToFileTime(time, &mut file_time) }.ok()?;
    let ticks = (i64::from(file_time.dwHighDateTime) << 32) | i64::from(file_time.dwLowDateTime);
    Some(ticks / TICKS_PER_MINUTE - EPOCH_1601)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_follow_daylight_saving_time() {
        // 15 January and 15 July 2026, 12:00 UTC.
        let (january, july) = (29_474_640, 29_735_280);
        let zones = TimeZones::read(&["Tokyo Standard Time", "Central Europe Standard Time", "No such zone"], january);
        let Some(zones) = zones else { panic!("Windows gave no time zones") };
        assert_eq!(zones.offset(Some("Tokyo Standard Time"), january), Some(540));
        assert_eq!(zones.offset(Some("Tokyo Standard Time"), july), Some(540));
        assert_eq!(zones.offset(Some("Central Europe Standard Time"), january), Some(60));
        assert_eq!(zones.offset(Some("Central Europe Standard Time"), july), Some(120));
        assert_eq!(zones.offset(Some("No such zone"), january), None);
        assert!(zones.offset(None, january).is_some());
    }
}
