# Beeline: guidance for Claude Code

Windows 11 Spotlight-style launcher in Rust. Read `docs/specification.md`, `docs/architecture.md`, `docs/decisions.md` first.

## Working agreement

- Development happens in approved phases (1 Discovery → 2 UI foundation → 3 Windows integration/launcher → 4 Calculator → 5 Currency → 6 Polish → 7 Packaging). Explain the plan for a phase and wait for approval before starting it.
- Strict scope: change only what was requested or approved. No unrelated refactors, features, dependency or config changes without asking.
- No registry, policy or system changes beyond what the spec allows (only two per-user entries: the optional `Run` value, and the `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Beeline` key that setup adds and uninstall removes).
- Commits only with the owner's approval; never run destructive Git commands without approval.
- Never claim something was tested unless it was actually run. Distinguish implemented / tested / verified on real Windows 11.
- UI and design work must use the `/frontend-design` skill. Design changes are approved via HTML mockups before native implementation.

## Code rules

- All `unsafe` and Win32 interop lives in `crates/beeline-platform`; every `unsafe` block has a `// SAFETY:` comment.
- No `unwrap()`/`expect()` on production paths; typed errors; user-facing messages are short and contain no internals.
- The UI thread never blocks: disk, COM enumeration and network run on worker threads.
- The keyboard hook callback must not allocate, log or do I/O.
- Calculator: parsed AST only; never evaluate user input as code.
- No API keys or secrets in the repository.
- Keep dependencies minimal; justify each new one.

## Commands

```powershell
cargo build --release
cargo test --workspace
cargo clippy --workspace -- -D warnings
```

## Prototypes

`spikes/` holds throwaway Phase 1 prototypes (`winkey-hook`, `acrylic-window`). They are references, not product code.
