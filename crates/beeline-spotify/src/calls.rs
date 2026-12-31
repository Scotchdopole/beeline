//! Requests Beeline sends to Spotify's Web API: HTTP verbs, paths and JSON bodies.

use serde::Serialize;

use crate::sign_in::encode;

/// HTTP method of a Spotify Web API call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Get,
    Post,
    Put,
    Delete,
}

/// A ready-to-send request for `https://api.spotify.com`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub verb: Verb,
    /// With the query, starts with `/v1/`.
    pub path: String,
    /// JSON, or empty.
    pub body: String,
}

/// What to play. A song plays inside its album, so that the music goes on after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Playable {
    Song { uri: String, album: Option<String> },
    Playlist { uri: String },
}

/// Searches for up to 5 tracks and 5 playlists.
pub fn search(text: &str) -> Call {
    Call {
        verb: Verb::Get,
        path: format!("/v1/search?type=track,playlist&limit=5&q={}", encode(text)),
        body: String::new(),
    }
}

/// Lists the current user's playlists (up to 50).
pub fn playlists() -> Call {
    Call { verb: Verb::Get, path: "/v1/me/playlists?limit=50".to_owned(), body: String::new() }
}

/// The last 50 songs, and which playlist each came from.
pub fn recent() -> Call {
    Call { verb: Verb::Get, path: "/v1/me/player/recently-played?limit=50".to_owned(), body: String::new() }
}

/// What plays now, and from which playlist.
pub fn player() -> Call {
    Call { verb: Verb::Get, path: "/v1/me/player".to_owned(), body: String::new() }
}

/// Fetches the currently playing item and the upcoming queue.
pub fn queue() -> Call {
    Call { verb: Verb::Get, path: "/v1/me/player/queue".to_owned(), body: String::new() }
}

/// Lists available Spotify Connect devices.
pub fn devices() -> Call {
    Call { verb: Verb::Get, path: "/v1/me/player/devices".to_owned(), body: String::new() }
}

/// Checks whether `track_uri` is saved in the user's library.
pub fn saved(track_uri: &str) -> Call {
    Call {
        verb: Verb::Get,
        path: format!("/v1/me/library/contains?uris={}", encode(track_uri)),
        body: String::new(),
    }
}

/// Adds (`on = true`) or removes (`on = false`) `track_uri` in the user's library.
pub fn save(track_uri: &str, on: bool) -> Call {
    Call {
        verb: if on { Verb::Put } else { Verb::Delete },
        path: format!("/v1/me/library?uris={}", encode(track_uri)),
        body: String::new(),
    }
}

/// Skips to the next item in the queue.
pub fn skip() -> Call {
    Call { verb: Verb::Post, path: "/v1/me/player/next".to_owned(), body: String::new() }
}

/// Turns shuffle on or off, optionally targeting a specific device.
pub fn shuffle(on: bool, device: Option<&str>) -> Call {
    let state = if on { "true" } else { "false" };
    let path = match device {
        Some(id) => format!("/v1/me/player/shuffle?state={state}&device_id={}", encode(id)),
        None => format!("/v1/me/player/shuffle?state={state}"),
    };
    Call { verb: Verb::Put, path, body: String::new() }
}

#[derive(Serialize)]
struct PlayOffset<'a> {
    uri: &'a str,
}

#[derive(Serialize)]
struct PlayContextOffset<'a> {
    context_uri: &'a str,
    offset: PlayOffset<'a>,
}

#[derive(Serialize)]
struct PlayUris<'a> {
    uris: [&'a str; 1],
}

#[derive(Serialize)]
struct PlayContext<'a> {
    context_uri: &'a str,
}

/// Starts playback of a song (inside its album when known) or a playlist.
pub fn play(what: &Playable, device: Option<&str>) -> Call {
    let path = match device {
        Some(id) => format!("/v1/me/player/play?device_id={}", encode(id)),
        None => "/v1/me/player/play".to_owned(),
    };
    let body = match what {
        Playable::Song { uri, album: Some(album) } => {
            serde_json::to_string(&PlayContextOffset { context_uri: album, offset: PlayOffset { uri } })
        }
        Playable::Song { uri, album: None } => serde_json::to_string(&PlayUris { uris: [uri] }),
        Playable::Playlist { uri } => serde_json::to_string(&PlayContext { context_uri: uri }),
    }
    .unwrap_or_default();
    Call { verb: Verb::Put, path, body }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_simple_endpoints() {
        assert_eq!(
            search("Dvořák symfonie"),
            Call {
                verb: Verb::Get,
                path: "/v1/search?type=track,playlist&limit=5&q=Dvo%C5%99%C3%A1k%20symfonie".to_owned(),
                body: String::new(),
            }
        );
        assert_eq!(
            playlists(),
            Call { verb: Verb::Get, path: "/v1/me/playlists?limit=50".to_owned(), body: String::new() }
        );
        assert_eq!(
            queue(),
            Call { verb: Verb::Get, path: "/v1/me/player/queue".to_owned(), body: String::new() }
        );
        assert_eq!(
            devices(),
            Call { verb: Verb::Get, path: "/v1/me/player/devices".to_owned(), body: String::new() }
        );
        assert_eq!(
            saved("spotify:track:7a3LWj5xSFhFRYmztS8wgK"),
            Call {
                verb: Verb::Get,
                path: "/v1/me/library/contains?uris=spotify%3Atrack%3A7a3LWj5xSFhFRYmztS8wgK".to_owned(),
                body: String::new(),
            }
        );
        assert_eq!(
            save("spotify:track:7a3LWj5xSFhFRYmztS8wgK", true),
            Call {
                verb: Verb::Put,
                path: "/v1/me/library?uris=spotify%3Atrack%3A7a3LWj5xSFhFRYmztS8wgK".to_owned(),
                body: String::new(),
            }
        );
        assert_eq!(
            save("spotify:track:7a3LWj5xSFhFRYmztS8wgK", false),
            Call {
                verb: Verb::Delete,
                path: "/v1/me/library?uris=spotify%3Atrack%3A7a3LWj5xSFhFRYmztS8wgK".to_owned(),
                body: String::new(),
            }
        );
        assert_eq!(
            skip(),
            Call { verb: Verb::Post, path: "/v1/me/player/next".to_owned(), body: String::new() }
        );
    }

    #[test]
    fn builds_shuffle_and_play_bodies() {
        assert_eq!(
            shuffle(true, None),
            Call { verb: Verb::Put, path: "/v1/me/player/shuffle?state=true".to_owned(), body: String::new() }
        );
        assert_eq!(
            shuffle(false, Some("dev/1")),
            Call {
                verb: Verb::Put,
                path: "/v1/me/player/shuffle?state=false&device_id=dev%2F1".to_owned(),
                body: String::new(),
            }
        );

        let song_in_album = Playable::Song {
            uri: "spotify:track:111".to_owned(),
            album: Some("spotify:album:222".to_owned()),
        };
        let call = play(&song_in_album, Some("dev1"));
        assert_eq!(call.verb, Verb::Put);
        assert_eq!(call.path, "/v1/me/player/play?device_id=dev1");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&call.body).ok(),
            Some(serde_json::json!({
                "context_uri": "spotify:album:222",
                "offset": { "uri": "spotify:track:111" }
            }))
        );

        let bare_song = Playable::Song { uri: "spotify:track:111".to_owned(), album: None };
        let call = play(&bare_song, None);
        assert_eq!(call.path, "/v1/me/player/play");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&call.body).ok(),
            Some(serde_json::json!({ "uris": ["spotify:track:111"] }))
        );

        let playlist = Playable::Playlist { uri: "spotify:playlist:333".to_owned() };
        let call = play(&playlist, None);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&call.body).ok(),
            Some(serde_json::json!({ "context_uri": "spotify:playlist:333" }))
        );
    }
}
