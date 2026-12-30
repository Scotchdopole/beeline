//! The speed test: typing `speedtest` measures the ping, the download and the upload under
//! the search field. It stops when something else is typed or the panel closes.

use std::cell::{Cell, RefCell};

use beeline_platform::{SpeedError, SpeedPhase, SpeedProgress, SpeedServer, SpeedTest};
use serde::Deserialize;
use slint::{ModelRc, SharedString};

use crate::ui::SearchPanel;
use crate::{App, layout, on_ui, text};

/// What opens it from the search results and starts it.
pub const QUERY: &str = "speedtest";
/// Of the server's name; longer ones are cut.
const NAME_LENGTH: usize = 60;

#[derive(Default)]
pub struct SpeedState {
    /// Only while it measures.
    test: RefCell<Option<SpeedTest>>,
    /// Counts the tests: reports of an earlier one no longer matter.
    run: Cell<u64>,
}

fn is_query(query: &str) -> bool {
    let query = query.trim();
    query.eq_ignore_ascii_case(QUERY) || query.eq_ignore_ascii_case("speed test")
}

/// One entry of LibreSpeed's list.
#[derive(Deserialize)]
struct Entry {
    name: String,
    server: String,
    #[serde(rename = "dlURL")]
    download: String,
    #[serde(rename = "ulURL")]
    upload: String,
}

/// The servers of LibreSpeed's list. Entries that can't be reached over HTTPS on its usual
/// port are left out, and so is everything that isn't an entry or has an unusual address.
fn read_list(list: &[u8]) -> Vec<SpeedServer> {
    let entries: Vec<serde_json::Value> = serde_json::from_slice(list).unwrap_or_default();
    entries.into_iter().filter_map(|entry| server(serde_json::from_value(entry).ok()?)).collect()
}

fn server(entry: Entry) -> Option<SpeedServer> {
    // "//host/path" stands for either protocol.
    let address = entry.server.strip_prefix("https:").unwrap_or(&entry.server).strip_prefix("//")?;
    let (host, folder) = address.split_once('/').unwrap_or((address, ""));
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
    // A name with a dot, not an IP address: those and "localhost" may be in the user's own network.
    let (_, ending) = host.rsplit_once('.')?;
    if !host.chars().all(plain) || !ending.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let plain_path = |path: &str| path.chars().all(|c| plain(c) || matches!(c, '/' | '_' | '~'));
    let named = |file: &str| !file.trim_matches('/').is_empty() && plain_path(file);
    if !plain_path(folder) || !named(&entry.download) || !named(&entry.upload) {
        return None;
    }
    let folder = folder.trim_matches('/');
    let path = |file: &str| {
        let slash = if folder.is_empty() { "" } else { "/" };
        format!("/{folder}{slash}{}", file.trim_start_matches('/'))
    };
    let name = entry.name.chars().filter(|c| !c.is_control()).take(NAME_LENGTH).collect();
    Some(SpeedServer { name, host: host.into(), download: path(&entry.download), upload: path(&entry.upload) })
}

/// Three digits are enough: `3.94`, `48.2`, `487`.
fn number(value: f64, decimal: &str) -> String {
    let places = if value < 9.995 { 2 } else if value < 99.95 { 1 } else { 0 };
    format!("{value:.places$}").replace('.', decimal)
}

fn ping_number(ms: f64, decimal: &str) -> String {
    let places = usize::from(ms < 9.95);
    format!("{ms:.places$}").replace('.', decimal)
}

impl App {
    /// Starts the test, or keeps showing it. `false` (with the test stopped) when `query`
    /// doesn't ask for it, so the search goes on.
    pub(crate) fn answer_speed(&self, ui: &SearchPanel, query: &str, duration_ms: u32, exit: bool) -> bool {
        if !is_query(query) {
            self.reset_speed(ui);
            return false;
        }
        if !ui.get_speed_open() {
            self.reset_conversion(ui);
            self.reset_timer_rows();
            self.calc.borrow_mut().answer = None;
            self.results.borrow_mut().clear();
            ui.set_answer(SharedString::new());
            ui.set_results(ModelRc::default());
            ui.set_selected(0);
            ui.set_message(SharedString::new());
            ui.set_notice_offline(false);
            ui.set_notice_title(SharedString::new());
            ui.set_notice_detail(SharedString::new());
            ui.set_speed_open(true);
            self.start_speed(ui);
        }
        self.set_height(layout::speed_height(), duration_ms, exit);
        true
    }

    fn start_speed(&self, ui: &SearchPanel) {
        let run = self.speed.run.get() + 1;
        self.speed.run.set(run);
        ui.set_hint(SharedString::new());
        ui.set_speed_ping(SharedString::new());
        ui.set_speed_download(SharedString::new());
        ui.set_speed_upload(SharedString::new());
        ui.set_speed_note(SharedString::new());
        ui.set_speed_part(0.0);
        ui.set_speed_phase(0);
        self.log("speed test started");
        let test = SpeedTest::start(read_list, move |report| on_ui(move |app| app.show_speed(run, report)));
        let started = test.is_some();
        *self.speed.test.borrow_mut() = test;
        if !started {
            self.end_speed(ui, text::SPEED_UNREACHABLE);
        }
    }

    fn show_speed(&self, run: u64, report: Result<SpeedProgress, SpeedError>) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.speed.run.get() != run || !ui.get_speed_open() {
            return;
        }
        let progress = match report {
            Ok(progress) => progress,
            Err(SpeedError::Busy) => return self.end_speed(&ui, text::SPEED_BUSY),
            Err(SpeedError::Unreachable) => return self.end_speed(&ui, text::SPEED_UNREACHABLE),
        };
        let decimal = self.number_format.input_decimal().to_string();
        let shown = |value: Option<f64>| value.map(|value| number(value, &decimal)).unwrap_or_default();
        ui.set_speed_ping(progress.ping_ms.map(|ms| ping_number(ms, &decimal)).unwrap_or_default().into());
        ui.set_speed_download(shown(progress.download).into());
        ui.set_speed_upload(shown(progress.upload).into());
        ui.set_speed_part(progress.part);
        ui.set_speed_phase(match progress.phase {
            SpeedPhase::Ping => 0,
            SpeedPhase::Download => 1,
            SpeedPhase::Upload => 2,
            SpeedPhase::Done => 3,
        });
        if progress.phase == SpeedPhase::Done {
            self.end_speed(&ui, &text::speed_done(&progress.server, progress.bytes));
        }
    }

    /// Finished or failed: `note` says which, and Enter tests again.
    fn end_speed(&self, ui: &SearchPanel, note: &str) {
        self.speed.test.borrow_mut().take();
        ui.set_speed_phase(3);
        ui.set_speed_note(note.into());
        ui.set_hint(text::SPEED_AGAIN.into());
        self.log("speed test ended");
    }

    /// Enter: tests again once it is over. `false` if no test shows.
    pub(crate) fn repeat_speed(&self) -> bool {
        let Some(ui) = self.ui.upgrade() else { return false };
        if !ui.get_speed_open() {
            return false;
        }
        if self.speed.test.borrow().is_none() {
            self.start_speed(&ui);
        }
        true
    }

    /// Stops measuring; what it found stays (the panel fades out). Reports still on their
    /// way no longer count.
    pub(crate) fn stop_speed(&self) {
        self.speed.run.set(self.speed.run.get() + 1);
        self.speed.test.borrow_mut().take();
    }

    pub(crate) fn reset_speed(&self, ui: &SearchPanel) {
        self.stop_speed();
        if ui.get_speed_open() {
            ui.set_speed_open(false);
            ui.set_hint(SharedString::new());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_whole_word_starts_it() {
        for query in ["speedtest", "Speed Test", " speedtest "] {
            assert!(is_query(query), "{query}");
        }
        for query in ["", "speed", "speedtes", "speedtests", "test"] {
            assert!(!is_query(query), "{query}");
        }
    }

    #[test]
    fn the_list_of_servers_is_read() {
        let list = br#"[
            {"name":"Prague (A)","server":"https:\/\/a.example\/backend","id":51,"dlURL":"garbage.php","ulURL":"empty.php"},
            {"name":"Rome (B)","server":"//b.example/","dlURL":"backend/garbage.php","ulURL":"backend/empty.php"},
            {"name":"Not encrypted","server":"http://c.example","dlURL":"x","ulURL":"y"},
            {"name":"Other port","server":"https://d.example:8443","dlURL":"x","ulURL":"y"},
            {"name":"Incomplete"}, 7
        ]"#;
        let servers = read_list(list);
        assert_eq!(servers.len(), 2);
        assert_eq!((servers[0].host.as_str(), servers[0].download.as_str()), ("a.example", "/backend/garbage.php"));
        assert_eq!((servers[1].name.as_str(), servers[1].upload.as_str()), ("Rome (B)", "/backend/empty.php"));
        assert!(read_list(b"<html>").is_empty());
    }

    #[test]
    fn unusual_servers_are_left_out() {
        let read = |server: &str, download: &str| {
            let entry = serde_json::json!([{"name": "A\n(B)", "server": server, "dlURL": download, "ulURL": "empty.php"}]);
            read_list(entry.to_string().as_bytes())
        };
        assert_eq!(read("https://a.example/", "garbage.php")[0].name, "A(B)");
        for server in ["https://localhost/", "https://127.0.0.1/", "https://[::1]/", "https://a@b.example/", "https://a.example/x?y/", "https://a.example./"] {
            assert!(read(server, "garbage.php").is_empty(), "{server}");
        }
        for download in ["", "/", "garbage.php?a=b", "a b", "a#b", "a\0b"] {
            assert!(read("https://a.example/", download).is_empty(), "{download:?}");
        }
    }

    #[test]
    fn three_digits_are_shown() {
        assert_eq!(number(3.941, "."), "3.94");
        assert_eq!(number(9.996, "."), "10.0");
        assert_eq!(number(48.16, ","), "48,2");
        assert_eq!(number(99.97, "."), "100");
        assert_eq!(number(487.2, "."), "487");
        assert_eq!(ping_number(3.94, ","), "3,9");
        assert_eq!(ping_number(9.96, "."), "10");
    }
}
