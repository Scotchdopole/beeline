# Beeline — Technical Decision Records

Short records of decisions that shape the architecture. Newest last.
Measurements: Windows 11 build 26300, 2560×1440 primary display, release builds, 2026-12-20.

---

## ADR-001 — Win key via low-level keyboard hook ("suppress-and-replay")

**Status:** accepted (prototype verified with synthetic input; physical-keyboard check pending)

**Context.** No supported API replaces the Start menu. `RegisterHotKey` cannot register the Win key alone.
Registry/policy approaches (`NoWinKeys`, Scancode Map) are invasive and break other shortcuts.

**Decision.** A `WH_KEYBOARD_LL` hook on a dedicated thread:
- Win key-down always passes through, so every Win+combo works natively.
- Any other key while Win is held marks a combo → Beeline does nothing.
- On a lone Win key-up, the physical key-up is swallowed and one atomic `SendInput` batch is injected:
  mask key down/up (VK `0xE8`, unassigned) + Win key-up, all tagged with a private `dwExtraInfo` marker the hook ignores.
  The shell sees "Win + another key" and does not open Start.

**Prototype results** (`spikes/winkey-hook`, `selftest`):

| Check | Result |
|---|---|
| Baseline without hook: Win tap opens Start (`SearchHost.exe` foreground) | ✅ detection method valid |
| 5 lone taps with hook: Beeline trigger fired | ✅ 5/5 |
| 5 lone taps with hook: Start opened | ✅ 0/5 |
| Win+Shift combo: trigger fired | ✅ no (correct) |
| Hook callback time | avg 77 µs, max 511 µs |

An alternative ("pass": inject the mask key, let the physical key-up through) also worked 5/5;
suppress-and-replay is preferred because the event order is guaranteed by a single `SendInput` batch.

**Consequences / limits.** Elevated foreground windows bypass the hook (UIPI) → Start opens normally there.
Windows silently removes LL hooks whose callback exceeds `LowLevelHooksTimeout`, so the callback must stay
allocation- and I/O-free, and a watchdog reinstalls the hook. Physical-keyboard and on-screen-keyboard
behavior still to be confirmed manually (`winkey-hook interactive 30`).

---

## ADR-002 — UI: Slint with the software renderer + native DWM acrylic

**Status:** accepted

**Context.** Needed: instant show, smooth motion, proper text input/IME, low memory, native Windows 11 look.
Compared on paper: Slint, iced, egui, custom Direct2D. Slint chosen for declarative UI, animation support and
text input; its renderers were then measured.

**Prototype results** (`spikes/acrylic-window`, 680×300 logical px panel, frameless, always-on-top, tool window):

| Renderer | Acrylic blur | Rounded corners + shadow | Working set | Private | Notes |
|---|---|---|---|---|---|
| femtovg (OpenGL) | ✅ | ✅ | 87–93 MB | 69 MB | first frame 230–250 ms warm, ~1.3 s cold; show→frame 5–14 ms |
| skia | ❌ (handle not ready when applied) | ❌ | 163 MB | 212 MB | +11 MB binary |
| **software** | ✅ | ✅ | **32 MB** | **7 MB** | binary **10 MB** (LTO, stripped) |

**Decision.** Slint, winit backend, **software renderer only**. Backdrop applied with documented DWM attributes:
`DWMWA_USE_IMMERSIVE_DARK_MODE`, `DWMWA_WINDOW_CORNER_PREFERENCE = ROUND`,
`DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW` (acrylic), `DwmExtendFrameIntoClientArea` with **zero**
margins (−1 margins made DWM draw ghost caption buttons), caption/sysmenu styles stripped, `WS_EX_TOOLWINDOW`.

**Consequences.**
- Corner radius is the native Windows 11 radius (8 px); larger radii would require dropping the DWM backdrop.
  **Superseded for the panel shape by ADR-006** (24 px radius approved in the Phase 2 design).
- CPU rendering measured in Phase 2 (search panel, 165 Hz display): ~190 fps with continuous redraw, 150–158 fps during back-to-back height animations, i.e. close to the refresh rate. The software renderer cannot scale or rotate content, so the open/close zoom was dropped.
- Slint's rendering notifier is unsupported with the software renderer → show latency will be measured another way in Phase 2.
- Licensing: Slint royalty-free licence (attribution) or GPL-3.0, depending on Beeline's own licence (open decision).

---

## ADR-003 — Exchange rates from Frankfurter (ECB)

**Status:** accepted

Free, keyless (no secrets in the repo or on disk), ~30 major currencies, daily ECB updates. Fetched at most once
per day on a worker thread and cached; results show the rate date. Alternatives (Czech National Bank; ExchangeRate-API /
Open Exchange Rates) rejected for v1: similar coverage, or require API keys and have quotas.

---

## ADR-004 — Calculator: hand-written parser, exact decimal arithmetic

**Status:** accepted

A small lexer + recursive-descent (precedence-climbing) parser producing an AST, evaluated with `rust_decimal`
for exact `+ − * / % ^` (integer powers), falling back to `f64` only for `sqrt`, `ln`, `log`, trig and fractional
powers. No expression-evaluation crates that execute code; no dynamic evaluation. Both `.` and `,` are decimal points.

---

## ADR-005 — No async runtime

**Status:** accepted

Network work is two small requests per day at most. `ureq` on a worker thread avoids pulling `tokio` into
startup time, binary size and complexity. Revisit only if concurrent I/O grows.

---

## ADR-006 — 24 px window radius drawn by Beeline

**Status:** accepted 2026-12-20 (prototype verified: `spikes/rounded-backdrop`)

**Context.** The approved design uses a 24 px window radius. DWM only offers its own fixed radius
(`DWMWCP_ROUND` ≈ 8 px, `DWMWCP_ROUNDSMALL` ≈ 4 px), and the DWM system backdrop always fills the whole
window rectangle with that radius. `SetWindowRgn` gives jagged (unantialiased) corners and removes the shadow.

**Decision.** Two windows, both documented APIs:
- **Backdrop window**: popup, `WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`,
  `DWMWA_USE_HOSTBACKDROPBRUSH`, DWM rounding and border off. Windows.UI.Composition via
  `ICompositorDesktopInterop::CreateDesktopWindowTarget`: a sprite with `Compositor.CreateHostBackdropBrush()`
  (the live blurred desktop, as acrylic uses) plus a `#1E1E22` 60 % tint, both clipped to an antialiased 24 px
  `CompositionRoundedRectangleGeometry`; a `DropShadow` masked by the same shape (via `CompositionVisualSurface`).
- **Content window**: the Slint window (transparent background, 24 px border drawn by Slint), *owned* by the
  backdrop window so Windows always keeps it directly above it. Both windows are larger than the panel by a
  56 px margin so the shadow fits; the margin is transparent.
- If transparency effects are off (`UISettings.AdvancedEffectsEnabled`) or composition fails: no backdrop window,
  Slint paints a solid `#1F1F23` panel with the same 24 px corners.

**Prototype results** (software renderer, LTO release build):

| Check | Result |
|---|---|
| Live blur, 24 px antialiased corners, content on top, transparent margin | ✅ (screenshots) |
| Shadow below the panel | ✅ area 8–28 px below the panel ~25 % darker than without it |
| Solid fallback (`BEE_SOLID=1`) | ✅ same shape, transparent margin |
| 10 hide/show cycles of both windows | ✅ still correct afterwards |
| Composition setup time | 6–7 ms (once, at startup) |
| Memory after startup | 36.3 MB working set, 8.0 MB private (single-window acrylic: 32 / 7 MB) |
| Release binary | 9.7 MB |

**Rejected on the way.**
- Composition visuals on the Slint window itself: drawn *over* the Slint content whether `isTopmost` was true or
  false (Slint presents through the GDI redirection surface), so text was hidden behind the tint.
- `LayerVisual` + `DropShadow`: filled the whole window black.

**Consequences / open items.**
- The two windows must be shown, hidden and moved together (one small module in `beeline-platform`).
- The open/close animation must fade the composition layer and the Slint content together; to be tuned in the
  native search window.
- Clicks on the transparent shadow margin reach Beeline's window, not the app behind; Beeline treats them as
  "click outside" and closes, which matches the design.
- Not yet checked with transparency effects actually switched off in Windows Settings (only via `BEE_SOLID`),
  on a second monitor, or at other display scales.
