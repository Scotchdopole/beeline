# Beeline — Architecture

Status: **draft for approval** (Phase 1). Requirements live in `specification.md`, rationale in `decisions.md`.

## Stack

- **Rust** (stable, MSVC toolchain, edition 2024).
- **Slint 1.19** for UI, winit backend, **software renderer** only (see ADR-002).
- **windows-rs** for all Win32/WinRT/COM interop.
- Small, deliberate dependency set: `slint`, `windows`, `serde` + `serde_json` (app cache, launch history), `png` (icon cache), `rust_decimal` (exact calculator and currency arithmetic). HTTPS goes through WinHTTP (part of Windows), the settings file and the log are written by hand: no HTTP or logging crates. Build time only: `slint-build` and `winresource` (icon and version of the program files). No async runtime.

## Workspace layout

```
crates/
  beeline/            binary: lifecycle, single instance, tray, settings, wiring, Slint UI (.slint files, design tokens)
  beeline-platform/   all Windows interop: keyboard hook, hotkey, window backdrop, app discovery,
                      icons, launching (normal/admin), HTTPS download (WinHTTP), autostart. The ONLY crate with `unsafe`.
  beeline-search/     index, fuzzy matcher, ranking, launch history. Pure Rust.
  beeline-calc/       lexer, parser, evaluator, formatting. Pure Rust, no I/O.
  beeline-convert/    units, time zones, number systems: query parser, tables, exact conversion. Pure Rust, no I/O.
  beeline-currency/   query parser, currency table, exact conversion, formatting, rates and cache format. Pure Rust, no I/O.
  beeline-setup/      the installer: embeds the release beeline.exe (build.rs, `BEELINE_PAYLOAD`), copies it, adds shortcuts.
scripts/package.ps1   builds dist\Beeline-Setup-<version>.exe and SHA256SUMS.txt
.github/workflows/    release.yml: on a version tag, lint, test, package, publish the GitHub release
                      website.yml: publishes website/ with GitHub Pages
website/              the download page: static HTML, CSS and a little script
docs/                 specification, architecture, decisions
spikes/               throwaway Phase 1 prototypes (not part of the product)
```

Pure crates (`search`, `calc`, `convert`, `currency`) are fully unit-testable without Windows UI. The rates download lives in
`beeline-platform::https_get`; the thread that schedules it in `beeline/src/rates.rs`.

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

## Data on disk

- `%APPDATA%\Beeline\config.toml` — settings (human-readable: `windows_key`, `home_currency`, `media` …), read once at start, written on a worker thread. "Start with Windows" is the `HKCU\…\Run` value `Beeline` itself, not a copy in the file.
- `%LOCALAPPDATA%\Beeline\` — `apps.json` (app list), `icons/` (one PNG per app and size), `history.json`, `rates.json` (date, download time, rates as exact decimal strings), `update.json` (last update check), `logs/beeline.log` (events only, never typed text; kept under 256 KB, one older part as `beeline.old.log`).

## Error handling and logging

- Typed errors per crate (`thiserror`-style enums written by hand unless it grows), converted to short user-facing messages at the UI boundary.
- A small log file in `%LOCALAPPDATA%\Beeline\logs`, written on its own thread: start, listener status, rates downloads, settings changes, launch failures, refused keyboard focus, crashes (file and line). No stack traces in the UI.
- No `unwrap()`/`expect()` on production paths.

## Security

- No elevation of Beeline itself; admin launch only through `ShellExecuteEx` `runas` (UAC always shown).
- No shell command strings built from user input; launch targets come only from the index.
- Calculator is a pure evaluator over a parsed AST.
- No secrets: the rate provider needs no key.
- Registry writes limited to two per-user entries: the optional `Run` value and, while installed, the `Uninstall\Beeline` key (Installed apps list).
