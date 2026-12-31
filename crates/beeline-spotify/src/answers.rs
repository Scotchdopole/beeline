//! Reading Spotify Web API JSON answers and turning HTTP errors into `Trouble`.

use serde_json::Value;

/// Maximum number of playlists returned by `read_playlists`.
const MAX_PLAYLISTS: usize = 50;
/// Maximum number of upcoming items returned by `read_queue`.
const MAX_QUEUE_NEXT: usize = 3;
/// Preferred minimum cover width in pixels.
const PREFERRED_COVER_WIDTH: u64 = 200;
/// Default and upper bound for `Trouble::Busy` wait time in seconds.
const DEFAULT_BUSY_SECONDS: u32 = 5;
const MAX_BUSY_SECONDS: u32 = 3600;

/// A playable track or podcast episode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    pub uri: String,
    pub title: String,
    /// All artists, `", "` between.
    pub artist: String,
    /// Album URI.
    pub album: Option<String>,
    pub seconds: u64,
    pub cover: Option<Picture>,
}

/// A Spotify playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playlist {
    pub uri: String,
    pub name: String,
    pub songs: Option<u64>,
    pub cover: Option<Picture>,
}

/// Where a cover can be downloaded over HTTPS, split for the request.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Picture {
    pub host: String,
    pub path: String,
}

/// Search hits for songs and playlists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub songs: Vec<Song>,
    pub playlists: Vec<Playlist>,
}

/// Currently playing item and up to 3 upcoming items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Queue {
    pub playing: Option<Song>,
    pub next: Vec<Song>,
}

/// Why something failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Offline,
    /// Connect again.
    SignedOut,
    NoPremium,
    NoDevice,
    /// Too many requests: wait this many seconds.
    Busy(u32),
    /// The app's quota is used up.
    Quota,
    Refused,
}

/// Reads the answer of `/v1/search`.
pub fn read_found(json: &[u8]) -> Option<Found> {
    let Value::Object(root) = serde_json::from_slice(json).ok()? else {
        return None;
    };
    let songs = root
        .get("tracks")
        .and_then(|v| v.get("items"))
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(parse_song).collect())
        .unwrap_or_default();
    let playlists = root
        .get("playlists")
        .and_then(|v| v.get("items"))
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(parse_playlist).collect())
        .unwrap_or_default();
    Some(Found { songs, playlists })
}

/// Reads the answer of `/v1/me/playlists` (at most 50 playlists).
pub fn read_playlists(json: &[u8]) -> Option<Vec<Playlist>> {
    let Value::Object(root) = serde_json::from_slice(json).ok()? else {
        return None;
    };
    let items = root.get("items")?.as_array()?;
    Some(items.iter().filter_map(parse_playlist).take(MAX_PLAYLISTS).collect())
}

/// The playlist something was played from, if it was one.
fn playlist_of(played: &Value) -> Option<String> {
    let uri = played.get("context")?.get("uri")?.as_str()?;
    // An older form names the owner first: "spotify:user:…:playlist:…".
    let (_, id) = uri.rsplit_once("playlist:")?;
    Some(format!("spotify:playlist:{id}")).filter(|uri| valid_uri(uri, "playlist"))
}

/// Reads the answer of `/v1/me/player`: the URI of the playlist that plays now.
pub fn read_context(json: &[u8]) -> Option<String> {
    playlist_of(&serde_json::from_slice(json).ok()?)
}

/// Reads the answer of `/v1/me/player/recently-played`: the URIs of the playlists, the last one
/// played first.
pub fn read_recent(json: &[u8]) -> Vec<String> {
    let root: Value = serde_json::from_slice(json).unwrap_or_default();
    let mut playlists = Vec::new();
    for uri in root.get("items").and_then(Value::as_array).into_iter().flatten().filter_map(playlist_of) {
        if !playlists.contains(&uri) {
            playlists.push(uri);
        }
    }
    playlists
}

/// Reads the answer of `/v1/me/player/queue` (`next` holds at most the first 3).
pub fn read_queue(json: &[u8]) -> Option<Queue> {
    let Value::Object(root) = serde_json::from_slice(json).ok()? else {
        return None;
    };
    let playing = root.get("currently_playing").and_then(parse_song);
    let next = root
        .get("queue")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(parse_song).take(MAX_QUEUE_NEXT).collect())
        .unwrap_or_default();
    Some(Queue { playing, next })
}

/// Reads the answer of `/v1/me/library/contains`: a JSON array of bools, taking the first one.
pub fn read_saved(json: &[u8]) -> Option<bool> {
    let Value::Array(items) = serde_json::from_slice(json).ok()? else {
        return None;
    };
    items.first()?.as_bool()
}

/// The best device to play on. An active, unrestricted one first (then return it), else the
/// `"Computer"` named `this_pc` (ASCII case ignored), else any unrestricted Computer, else any
/// unrestricted one. Restricted devices and those without id never.
pub fn choose_device(json: &[u8], this_pc: &str) -> Option<String> {
    let Value::Object(root) = serde_json::from_slice(json).ok()? else {
        return None;
    };
    let devices = root.get("devices")?.as_array()?;

    let mut this_computer: Option<&str> = None;
    let mut any_computer: Option<&str> = None;
    let mut any_device: Option<&str> = None;

    for device in devices {
        let Some(obj) = device.as_object() else {
            continue;
        };
        if obj.get("is_restricted").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(id) = obj.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()) else {
            continue;
        };
        if obj.get("is_active").and_then(Value::as_bool) == Some(true) {
            return Some(id.to_owned());
        }
        let is_computer = obj
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|kind| kind.eq_ignore_ascii_case("Computer"));
        if is_computer {
            let name = obj.get("name").and_then(Value::as_str).unwrap_or("");
            if this_computer.is_none() && !this_pc.is_empty() && name.eq_ignore_ascii_case(this_pc) {
                this_computer = Some(id);
            }
            if any_computer.is_none() {
                any_computer = Some(id);
            }
        }
        if any_device.is_none() {
            any_device = Some(id);
        }
    }

    this_computer.or(any_computer).or(any_device).map(str::to_owned)
}

/// For answers of the API with a status that isn't 2xx. Body:
/// `{"error":{"status":..,"message":"..","reason":".."}}`, maybe empty or not JSON.
pub fn trouble(status: u16, retry_after: Option<u32>, body: &[u8]) -> Trouble {
    let (reason, message) = parse_error(body);
    match status {
        401 => Trouble::SignedOut,
        403 => {
            let premium = reason.as_deref() == Some("PREMIUM_REQUIRED")
                || message.as_deref().is_some_and(|m| m.to_ascii_lowercase().contains("premium"));
            if premium { Trouble::NoPremium } else { Trouble::Refused }
        }
        404 => {
            let no_device = reason.as_deref() == Some("NO_ACTIVE_DEVICE")
                || message.as_deref().is_some_and(|m| m.to_ascii_lowercase().contains("device"));
            if no_device { Trouble::NoDevice } else { Trouble::Refused }
        }
        429 => {
            if reason.as_deref() == Some("QUOTA_EXCEEDED") {
                Trouble::Quota
            } else {
                Trouble::Busy(retry_after.unwrap_or(DEFAULT_BUSY_SECONDS).min(MAX_BUSY_SECONDS))
            }
        }
        _ => Trouble::Refused,
    }
}

fn parse_error(body: &[u8]) -> (Option<String>, Option<String>) {
    let Ok(Value::Object(root)) = serde_json::from_slice::<Value>(body) else {
        return (None, None);
    };
    let Some(Value::Object(error)) = root.get("error") else {
        return (None, None);
    };
    let reason = error.get("reason").and_then(Value::as_str).map(str::to_owned);
    let message = error.get("message").and_then(Value::as_str).map(str::to_owned);
    (reason, message)
}

fn parse_song(value: &Value) -> Option<Song> {
    let obj = value.as_object()?;
    if obj.get("is_local").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let kind = obj.get("type").and_then(Value::as_str);
    let uri = obj.get("uri").and_then(Value::as_str)?;
    let title = clean_text(obj.get("name").and_then(Value::as_str)?);
    let seconds = obj.get("duration_ms").and_then(Value::as_u64).unwrap_or(0) / 1000;

    match kind {
        Some("episode") => {
            if !valid_uri(uri, "episode") {
                return None;
            }
            let artist = obj
                .get("show")
                .and_then(|s| s.get("name"))
                .and_then(Value::as_str)
                .map(clean_text)
                .unwrap_or_default();
            let cover = choose_picture(obj.get("images"));
            Some(Song { uri: uri.to_owned(), title, artist, album: None, seconds, cover })
        }
        Some("track") | None => {
            if !valid_uri(uri, "track") {
                return None;
            }
            let artist = join_artists(obj.get("artists"));
            let album_obj = obj.get("album");
            let album = album_obj
                .and_then(|a| a.get("uri"))
                .and_then(Value::as_str)
                .filter(|u| valid_uri(u, "album"))
                .map(str::to_owned);
            let cover = choose_picture(album_obj.and_then(|a| a.get("images")));
            Some(Song { uri: uri.to_owned(), title, artist, album, seconds, cover })
        }
        Some(_) => None,
    }
}

fn parse_playlist(value: &Value) -> Option<Playlist> {
    let obj = value.as_object()?;
    let uri = obj.get("uri").and_then(Value::as_str)?;
    if !valid_uri(uri, "playlist") {
        return None;
    }
    let name = clean_text(obj.get("name").and_then(Value::as_str)?);
    let songs = obj
        .get("items")
        .and_then(|v| v.get("total"))
        .and_then(Value::as_u64)
        .or_else(|| obj.get("tracks").and_then(|v| v.get("total")).and_then(Value::as_u64));
    let cover = choose_picture(obj.get("images"));
    Some(Playlist { uri: uri.to_owned(), name, songs, cover })
}

fn join_artists(artists: Option<&Value>) -> String {
    let Some(items) = artists.and_then(Value::as_array) else {
        return String::new();
    };
    let mut names = Vec::with_capacity(items.len());
    for item in items {
        if let Some(name) = item.get("name").and_then(Value::as_str) {
            let cleaned = clean_text(name);
            if !cleaned.is_empty() {
                names.push(cleaned);
            }
        }
    }
    names.join(", ")
}

fn clean_text(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

fn valid_uri(uri: &str, expected_kind: &str) -> bool {
    let Some(rest) = uri.strip_prefix("spotify:") else {
        return false;
    };
    let Some((kind, id)) = rest.split_once(':') else {
        return false;
    };
    kind == expected_kind && !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn choose_picture(images: Option<&Value>) -> Option<Picture> {
    let items = images?.as_array()?;
    let mut first: Option<Picture> = None;
    let mut best: Option<(u64, Picture)> = None;
    for item in items {
        let Some(url) = item.get("url").and_then(Value::as_str) else {
            continue;
        };
        let Some(pic) = parse_picture(url) else {
            continue;
        };
        if first.is_none() {
            first = Some(pic.clone());
        }
        if let Some(width) = item.get("width").and_then(Value::as_u64)
            && width >= PREFERRED_COVER_WIDTH
            && best.as_ref().is_none_or(|(best_width, _)| width < *best_width)
        {
            best = Some((width, pic));
        }
    }
    best.map(|(_, pic)| pic).or(first)
}

/// Accepts only `https://` addresses without port, userinfo or fragment, on `scdn.co` /
/// `spotifycdn.com` (or their subdomains), with printable ASCII path without spaces.
fn parse_picture(url: &str) -> Option<Picture> {
    let rest = url.strip_prefix("https://")?;
    if rest.contains('#') || rest.contains('\\') {
        return None;
    }
    let slash = rest.find('/')?;
    let raw_host = &rest[..slash];
    let path = &rest[slash..];
    if !is_valid_host(raw_host) {
        return None;
    }
    let host = raw_host.to_ascii_lowercase();
    if !is_allowed_host(&host) {
        return None;
    }
    if !path.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    Some(Picture { host, path: path.to_owned() })
}

fn is_valid_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    for label in host.split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty() || bytes.len() > 63 {
            return false;
        }
        if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
            return false;
        }
        if !bytes.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-') {
            return false;
        }
    }
    true
}

fn is_allowed_host(host: &str) -> bool {
    host == "scdn.co"
        || host.ends_with(".scdn.co")
        || host == "spotifycdn.com"
        || host.ends_with(".spotifycdn.com")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_which_playlists_were_played() {
        let json = br#"{"items":[
            {"track":{},"context":{"type":"playlist","uri":"spotify:playlist:b"}},
            {"track":{},"context":null},
            {"track":{},"context":{"type":"album","uri":"spotify:album:x"}},
            {"track":{},"context":{"type":"playlist","uri":"spotify:user:me:playlist:a"}},
            {"track":{},"context":{"type":"playlist","uri":"spotify:playlist:b"}}]}"#;
        assert_eq!(read_recent(json), ["spotify:playlist:b", "spotify:playlist:a"]);
        assert_eq!(read_recent(b""), Vec::<String>::new());
        assert_eq!(read_context(br#"{"context":{"uri":"spotify:playlist:a"}}"#).as_deref(), Some("spotify:playlist:a"));
        assert_eq!(read_context(br#"{"context":null}"#), None);
        assert_eq!(read_context(b""), None, "nothing plays");
    }

    #[test]
    fn reads_search_skipping_nulls_local_files_and_stripping_controls() {
        let json = br#"{
            "tracks": {
                "items": [
                    null,
                    {
                        "type": "track",
                        "uri": "spotify:local:Artist:Album:Song:120",
                        "is_local": true,
                        "name": "Local Song"
                    },
                    {
                        "type": "track",
                        "uri": "spotify:track:4iV5W9uYEdYUVa79Axb7Rh",
                        "name": "Song\tWith\r\nControls\u0007",
                        "duration_ms": 215900,
                        "artists": [{"name": "First"}, {"name": "Sec\nond"}],
                        "album": {
                            "uri": "spotify:album:2up3OPMp9Tb4dAKM2erWXQ",
                            "images": [
                                {"url": "https://i.scdn.co/image/large", "width": 640, "height": 640},
                                {"url": "https://i.scdn.co/image/mid", "width": 300, "height": 300},
                                {"url": "https://i.scdn.co/image/small", "width": 64, "height": 64}
                            ]
                        }
                    },
                    {
                        "uri": "spotify:track:Minimal123",
                        "name": "Minimal"
                    }
                ]
            },
            "playlists": {
                "items": [
                    null,
                    {
                        "uri": "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M",
                        "name": "Today's\u001b Hits",
                        "items": {"total": 50},
                        "tracks": {"total": 12},
                        "images": [
                            {"url": "https://image-cdn-ak.spotifycdn.com/image/ab12", "width": null, "height": null}
                        ]
                    },
                    {
                        "uri": "spotify:playlist:OldFormat123",
                        "name": "Legacy",
                        "tracks": {"total": 7},
                        "images": [
                            {"url": "https://mosaic.scdn.co/60/abc", "width": 60, "height": 60}
                        ]
                    },
                    {
                        "uri": "spotify:user:notaplaylist",
                        "name": "Bad URI"
                    }
                ]
            }
        }"#;

        let Some(found) = read_found(json) else {
            panic!("expected Found");
        };
        assert_eq!(
            found.songs,
            vec![
                Song {
                    uri: "spotify:track:4iV5W9uYEdYUVa79Axb7Rh".to_owned(),
                    title: "SongWithControls".to_owned(),
                    artist: "First, Second".to_owned(),
                    album: Some("spotify:album:2up3OPMp9Tb4dAKM2erWXQ".to_owned()),
                    seconds: 215,
                    cover: Some(Picture {
                        host: "i.scdn.co".to_owned(),
                        path: "/image/mid".to_owned(),
                    }),
                },
                Song {
                    uri: "spotify:track:Minimal123".to_owned(),
                    title: "Minimal".to_owned(),
                    artist: String::new(),
                    album: None,
                    seconds: 0,
                    cover: None,
                },
            ]
        );
        assert_eq!(
            found.playlists,
            vec![
                Playlist {
                    uri: "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M".to_owned(),
                    name: "Today's Hits".to_owned(),
                    songs: Some(50),
                    cover: Some(Picture {
                        host: "image-cdn-ak.spotifycdn.com".to_owned(),
                        path: "/image/ab12".to_owned(),
                    }),
                },
                Playlist {
                    uri: "spotify:playlist:OldFormat123".to_owned(),
                    name: "Legacy".to_owned(),
                    songs: Some(7),
                    cover: Some(Picture {
                        host: "mosaic.scdn.co".to_owned(),
                        path: "/60/abc".to_owned(),
                    }),
                },
            ]
        );
        assert_eq!(read_found(b"not json"), None);
        assert_eq!(read_found(b"[]"), None);
    }

    #[test]
    fn reads_playlists_capped_at_50_and_handles_nulls() {
        let mut items = vec![Value::Null];
        for i in 0..55 {
            items.push(serde_json::json!({
                "uri": format!("spotify:playlist:PL{i}"),
                "name": format!("List {i}"),
            }));
        }
        let body = serde_json::json!({ "items": items }).to_string();
        let Some(list) = read_playlists(body.as_bytes()) else {
            panic!("expected playlists");
        };
        assert_eq!(list.len(), 50);
        assert_eq!(list[0].uri, "spotify:playlist:PL0");
        assert_eq!(list[0].songs, None);
        assert_eq!(list[49].uri, "spotify:playlist:PL49");
        assert_eq!(read_playlists(b"{}"), None);
    }

    #[test]
    fn reads_queue_with_episodes_local_files_and_limit_3() {
        let json = br#"{
            "currently_playing": {
                "type": "episode",
                "uri": "spotify:episode:0zLhl3WsOCQHbe1BPTiHgr",
                "name": "Episode One\n",
                "duration_ms": 1686230,
                "show": {"name": "Tech Show"},
                "images": [
                    {"url": "https://i.scdn.co/image/ep640", "width": 640, "height": 640},
                    {"url": "https://i.scdn.co/image/ep200", "width": 200, "height": 200}
                ]
            },
            "queue": [
                null,
                {"type": "track", "uri": "spotify:local:a:b:c:1", "name": "Local"},
                {"type": "track", "uri": "spotify:track:T1", "name": "One", "artists": [{"name": "A1"}]},
                {"type": "episode", "uri": "spotify:episode:E2", "name": "Two", "show": {"name": "Pod"}},
                {"type": "track", "uri": "spotify:track:T3", "name": "Three"},
                {"type": "track", "uri": "spotify:track:T4", "name": "Four"}
            ]
        }"#;
        let Some(queue) = read_queue(json) else {
            panic!("expected queue");
        };
        assert_eq!(
            queue.playing,
            Some(Song {
                uri: "spotify:episode:0zLhl3WsOCQHbe1BPTiHgr".to_owned(),
                title: "Episode One".to_owned(),
                artist: "Tech Show".to_owned(),
                album: None,
                seconds: 1686,
                cover: Some(Picture {
                    host: "i.scdn.co".to_owned(),
                    path: "/image/ep200".to_owned(),
                }),
            })
        );
        let uris: Vec<&str> = queue.next.iter().map(|s| s.uri.as_str()).collect();
        assert_eq!(uris, vec!["spotify:track:T1", "spotify:episode:E2", "spotify:track:T3"]);
        assert_eq!(queue.next[1].artist, "Pod");
        assert_eq!(queue.next[1].album, None);

        // Local file as currently_playing becomes None, without failing the queue.
        let local_playing = br#"{
            "currently_playing": {
                "type": "track",
                "uri": "spotify:local:Artist:Album:Title:99",
                "is_local": true,
                "name": "My MP3"
            },
            "queue": []
        }"#;
        assert_eq!(read_queue(local_playing), Some(Queue { playing: None, next: Vec::new() }));

        // Null currently_playing and empty queue.
        assert_eq!(
            read_queue(br#"{"currently_playing":null,"queue":[]}"#),
            Some(Queue { playing: None, next: Vec::new() })
        );
    }

    #[test]
    fn reads_saved_bool_array() {
        assert_eq!(read_saved(b"[true, false]"), Some(true));
        assert_eq!(read_saved(b"[false]"), Some(false));
        assert_eq!(read_saved(b"[]"), None);
        assert_eq!(read_saved(b"[1]"), None);
        assert_eq!(read_saved(b"{}"), None);
    }

    #[test]
    fn rejects_hostile_picture_addresses() {
        for good in [
            ("https://scdn.co/a", "scdn.co", "/a"),
            ("https://i.scdn.co/image/abc123", "i.scdn.co", "/image/abc123"),
            ("https://I.SCDN.CO/image/abc", "i.scdn.co", "/image/abc"),
            ("https://spotifycdn.com/x", "spotifycdn.com", "/x"),
            ("https://image-cdn-fa.spotifycdn.com/image/ab67?x=1", "image-cdn-fa.spotifycdn.com", "/image/ab67?x=1"),
        ] {
            assert_eq!(
                parse_picture(good.0),
                Some(Picture { host: good.1.to_owned(), path: good.2.to_owned() }),
                "{}",
                good.0
            );
        }

        for hostile in [
            "http://i.scdn.co/image/abc",
            "https://user@i.scdn.co/image/abc",
            "https://user:pass@i.scdn.co/image/abc",
            "https://i.scdn.co@evil.com/image/abc",
            "https://i.scdn.co:443/image/abc",
            "https://i.scdn.co:8443/image/abc",
            "https://i.scdn.co/image/abc#frag",
            "https://i.scdn.co#evil.com/image/abc",
            "https://evil-scdn.co/image/abc",
            "https://scdn.co.evil.com/image/abc",
            "https://i.scdn.co.evil.com/image/abc",
            "https://evil-spotifycdn.com/image/abc",
            "https://spotifycdn.com.evil.com/image/abc",
            "https://evil.com/https://i.scdn.co/image/abc",
            "https://.scdn.co/image/abc",
            "https://i.scdn.co./image/abc",
            "https://i..scdn.co/image/abc",
            "https://i.scdn.co?@evil.com/image/abc",
            "https://i.scdn.co\\@evil.com/image/abc",
            "https://i.scdn.co",
            "https://i.scdn.co/image/with space",
            "https://i.scdn.co/image/crlf\r\n",
            "https://i.scdn.co/image/český",
        ] {
            assert_eq!(parse_picture(hostile), None, "{hostile}");
        }
    }

    #[test]
    fn chooses_best_device_by_priority() {
        // Active unrestricted wins over Computer named this_pc.
        let active_wins = br#"{"devices":[
            {"id":"pc","is_active":false,"is_restricted":false,"name":"MY-PC","type":"Computer"},
            {"id":"spk","is_active":true,"is_restricted":false,"name":"Speaker","type":"Speaker"}
        ]}"#;
        assert_eq!(choose_device(active_wins, "my-pc").as_deref(), Some("spk"));

        // Restricted active device and missing-id devices are ignored; this_pc Computer wins (case-insensitive).
        let pc_wins = br#"{"devices":[
            {"id":"bad1","is_active":true,"is_restricted":true,"name":"Locked","type":"Speaker"},
            {"id":null,"is_active":true,"is_restricted":false,"name":"NoId","type":"Computer"},
            {"id":"","is_active":true,"is_restricted":false,"name":"EmptyId","type":"Computer"},
            {"id":"spk","is_active":false,"is_restricted":false,"name":"my-pc","type":"Speaker"},
            {"id":"other_pc","is_active":false,"is_restricted":false,"name":"Other","type":"Computer"},
            {"id":"this_pc","is_active":false,"is_restricted":false,"name":"My-PC","type":"computer"}
        ]}"#;
        assert_eq!(choose_device(pc_wins, "MY-PC").as_deref(), Some("this_pc"));

        // Else any unrestricted Computer over non-Computer.
        let any_pc = br#"{"devices":[
            {"id":"phone","is_active":false,"is_restricted":false,"name":"Phone","type":"Smartphone"},
            {"id":"desk","is_active":false,"is_restricted":false,"name":"Desk","type":"Computer"}
        ]}"#;
        assert_eq!(choose_device(any_pc, "MY-PC").as_deref(), Some("desk"));

        // Else any unrestricted device.
        let fallback = br#"{"devices":[
            {"id":"locked","is_active":false,"is_restricted":true,"name":"A","type":"Computer"},
            {"id":"tv","is_active":false,"is_restricted":false,"name":"TV","type":"TV"}
        ]}"#;
        assert_eq!(choose_device(fallback, "MY-PC").as_deref(), Some("tv"));

        // None when all restricted or empty.
        let none = br#"{"devices":[{"id":"locked","is_active":true,"is_restricted":true,"name":"A","type":"Computer"}]}"#;
        assert_eq!(choose_device(none, "MY-PC"), None);
        assert_eq!(choose_device(br#"{"devices":[]}"#, "MY-PC"), None);
    }

    #[test]
    fn maps_every_trouble_variant() {
        // Offline is part of Trouble even though trouble() classifies HTTP answers.
        assert_ne!(Trouble::Offline, Trouble::Refused);

        assert_eq!(trouble(401, None, b""), Trouble::SignedOut);

        assert_eq!(
            trouble(403, None, br#"{"error":{"status":403,"reason":"PREMIUM_REQUIRED","message":"forbidden"}}"#),
            Trouble::NoPremium
        );
        assert_eq!(
            trouble(403, None, br#"{"error":{"status":403,"message":"Player command failed: Premium required"}}"#),
            Trouble::NoPremium
        );
        assert_eq!(
            trouble(403, None, br#"{"error":{"status":403,"message":"Bad OAuth request"}}"#),
            Trouble::Refused
        );
        assert_eq!(trouble(403, None, b"not json"), Trouble::Refused);

        assert_eq!(
            trouble(404, None, br#"{"error":{"status":404,"reason":"NO_ACTIVE_DEVICE","message":"missing"}}"#),
            Trouble::NoDevice
        );
        assert_eq!(
            trouble(404, None, br#"{"error":{"status":404,"message":"No active Device found"}}"#),
            Trouble::NoDevice
        );
        assert_eq!(
            trouble(404, None, br#"{"error":{"status":404,"message":"Not found"}}"#),
            Trouble::Refused
        );

        assert_eq!(
            trouble(429, Some(60), br#"{"error":{"status":429,"reason":"QUOTA_EXCEEDED","message":"Too many requests"}}"#),
            Trouble::Quota
        );
        assert_eq!(trouble(429, Some(12), b""), Trouble::Busy(12));
        assert_eq!(trouble(429, None, b""), Trouble::Busy(5));
        assert_eq!(trouble(429, Some(99999), b"not json"), Trouble::Busy(3600));

        assert_eq!(trouble(500, None, b""), Trouble::Refused);
        assert_eq!(trouble(400, None, b"{}"), Trouble::Refused);
    }
}
