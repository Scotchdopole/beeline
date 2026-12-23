# Beeline: guidance for Claude Code

Windows 11 Spotlight-style launcher in Rust with a Slint interface. All planned phases are done; it is public and gets new features and fixes.
Read `docs/specification.md` (what it does), `docs/architecture.md` (how it is built) and `docs/decisions.md` (why, with measurements) before larger changes.

## Working agreement

- Carry requested work through to the end (build, test, check) without stopping for plan approval. Ask only when a decision is really the owner's.
- Strict scope: change only what was requested. No unrelated refactors, features, dependency or config changes without asking.
- "Mockup" or "try" means pictures or HTML only. Build it in the app when told to build it.
- Commit, push, tag and publish only when the owner says so. A finished feature waits uncommitted until then.
- Never run destructive Git commands without approval, and never discard work you didn't make.
- No registry, policy or system changes beyond what the spec allows (only two per-user entries: the optional `Run` value, and the `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Beeline` key that setup adds and uninstall removes).
- Never claim something was tested unless it was actually run. Distinguish implemented / tested / verified on real Windows 11.
- The repository is public: no personal email addresses, names of installed apps or user paths in files, screenshots, commits or tags. Commit with the GitHub no-reply address set in this repository.

## Code rules

- All `unsafe` and Win32/WinRT interop lives in `crates/beeline-platform`; every `unsafe` block has a `// SAFETY:` comment.
- No `unwrap()`/`expect()` on production paths; typed errors; user-facing messages are short and contain no internals.
- The UI thread never blocks: disk, COM enumeration, network and media calls run on worker threads.
- The keyboard hook callback must not allocate, log or do I/O.
- Calculator: parsed AST only; never evaluate user input as code.
- No API keys or secrets in the repository.
- Never elevate Beeline itself or work around UAC.
- Keep dependencies minimal; justify each new one.

## Interface

- UI and design work must use the `/frontend-design` skill. Larger visual changes start as HTML mockups.
- Dark only, no accent colour: highlights are white at some opacity. Colour comes only from app icons and the song's cover. Tokens: `docs/design-system.md` and `crates/beeline/ui/tokens.slint`.
- Panel heights exist twice and must agree: `crates/beeline/src/layout.rs` and `crates/beeline/ui/app.slint`. A test in `layout.rs` checks the totals.
- Texts live in `crates/beeline/src/text.rs` and `app.slint`: English, short, no internals.
- Every animation respects the Windows "Animation effects" setting (`motion` in `app.slint`).
- Slint's software renderer draws rectangles in whole physical pixels, so slow movement looks stepped. Gradients and `Path` are drawn between pixels. A `Path` is scaled to its box minus its stroke width, so add the stroke width to the box.

## Adding a setting

Change all of these: `config.rs` (field, default, reading, writing, test), `settings.rs`, the row in `app.slint`, `settings_height()` in `layout.rs`, the settings list in the specification, and the README.

## Commands

```powershell
cargo build --release
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Run the tests and clippy after every change. `target\release\beeline.exe` can't be overwritten while it runs: rename it first, then build.

## Testing by hand

- The owner uses this PC, and usually has Beeline running. Don't move the mouse, take the focus or show test windows.
- For pictures, build a copy outside the repository with its own instance name, window class, `APPDATA` and `LOCALAPPDATA`, and save Slint's `take_snapshot()` from inside it.
- Such a copy skips what `App::show` does, such as reading the time zones. Call it yourself before deciding that something is broken.
- Close only copies you started. Ask before closing the owner's Beeline: running timers end with it.
- Don't press buttons on real media players; use made-up songs. If a test changes the system volume, put it back.
- Check 100 % and 150 % display scale.

## Releasing

Only when the owner says to publish:

1. Run all checks, then commit the features.
2. Raise `version` in `Cargo.toml` (this also updates `Cargo.lock`) and commit it as `Version X.Y.Z`.
3. Push `main`, then the tag `vX.Y.Z`. `.github/workflows/release.yml` checks the code and publishes the installer with its checksum in about 15 minutes.
4. Download the installer from the release and compare it with `SHA256SUMS.txt`. A tag alone is not a release.
5. Put the version, link and size in `website/index.html`, commit it as `Website: offer X.Y.Z` and push. Check the live page.

`scripts\package.ps1` builds the same kind of installer locally into `dist\`, which Git ignores.

## Documentation

- With every feature, update the specification, the README and, if threads or data change, the architecture. Decisions worth explaining get an entry in `docs/decisions.md`.
- The README screenshots in `docs/screenshots` come from the real app with made-up content. Take them again when the look changes.
- Numbers in the README, website or posts must be measured on the current version.

## Prototypes

`spikes/` holds throwaway Phase 1 prototypes. They are references, not product code.
