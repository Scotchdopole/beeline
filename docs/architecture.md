# Beeline — Architecture

Status: **draft for approval** (Phase 1). Requirements live in `specification.md`, rationale in `decisions.md`.

## Stack

- **Rust** (stable, MSVC toolchain, edition 2024).
- **Slint 1.19** for UI, winit backend, **software renderer** only (see ADR-002).
- **windows-rs** for all Win32/WinRT/COM interop.
- Small, deliberate dependency set: `slint`, `windows`, `serde` + `serde_json` (app cache, launch history, Spotify Web API payloads), `png` (icon cache), `rust_decimal` (exact calculator and currency arithmetic). HTTPS goes through WinHTTP (part of Windows), cryptography (RNG, SHA-256, DPAPI) through Windows' `bcrypt`/`crypt32`, and the settings file and log are written by hand: no HTTP, crypto or logging crates. Build time only: `slint-build` and `winresource` (icon and version of the program files). No async runtime.

## Workspace layout

```
crates/
  beeline/            binary: lifecycle, single instance, tray, settings, wiring, Slint UI (.slint files, design tokens)
  beeline-platform/   all Windows interop: keyboard hook, hotkey, window backdrop, app discovery,
                      icons, launching (normal/admin, Spotify URIs), HTTPS (WinHTTP `https_get` and keep-alive
                      `HttpClient`), secrets (BCrypt RNG/SHA-256, DPAPI protect/unprotect), media and `decode_picture`
                      (WinRT BitmapDecoder), computer name, autostart. The ONLY crate with `unsafe`.
  beeline-search/     index, fuzzy matcher, ranking, launch history. Pure Rust.
  beeline-calc/       lexer, parser, evaluator, formatting. Pure Rust, no I/O.
  beeline-convert/    units, time zones, number systems: query parser, tables, exact conversion. Pure Rust, no I/O.
  beeline-currency/   query parser, currency table, exact conversion, formatting, rates and cache format. Pure Rust, no I/O.
  beeline-spotify/    Spotify Web API requests, JSON answer parsing, PKCE sign-in helpers, error mapping. Pure Rust, no I/O.
  beeline-setup/      the installer: embeds the release beeline.exe (build.rs, `BEELINE_PAYLOAD`), copies it, adds shortcuts.
scripts/package.ps1   builds dist\Beeline-Setup-<version>.exe and SHA256SUMS.txt
.github/workflows/    release.yml: on a version tag, lint, test, package, publish the GitHub release
                      website.yml: publishes website/ with GitHub Pages
website/              the download page: static HTML, CSS and a little script
docs/                 specification, architecture, decisions
spikes/               throwaway Phase 1 prototypes (not part of the product)
```

Pure crates (`search`, `calc`, `convert`, `currency`, `spotify`) are fully unit-testable without Windows UI. The rates download lives in
`beeline-platform::https_get`; the thread that schedules it in `beeline/src/rates.rs`. Spotify's I/O lives in `beeline/src/spotify/{service,sign_in}.rs` and uses `beeline-platform::HttpClient`, `secrets`, `decode_picture`, `open_spotify` and `computer_name`.

## Threads

| Thread | Responsibility | Talks to UI via |
|---|---|---|
| **UI (main)** | Slint event loop, window, input; runs search + calc synchronously per keystroke (budget < 2 ms) | — |
| **Listener** | Hidden window: `WH_KEYBOARD_LL` hook (callback does no allocation or I/O), Alt+Space hotkey, tray icon, "show" from a second copy. Re-installs the hook every 30 s. | `slint::invoke_from_event_loop` |
| **Indexer** | Loads the caches, enumerates `shell:AppsFolder`, extracts icons, writes the caches; sends the app list and icon batches | `invoke_from_event_loop` (the UI thread builds the search index) |
| **App watcher** | Waits on Start Menu folder changes and package events, then asks the indexer to refresh | channel to the indexer |
| **History writer** | Writes `history.json` after each launch | channel from the UI thread |
| **Launch** (one per launch) | `ShellExecuteEx`, which may wait for the UAC prompt | `invoke_from_event_loop` on failure |
| **Rates** | Reads `rates.json`, downloads the ECB rates (≤ 1/day; after a failure again on panel open, ≤ every 15 min), writes `rates.json` | `invoke_from_event_loop`; panel opens send it a "check" over a channel |
| **Config writer**, **Log** | Write `config.toml` (newest copy only) and the log file | channels from the UI thread |
| **Media** | Reads the current player (Windows.Media.Control) twice a second while the panel is open, presses its buttons; sleeps otherwise | `invoke_from_event_loop`; panel open/close and buttons over a channel |
| **Speakers** | Changes the volume of the PC (Core Audio) when the song is scrolled on, and reads its loudness while the opened song plays; sleeps otherwise | `invoke_from_event_loop` for the volume, an atomic for the loudness; jobs over a channel |
| **Mixer** | Exists only while the mixer is open: reads the volume of the PC and of each app (Core Audio sessions) twice a second, loads the icons, changes levels | `invoke_from_event_loop`; changes over a channel |
| **Speed test** | Exists only during a test: downloads the server list, asks all servers at once how near they are, then moves data on four more threads | `invoke_from_event_loop`, five times a second; stopped by a flag |
| **Updates** | Latest GitHub release (≤ 1/day, on start and panel open; `update.json` remembers it) | `invoke_from_event_loop` |
| **Spotify** (`beeline-spotify`) | Started when `spotify_client_id` is set: runs Spotify Web API calls sequentially via `HttpClient`, debounces `play <song>` searches (250 ms), refreshes access tokens, reads/writes `spotify.dat` and polls devices up to 20 s if it opens Spotify | `invoke_from_event_loop`; jobs over a channel |
| **Spotify covers** (`beeline-covers`, up to 3 per batch) | Short-lived worker threads that download covers from `scdn.co` / `spotifycdn.com` via `HttpClient` (max 4 MB) and decode/scale them with `decode_picture` | `invoke_from_event_loop`; cancelled by an atomic counter |
| **Spotify sign-in** (`beeline-sign-in`) | Exists only during sign-in: binds a one-shot local HTTP listener on `127.0.0.1:0`, opens Spotify's authorize URL in the browser, verifies `state`, exchanges the code for tokens via `HttpClient` (PKCE), answers the browser with a local HTML page and exits | `invoke_from_event_loop`; cancelled by an atomic flag |

The UI thread never blocks on disk, COM enumeration or the network.

## Show/hide path (the latency-critical path)

1. At startup the window is created off screen, styled, the backdrop window attached (ADR-006), and both hidden by `beeline-platform` (not by Slint, see ADR-007).
2. Win tap → hook thread detects lone tap → injects mask sequence → posts "toggle" to the UI thread.
3. UI thread repositions (primary monitor), shows, takes foreground + focus, starts the entry animation.
4. Esc / focus loss / launch → exit animation → hide. Nothing is destroyed; state is reset.

Known risk to verify in Phase 3: Windows foreground-lock rules may block `SetForegroundWindow` in some situations; the injected input from our own process normally grants foreground rights.

## Query pipeline (per keystroke, UI thread)

```
input ─┬─ unit / time zone / number system parser ─► conversion
       ├─ currency parser ─► conversion (rates in memory) or loading / no-rates state
       ├─ timer parser ────► start row, running timers or a hint
       ├─ calc parser ─────► calculation result (+ calculator button)
       └─ search index ────► ranked apps + settings pages
```

A recognized calculation replaces the result list: its answer sits at the end of the search field (approved mockup);
an incomplete expression falls through to the app search. A recognized conversion is checked first and also
replaces the result list (approved mockup): answer at the end of the field, one rate row with Swap under it. A query
that isn't a conversion (unknown code, same currency, missing rate) goes on to the calculator and the search.
When Spotify is connected and the query is `play <text>`, at most two matching local rows stay and a debounced search runs on `beeline-spotify`, appending songs and playlists up to six rows total.

## Data on disk

- `%APPDATA%\Beeline\config.toml`: settings (human-readable: `windows_key`, `home_currency`, `media`, `cover_glow`, `living_timeline`, `spotify_client_id`, `check_updates`, `tour_seen`), read once at start, written on a worker thread. "Start with Windows" is the `HKCU\…\Run` value `Beeline` itself, not a copy in the file.
- `%LOCALAPPDATA%\Beeline\`: `apps.json` (app list), `icons/` (one PNG per app and size), `history.json`, `rates.json` (date, download time, rates as exact decimal strings), `update.json` (last update check), `spotify.dat` (while Spotify is connected: `client_id`, refresh token and the URIs of up to 50 playlists, the last one played first, as JSON, encrypted for the signed-in Windows user with DPAPI; deleted on Disconnect, auth revocation or uninstall), `logs/beeline.log` (events only, never typed text, songs or tokens; kept under 256 KB, one older part as `beeline.old.log`).
- Spotify access tokens, search results, queue, playlists and decoded covers stay in memory only; search results, queue, playlists and covers are cleared when the panel closes.

## Error handling and logging

- Typed errors per crate (`thiserror`-style enums written by hand unless it grows), converted to short user-facing messages at the UI boundary.
- A small log file in `%LOCALAPPDATA%\Beeline\logs`, written on its own thread: start, listener status, rates downloads, settings changes, launch failures, refused keyboard focus, crashes (file and line). No stack traces in the UI.
- No `unwrap()`/`expect()` on production paths.

## Security

- No elevation of Beeline itself; admin launch only through `ShellExecuteEx` `runas` (UAC always shown).
- No shell command strings built from user input; launch targets come only from the index.
- Calculator is a pure evaluator over a parsed AST.
- No API keys or secrets in the repository or bundled in the binary. The rate provider needs no key.
- While Spotify is connected, the user's refresh token is stored only in `spotify.dat`, encrypted for the signed-in Windows user with DPAPI (`CRYPTPROTECT_UI_FORBIDDEN` in `beeline-platform::secrets`). Decrypted DPAPI buffers and `HttpClient` request header buffers (which carry `Authorization: Bearer ...`) are wiped on drop. Access tokens stay in memory only.
- Spotify sign-in uses PKCE (`S256`) with a one-shot loopback server on `127.0.0.1` only, constant-time `state` comparison, strict `GET /callback` parsing and a 5-minute timeout. `HttpClient` disables redirects, cookies and automatic authentication, and rejects CR/LF/NUL header injection. Cover downloads allow only `https://` URLs on `scdn.co` or `spotifycdn.com` (and subdomains) with no port, userinfo or fragment. `open_spotify` only launches allowlisted Spotify HTTPS addresses and `spotify:` URIs (`track`, `album`, `playlist`, `episode`).
- Registry writes limited to two per-user entries: the optional `Run` value and, while installed, the `Uninstall\Beeline` key (Installed apps list).
