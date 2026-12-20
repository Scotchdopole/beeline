# Beeline — Architecture

Status: **draft for approval** (Phase 1). Requirements live in `specification.md`, rationale in `decisions.md`.

## Stack

- **Rust** (stable, MSVC toolchain, edition 2024).
- **Slint 1.19** for UI, winit backend, **software renderer** only (see ADR-002).
- **windows-rs** for all Win32/WinRT/COM interop.
- Small, deliberate dependency set: `slint`, `windows`, `rust_decimal`, `serde` + `toml`, `ureq` (blocking HTTP on worker threads), `tracing`. No async runtime.

## Workspace layout

```
crates/
  beeline/            binary: lifecycle, single instance, tray, settings, wiring, Slint UI (.slint files, design tokens)
  beeline-platform/   all Windows interop: keyboard hook, hotkey, window backdrop, app discovery,
                      icons, launching (normal/admin), autostart. The ONLY crate with `unsafe`.
  beeline-search/     index, fuzzy matcher, ranking, launch history. Pure Rust.
  beeline-calc/       lexer, parser, evaluator, formatting. Pure Rust, no I/O.
  beeline-currency/   query parser, rate cache, provider trait + Frankfurter client.
docs/                 specification, architecture, decisions
spikes/               throwaway Phase 1 prototypes (not part of the product)
```

Pure crates (`search`, `calc`, `currency` minus its HTTP client) are fully unit-testable without Windows UI.

## Threads

| Thread | Responsibility | Talks to UI via |
|---|---|---|
| **UI (main)** | Slint event loop, window, input; runs search + calc synchronously per keystroke (budget < 2 ms) | — |
| **Hook** | `WH_KEYBOARD_LL` + message loop only. Callback does no allocation or I/O. Watchdog reinstalls the hook if Windows removed it. | `slint::invoke_from_event_loop` |
| **Indexer** | COM enumeration of `shell:AppsFolder`, icon extraction, change watching; publishes an immutable index snapshot | `invoke_from_event_loop` (swap `Arc<Index>`) |
| **Network** | Exchange rates (≤ 1/day), update check (≤ 1/day) | `invoke_from_event_loop` |

The UI thread never blocks on disk, COM enumeration or the network.

## Show/hide path (the latency-critical path)

1. At startup the window is created, the acrylic backdrop applied, and the window hidden.
2. Win tap → hook thread detects lone tap → injects mask sequence → posts "toggle" to the UI thread.
3. UI thread repositions (primary monitor), shows, takes foreground + focus, starts the entry animation.
4. Esc / focus loss / launch → exit animation → hide. Nothing is destroyed; state is reset.

Known risk to verify in Phase 3: Windows foreground-lock rules may block `SetForegroundWindow` in some situations; the injected input from our own process normally grants foreground rights.

## Query pipeline (per keystroke, UI thread)

```
input ─┬─ currency parser ─► conversion result (if rates cached)
       ├─ calc parser ─────► calculation result (+ calculator button)
       └─ search index ────► ranked apps + settings pages
```

Results merge into one ordered list: a recognized calculation or conversion takes the top slot, apps follow.

## Data on disk

- `%APPDATA%\Beeline\config.toml` — settings (human-readable).
- `%LOCALAPPDATA%\Beeline\` — `index.bin`, `icons/`, `rates.json`, `history.json`, `logs/`.

## Error handling and logging

- Typed errors per crate (`thiserror`-style enums written by hand unless it grows), converted to short user-facing messages at the UI boundary.
- `tracing` to a rotating log file in `%LOCALAPPDATA%\Beeline\logs`; no stack traces in the UI.
- No `unwrap()`/`expect()` on production paths.

## Security

- No elevation of Beeline itself; admin launch only through `ShellExecuteEx` `runas` (UAC always shown).
- No shell command strings built from user input; launch targets come only from the index.
- Calculator is a pure evaluator over a parsed AST.
- No secrets: the rate provider needs no key.
- Registry writes limited to the optional per-user `Run` entry.
