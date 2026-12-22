//! Conversions of units, time zones and number systems in the search field. They
//! show the same row as currencies (`currency.rs`), and Enter and Swap work the same.

use std::time::Duration;

use beeline_convert::{Clock, Conversion, convert, zone_keys};
use beeline_platform::TimeZones;

use crate::{App, now, on_ui};

impl App {
    /// The conversion `query` asks for, if it is one.
    pub(crate) fn conversion(&self, query: &str) -> Option<Conversion> {
        let zones = self.time_zones.borrow();
        let offset = |key: Option<&str>, utc: i64| zones.as_ref()?.offset(key, utc);
        let clock = Clock { now: now_minutes(Duration::ZERO), twelve_hour: self.twelve_hour, offset: &offset };
        convert(query, &self.number_format, zones.is_some().then_some(&clock))
    }

    /// Reads the time zone rules again, in the background. Done whenever the panel
    /// opens: the PC may have moved to another zone or into another year.
    pub(crate) fn refresh_time_zones(&self) {
        let _ = std::thread::Builder::new().name("beeline-time-zones".into()).spawn(|| {
            let keys: Vec<&str> = zone_keys().collect();
            if let Some(zones) = TimeZones::read(&keys, now_minutes(Duration::ZERO)) {
                on_ui(move |app| *app.time_zones.borrow_mut() = Some(zones));
            }
        });
    }
}

/// The moment `later` from now in minutes since 1970, UTC.
pub fn now_minutes(later: Duration) -> i64 {
    i64::try_from((now() + later.as_secs()) / 60).unwrap_or(0)
}
