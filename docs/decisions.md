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

**Consequences / limits.** Elevated foreground windows bypass the hook (UIPI) → Start opens there (since 0.1.5 Beeline
then takes its place, ADR-017).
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

**Implemented in Phase 5** (`crates/beeline-currency`, `beeline-platform/src/http.rs`, `beeline/src/rates.rs`, 2026-12-22):
- Download: `GET https://api.frankfurter.dev/v1/latest` through **WinHTTP** (part of Windows: system TLS, certificate
  checks and proxy settings; no new crate, only the `Win32_Networking_WinHttp` feature of `windows`). HTTPS only,
  redirects never downgrade to HTTP, 10 s timeout per step, answers over 64 KB rejected, user agent `Beeline`. No
  key, no user data: the request is the same for everyone. (`api.frankfurter.app` now redirects to `.dev`.)
- The answer is validated before use: euro base, `YYYY-MM-DD` date, every rate positive and below 10⁹; currencies
  Beeline doesn't know are skipped. Rates are read from the JSON text into `rust_decimal` exactly (no `f64`).
- Conversions go through the euro (`amount × to ÷ from`) in exact decimals, rounded half away from zero to the
  target currency's ISO minor units; a result too small for them keeps two significant digits instead of `0,00`.
  Amounts are limited to 15 whole and 10 fractional digits, queries to 64 characters.
- Schedule: the cached rates load at start; a download runs when none happened today (UTC day), and after a
  failure again when the panel opens, at most every 15 minutes. Debug builds can point it elsewhere with
  `BEELINE_RATES_HOST` to test the offline states; release builds can't.
- Measured: live download 435 ms on this PC; per-keystroke check (release, `examples/bench.rs`, 110 prefixes × 200)
  **0.6 µs average, 17.5 µs worst**. A randomised test feeds 50,000 strings without a panic.

---

## ADR-004 — Calculator: hand-written parser, exact decimal arithmetic

**Status:** accepted

A small lexer + recursive-descent (precedence-climbing) parser producing an AST, evaluated with `rust_decimal`
for exact `+ − * / % ^` (integer powers), falling back to `f64` only for `sqrt`, `ln`, `log`, trig and fractional
powers. No expression-evaluation crates that execute code; no dynamic evaluation. Both `.` and `,` are decimal points.

**Implemented in Phase 4** (`crates/beeline-calc`, 2026-12-21):
- Text is lexed and parsed into an AST first; only a complete AST is evaluated. Input over 256 characters or
  64 levels of nesting is not a calculation, so odd input cannot exhaust the stack.
- Exact decimal results move to `f64` only when they leave the decimal range (about 7.9 × 10²⁸) or become too
  small for it. `f64` results of functions are rounded to 15 significant digits and turned back into exact
  decimals when that leaves 12 digits or fewer, so `sin(30)` is exactly 0.5 and `sin(30) − 0.5` is 0.
  Whole multiples of 90° are exact (`cos(90)` = 0, `tan(90)` has no result).
- Display: 15 significant digits; from 10¹⁵ or below 10⁻⁹ scientific notation with 10 digits
  (`1,2676506 × 10³⁰`). Copy: no grouping, regional decimal point, `1,2676506E+30`. Text inserted back into an
  expression is always readable by the parser (`1,2676506×10^30`).
- Regional format comes from `GetLocaleInfoEx` (decimal, thousands, grouping) once at start.
- Measured (release, `examples/bench.rs`, 449 typed prefixes × 200): **9.5 µs average, 91 µs worst** per
  keystroke. A randomised test feeds 50,000 garbage strings and 5,000-deep nesting without a panic.
- `rust_decimal` with default features off adds `arrayvec` and `num-traits` only.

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

---

## ADR-007 — Resident launcher: discovery, launching and the listener thread

**Status:** accepted 2026-12-21 (Phase 3, measured on this PC)

**Decisions.**
- **App list** = `shell:AppsFolder`, enumerated with `IShellItem`/`IEnumShellItems` on a worker thread. The id is
  the item's parsing name (its AppUserModelID); "packaged" = it has `System.AppUserModel.PackageFamilyName`.
- **Websites and documents are left out** (2026-12-22): installers add entries such as "Node.js website" or "Read Me".
  Six Windows SDK links with "Apps" in their names filled all six rows for "apps" and hid Settings' "Installed apps"
  page. Left out are `http`/`https` links and help or document files. A shortcut to a `.url` file is judged by the
  address in that file. Steam games are links too (`steam://`), so other schemes stay, as do `.msc` tools.
- **"Run as administrator" is offered exactly when Windows offers it**: the item's own context menu has the
  `runas` verb. This is more accurate than "never for Store apps": Windows Terminal is a Store app that supports
  it, Calculator and Settings don't, web links don't.
- **Launching** = `ShellExecuteEx` with the item's ID list and `SEE_MASK_INVOKEIDLIST` (verb `runas` when
  elevated), i.e. the same verbs Start runs. This covers Win32 and packaged apps alike, so
  `IApplicationActivationManager` is not needed. Settings pages: `ShellExecuteEx` on the curated `ms-settings:` URI.
  Launches run on a short-lived worker thread (the call blocks during the UAC prompt). `ERROR_CANCELLED` (UAC
  declined) is silent; any other failure shows "Couldn't open …" and triggers a refresh of the app list.
- **Caches** in `%LOCALAPPDATA%\Beeline`: `apps.json` (app list), `icons\<hash>-<px>.png` (premultiplied RGBA at
  the physical icon size), `history.json`. Each file is written to a temporary file and renamed over the old one.
  A restart shows the cached list and icons within ~60–85 ms; the real list replaces it ~3 s later if it changed.
- **Refreshing** waits on Windows notifications only: `FindFirstChangeNotification` on both Start Menu
  "Programs" folders and `PackageCatalog` install/update/uninstall events, settled for 2 s.
- **Listener thread**: one hidden window owning the `WH_KEYBOARD_LL` hook (ADR-001), `RegisterHotKey(Alt+Space)`,
  the tray icon (`Shell_NotifyIcon`, re-added on `TaskbarCreated`) and the "show" message from a second copy.
  The hook re-installs itself every 30 s (Windows silently drops a hook that once answered too slowly).
  "Pause Windows key" in the tray removes the hook until resumed.
- **Single instance**: a session-local named mutex; a second copy finds the listener window by class name, lets
  it take the foreground (`AllowSetForegroundWindow`) and asks it to show the panel.
- **Showing and hiding** the two panel windows is done by `beeline-platform` with `ShowWindow`, not by Slint:
  winit re-applies its own window styles on every show (which would bring back a taskbar button). Slint's
  window stays "shown" for its whole life; the panel is off screen until the platform layer has styled it.
- `--background` starts without opening the panel (for "Start with Windows" in Phase 6).

**Measurements** (release build, 2560×1440 at 165 Hz, 144 apps):

| Check | Result |
|---|---|
| Search per keystroke, 2,000 items (`beeline-search` bench) | average 0.26 ms, worst 0.6 ms |
| Windows key → panel show call (app log) | 5–8 ms |
| Windows key → first visible change on screen (screen polling every 6–15 ms) | 19–53 ms, typically ~25 ms |
| Windows key → Start menu | never opened during the tests |
| Win+R while Beeline runs | Run dialog opens; Beeline doesn't react |
| Keyboard focus after Windows key / Alt+Space / second copy | yes, every time |
| Startup with caches → list and icons ready | 57 ms / 84 ms after start |
| First start without caches → app list / icons | 3.2 s / ~4.5 s more (worker thread) |
| Idle CPU while hidden | 0.009 % (UI thread; Slint's text-cursor blink timer keeps ticking) |
| Memory while running | 81 MB working set, 19.6 MB private |
| Release binary | 11.0 MB |

**Consequences / open items.**
- Working set is above the 50 MB target: ~40 MB of it are shared Windows shell libraries loaded by the app list,
  the admin check (~9 MB) and icon extraction, plus third-party modules that inject into every process.
  `CoFreeUnusedLibrariesEx` freed almost nothing. Options for Phase 6: run discovery in a short-lived helper
  process, or accept it (private memory is 19.6 MB).
- Slint never stops its cursor blink timer after the window loses focus, so a hidden Beeline wakes twice a second.
- Not verified yet: a physical Windows key, the UAC prompt (elevated launch, cancel), the tray menu (Pause, Quit),
  Explorer restarting, a Windows key press while an elevated window has focus, transparency off, other scales.

---

## ADR-008 — Phase 6: settings, Start with Windows, logging and idle behaviour

**Status:** accepted (2026-12-22)

- **Settings file without a TOML crate.** `config.toml` holds two keys; Beeline writes it and reads back only
  `key = true|false` and `key = "text"`, ignoring anything else. A dependency (and its parser) for two lines
  wasn't worth it. Read once at start before the panel exists; written on a worker thread.
- **Start with Windows** is the per-user `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `Beeline`
  (`"<exe>" --background`), the one registry change the specification allows. Created when switched on, deleted
  when switched off, read on a worker thread each time the settings open (Task Manager can change it too).
  Verified on this PC: on → value present with the right command; off → value gone.
- **Windows key switch** = the tray's "Pause Windows key": the listener removes or reinstalls the hook; both
  places stay in step and the choice is saved.
- **Log file** written by hand on its own thread, no `tracing`: events only, never typed text; a panic hook adds
  "crashed at file:line" (release builds have no console).
- **Idle wake-ups.** Measured: after the panel had been open once, the UI thread woke ~400 times a second while
  hidden (Phase 3–5 builds alike; never-opened builds were quiet). Cause: the panel was reset *after* its windows
  were hidden, so Slint kept waiting for a frame Windows never lets it draw. Now the closed panel (opacity 0, clicks
  passing through) stays shown for 250 ms while Slint draws the reset, then hides. Result: 0.2 wake-ups a second,
  no measurable CPU over 20 s. The search field also gives up the focus while hidden (no cursor-blink timer).
- **Clicks below the panel** reach the windows underneath: both windows get a window region the size of the
  panel plus its shadow margin (grown before the panel grows, shrunk after it shrinks). Verified with
  `WindowFromPoint` below a 64 px panel.
- **Border lag on shrinking**: Slint's frame trails the compositor, so the blur shrinks 7 ms late. Frame captures
  of the calculator's way back show border and blur within a few px (before: border outside the blur; with a full
  60 Hz frame of delay, blur 10–16 px outside the border).
- **Display scale changes**: when the scale differs from the one the windows were set up for, the panel host is
  set up again before the next open. Not tested (it needs a change of the display settings).
- **Memory** accepted as is: 64.7 MB working set, 16.8 MB private (most of the working set is shared Windows shell
  libraries); a helper process for app discovery isn't worth its complexity now.
- **Update check** moves to Phase 7: it needs the GitHub repository and releases it checks.

---

## ADR-009 — Phase 7: own small installer, update notice, licence

**Status:** accepted (2026-12-22)

- **Installer**: a second small Rust program (`beeline-setup`) with the release `beeline.exe` inside, instead of MSI
  (WiX), MSIX or Inno Setup. It needs no extra toolchain, no administrator rights and no signing certificate (MSIX
  needs one). It uses standard Windows message boxes; no custom UI.
  Setup is 11.8 MB, almost all of it Beeline itself.
- **Installed apps list** (approved by the owner after the first Phase 7 commit): setup writes the per-user key
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Beeline` with name, version, folder, size and the two
  uninstall commands (normal and quiet). The uninstaller deletes the key only once the program folder is
  gone, so a failed uninstall can be tried again from Settings.
- **Uninstall** runs from a copy in the temp folder (a running program can't delete its own file). It removes the
  program folder only if it holds nothing but Beeline's program file.
- **Updates**: notice only. The check asks GitHub's API for the repository's latest release (no key, ~2 KB), compares
  `major.minor.patch`, ignores drafts and pre-releases, remembers the answer for a day in `update.json` and shows the
  tray notification once per version. The repository address comes from `Cargo.toml`; while it is empty (the project
  isn't on GitHub yet) there is no check at all.
- **Releases**: pushing a `vX.Y.Z` tag runs `.github/workflows/release.yml` (lint, test, package, publish with the
  workflow's own token; no secrets in the repository). The tag must match `Cargo.toml`'s version.
- **Unsigned**: SmartScreen warns on first start; the README explains it and the release has SHA-256 sums.
- **Licence**: MIT OR Apache-2.0, the Rust ecosystem's usual pair, for an open-source project. Slint is used under its
  royalty-free desktop licence. It asks for its About widget in the app or its "Made with Slint" badge on the public
  download page; Beeline shows the badge on the website and in the README (the text in Beeline settings alone
  would not be enough).
- **Verified on this PC**: silent and interactive install (files, shortcuts, identical binary, Beeline started);
  setup over a running Beeline (it quit and was replaced in ~1 s); silent and interactive uninstall with Beeline
  running (program, shortcuts, data gone, no process left); a setup without Beeline inside refuses with an error;
  update check against a test repository (`slint-ui/slint`, latest 1.19.1 > 0.1.0): notice in the footer, saved in
  `update.json`, logged once; switching the check off hides it. **Not verified**: the GitHub workflow (no repository
  yet), the tray notification click, SmartScreen's warning on a downloaded file.
- **Installed apps list, verified** from a normal terminal: the entry appears with the right values and Windows' own
  list of programs shows "Beeline 0.1.0"; running setup again updates the version; the registered quiet uninstall
  command removes the key, program and data. Not verified: pressing Uninstall in the Settings window itself.
- **Correction to the earlier checks**: tests started from the Claude desktop app see a private copy of new per-user
  registry entries and AppData folders. The Start with Windows check (ADR-008) ran that way, so the switch still
  needs a check in a Beeline started normally.

---

## ADR-010 — White line on a click outside, and a missed Windows key release

**Status:** accepted (2026-12-22). Both compared with how [Vicinae](https://github.com/vicinaehq/vicinae) works on
Windows. It is GPL-3.0, so only the approach was looked at; no code was taken.

- **White line when closing by a click outside.** When the content window gains or loses focus, Windows sends
  `WM_NCACTIVATE` and repaints the window's frame: on losing focus, a whole old-style light title bar along the top,
  although the window has no caption (probably because of the window region from Phase 6). Closing with Esc or the
  Windows key wasn't affected, as the panel has faded before the focus changes. The window now passes `lParam = -1`
  with that message, the documented way to skip the repaint; Vicinae does the same.
  Measured in frame captures, moving the focus to another window: the line showed in 6 of 6 closes before, 0 of 8 after.
- **Start menu instead of Beeline after a missed release.** The keyboard hook doesn't see keys on the lock screen or
  over elevated windows. After Win+L it could still believe the Windows key was down with another key, so the next
  tap opened the Start menu (until the watchdog reinstalled the hook, at most 30 s). A press now also asks Windows
  (`GetAsyncKeyState`) whether the key was really held. Tested by hiding the release from the hook: 0 of 4 taps
  opened Beeline before, 8 of 8 after; Win + another key still doesn't open it. Not tested with a real Win+L.
- The rest of the capture is already the same idea in both (low-level hook, a mask key to keep Start closed, a marker
  on our own injected keys), so nothing else changed.

---

## ADR-011 — Units, time zones and number systems

**Status:** accepted (2026-12-22, requested by the owner)

- **A crate of its own, `beeline-convert`,** pure like the calculator and the currencies, no new dependency. It returns
  the finished texts; the app shows them in the currency row.
- **Time zone rules come from Windows** (`EnumDynamicTimeZoneInformation`, `GetTimeZoneInformationForYear`), so they are
  updated with Windows and nothing is bundled. They are read on a worker thread each time the panel opens (registry),
  then kept in memory. The crate maps cities to Windows zone names. All 114 places were compared with the IANA database
  in Node 26 for January and July 2026: no differences.
- **Abbreviations with S or D are fixed offsets** (`EST` is UTC−5 in summer too). The row shows the offset used.
- **Ambiguities:** `mb` means megabytes, as people type it; `IST` is India, `CST` US Central; `ton` the metric one.

---

## ADR-012 — Shutting down, restarting and timers

**Status:** accepted (2026-12-22, requested by the owner)

- **`InitiateShutdownW`** with `SHUTDOWN_POWEROFF | SHUTDOWN_HYBRID` (as the Start menu, with fast startup if it is on) or
  `SHUTDOWN_RESTART`, without a force flag. `ExitWindowsEx` was dropped: its documentation doesn't cover power-off
  together with a hybrid shutdown. Turning on the shutdown privilege is tested; the call itself was **not carried out**
  in tests. Debug builds only log it.
- **Second Enter:** key repeats are ignored for Enter everywhere. Checked in the panel with Enter held for 1.2 s.
- **Timers** count with `Instant`, which goes on while the PC sleeps, and look at least every 30 s, because Windows' waits
  don't. A sleeping PC isn't woken: the timer rings within 30 s after it wakes. (Sleep not tested.)
- **Sound:** the sound event `Notification.Looping.Alarm` through `PlaySoundW`, on its own thread, so the user's choice
  in Windows applies. The notification itself is silent to avoid two sounds.

---

## ADR-013 — The introduction runs in the panel itself

**Status:** accepted (2026-12-22, requested by the owner)

- The search panel demonstrates itself instead of a separate window with pictures: what is shown is what the user gets, and
  it can't go out of date. Fixed height per step, so the caption and buttons don't move while examples change.
- The best result only: what else an example finds depends on the PC.
- **Fixed along the way:** hiding the window at the start deactivated it, and the close queued for that closed the panel
  that opened right after (0.2 s after every start without `--background`, also in 0.1.0). Losing the focus now only
  counts while the panel is open.

---

## ADR-014 — Media controls through Windows, not Spotify's API

**Status:** accepted (2026-12-22, requested by the owner)

- **`GlobalSystemMediaTransportControlsSessionManager`** (Windows.Media.Control) works with Spotify, browsers and every other
  player that reports to Windows, without a sign-in or network. It is part of the `windows` crate already in use (one more
  feature, no new dependency) and needs no `unsafe`.
- **Spotify's Web API was dropped:** its free tier allows five users per app and the other one needs a registered,
  verified business (December 2026).
- **"Spotify only"** picks the session by its app id: `Spotify.exe` or the Microsoft Store package.
- Microsoft lists a `globalMediaControl` capability for packaged apps; without a package, access was granted on Windows 11.
- **Looking twice a second while the panel is open** instead of event handlers: nothing runs while Beeline is hidden, and
  every call has a time limit, so a player that hangs can't hold it up.
- **Covers** are decoded and scaled by Windows (`BitmapDecoder`) on the media thread, for a new song and for three seconds after
  it, because players often send the title before its cover. Each is scaled twice, for the closed and the opened row, and
  the corners are rounded in the picture.
- **The timeline** is read with everything else, but players only say now and then where they are. In between, the position is
  worked out from the time since, 20 times a second and only while the panel is open. The renderer draws whole pixels, so the
  end of the line is a partly transparent pixel and the handle a gradient: both can stand between two pixels and glide. A drag sends one jump, when it is let go;
  the panel shows it at once and takes it back if the player refuses.
- **The volume** goes through Core Audio (`IAudioEndpointVolume` of the default device), not through made-up presses of the
  volume keys. Windows doesn't show its own volume popup for that, so the song's row shows the level.
- **The living timeline** needs only `IAudioMeterInformation`, the peak level Windows keeps for its own volume mixer, 30 times a
  second while the opened song plays. Bars for low and high tones would have meant capturing the sound itself
  (WASAPI loopback). The level includes the sounds of other apps.
- **The cover glow** is an elliptical gradient of the panel itself, so its corners follow the panel while it resizes. Its two
  colors come from the cover: pixels grouped by hue, colorful ones counting more, dark ones lifted so they show. This is the
  one place where the interface takes on a color, and it is the song's, not an accent of Beeline.
- Tried with a silent test player. The buttons were **not** tried with Spotify itself.

## ADR-015 — The volume mixer

- **Core Audio sessions** (`IAudioSessionManager2`, `ISimpleAudioVolume`), the same levels Windows' own volume mixer shows.
  No new dependency; one more feature of the `windows` crate, to tell packaged apps apart.
- **One bar per app**, not per session: sessions are joined by the app's id, or by the path of its program. Joining by
  folder would also join games with their launcher, so a separate helper program keeps its own bar.
- **All outputs are looked at**, since Windows lets each app play on its own one. The first bar is the default output.
- **Looking twice a second** instead of event handlers, on a thread that ends with the mixer: nothing runs while it is closed.
  Changes are numbered, so a level read before the last change can't move a bar back under the mouse.
- **The song's app** is found through the id its player reports to Windows. Some report an app id, others only a program name,
  so both are compared, then the program behind the Start menu entry with that id.
- **A mixing desk** was chosen from three mockups. The renderer clips to rectangles only, so the level is a whole rounded bar
  cut off by a rectangle.
- **Dragging the row** belongs to one area behind all bars, which stays in place while they move over it. A drag inside a bar
  sets its volume, so the row is dragged beside the bars.
- **The introduction shows a made-up mixer**, not the real one: it moves by itself, and real volumes must not.
- Measured (release, December 2026, 7 apps): first levels 0.19–0.23 s after opening, nearly all of it for icons and names.
- Tried with a silent test program: volume and mute changed and were put back, every other level stayed as it was.

## ADR-016 — The speed test

- **LibreSpeed's public servers**: open source, no key, and its own command-line tool offers the same list to everyone.
- **Not Cloudflare**, which was tried first: its test servers are now a service in private beta that wants a token from a
  server of the app's maker, and without one they refused for an hour after about eight tests (December 2026).
- **Not M-Lab**: it keeps the IP addresses of the tests, too much for a test that starts by itself.
- **The nearest server** is the one that accepts a connection first; it is used only if it also sends data, since some
  servers of the list don't. The list is read as untrusted: only HTTPS on the usual port, names and paths of plain
  characters, no redirects, and no server whose address is on this PC or in its own network.
- **The ping** is the time a bare connection takes. Timing a request gave 25 ms where Windows' `ping` says 3 ms, because
  the server's own work counts too.
- **Four connections** for up to five seconds each way, and the first second doesn't count. A fast line is done after 2.5 s,
  which halved the data: about 320 MB at 500 Mbps instead of 620 MB, with results within 3 % of each other.
- **WinHTTP** does the transfers, as for the exchange rates: no new dependency, and Windows' proxy settings apply. Only the
  ping goes around a proxy; choosing a server needs it, so behind a proxy that blocks direct connections there is no test.
- **The introduction shows a made-up test**: a real one would use data nobody asked for.

---

## ADR-017 — The Windows key over Task Manager, and letters that beep

**Status:** accepted (2026-12-30)

- **Windows key over an elevated window.** Windows hides those keys from Beeline on purpose. Running elevated or asking
  for `uiAccess` (needs a certificate and an installation for all users) is out, so the key itself stays unseen.
  Instead Beeline watches which window is in front (`SetWinEventHook`, `EVENT_SYSTEM_FOREGROUND`, nothing is loaded into
  other programs). When the Start menu follows an elevated window within half a second, the panel opens in its place.
  Not while Windows or Ctrl is held (Win+S, Ctrl+Esc) or the mouse is on the taskbar (a click on Start).
  Not chosen: `RegisterHotKey` with the Windows key alone. It can be registered, but it acts on the press, before it is
  known whether a shortcut like Win+E follows.
- **An error sound with each letter.** The likely cause, not reproduced: Windows lets a program come to the front only
  while the last input was its own. The hook's injected keys count as that, but a mouse movement before the panel opens
  takes it away, more easily when the PC is busy after starting. The panel then showed without the keyboard, and the
  letters went to the desktop or taskbar, which beep. The result was only written to the debug output. Now it is checked,
  Beeline injects an empty mouse input and asks again, up to ten more times, and the log says when that was needed.
- Tested: Task Manager is recognised as elevated and its window events arrive; the decision with real windows and made-up
  events. Not tested by a program, as it would take the focus from the owner: the real key over Task Manager.

---

## ADR-018: Optional Spotify connection

**Status:** accepted (2026-12-31)

- **Windows media controls stay the default** (ADR-014): no account and no network are needed for basic playback
  controls, timeline, cover glow and mixer. Searching songs, browsing playlists, seeing "Up next" and saving tracks to
  Liked Songs need Spotify's Web API, so the Spotify connection is opt-in and sends nothing until connected.
- **Each user brings their own Spotify app.** In Spotify's development mode an app is limited to five users and
  requires Spotify Premium. Shipping a shared Beeline app for everyone would require Extended Quota Mode, which
  Spotify restricts to registered commercial organisations
  ([Spotify quota modes](https://developer.spotify.com/documentation/web-api/concepts/quota-modes)). Having each user
  create an app in Spotify's Dashboard and paste its Client ID keeps Beeline open source and server-free, with each
  user holding their own quota and account access.
- **PKCE without a client secret.** Beeline is a local, open-source desktop app with no server behind it, so a client
  secret cannot stay secret. Sign-in uses Authorization Code with PKCE (`S256`): each attempt generates a fresh 64-byte
  random verifier and 24-byte `state` via Windows BCrypt (`BCryptGenRandom`) and hashes the verifier with BCrypt
  SHA-256 (`BCryptHash`). Only the public 32-hex-digit Client ID is saved in `config.toml`.
- **One registered address, random loopback port.** The user registers `http://127.0.0.1:8000/callback` once in
  Spotify's Dashboard, while `beeline-sign-in` binds `127.0.0.1:0` to pick any free ephemeral port and passes that
  exact `http://127.0.0.1:<port>/callback` to both `/authorize` and `/api/token`. Under RFC 8252 and Spotify's
  loopback redirect URI rules
  ([Spotify redirect URIs](https://developer.spotify.com/documentation/web-api/concepts/redirect_uri)), loopback IP
  literals match regardless of port. This prevents port-8000 conflicts with other local tools while keeping setup to a
  single address to copy. The listener accepts only `GET /callback` with a constant-time matching `state`, answers
  unrelated browser requests (such as `/favicon.ico`) with 404, times out after five minutes and closes right after
  answering the browser.
- **Refresh token encrypted with DPAPI.** `%LOCALAPPDATA%\Beeline\spotify.dat` stores the Client ID and refresh token
  encrypted for the signed-in Windows user with `CryptProtectData` (`CRYPTPROTECT_UI_FORBIDDEN`). DPAPI and BCrypt
  are built into Windows (`Win32_Security_Cryptography` in `windows`), so no third-party cryptography or keyring crate
  is needed. Decrypted buffers and `HttpClient` header buffers are wiped on drop, redirects/cookies/auto-auth are off
  on `HttpClient`, and the access token stays in memory only.
- **Exceptions to Beeline's design rules for Spotify's marks.** Beeline's own UI is monochrome with 16 px / 24 px
  radii and no accent colour, but Spotify's design guidelines
  ([Spotify design guidelines](https://developer.spotify.com/documentation/design)) require specific marks and artwork
  treatment: Spotify's white logo (at least 70 px wide, drawn at 84 × 23 px and linking back to Spotify), Spotify's
  circled plus and `#1abc54` green circled check mark for Liked Songs (instead of a heart or a monochrome icon), and
  4 px / 8 px corners on small / large covers with nothing drawn over the artwork (the selection ring sits outside the
  cover). One exception, by the owner's choice: the opened song shows "Up next" without the logo, although Spotify asks
  for it next to its content. These marks live in `crates/beeline/ui/spotify_marks.slint` and belong to Spotify.
- **Playlists by last play.** Spotify lists playlists in the library's order, without a date. The worker puts together
  what plays now, the last 50 songs (`recently-played`, permission `user-read-recently-played`) and its own list from
  earlier, kept in `spotify.dat` because 50 songs are only a few hours. Connections made before this permission was
  added get a refusal for that one request; then only the other two count until the user connects again.
- **What was given up.**
  - One-click sign-in: setup takes three steps in Spotify's Dashboard because of Spotify's quota rules.
  - Free-tier playback control: Spotify's Web API requires Premium for playback commands.
  - Deep library browsing, queue editing or offline caching: search returns up to 5 tracks and 5 playlists (at most
    6 rows shown), playlists cap at 20, "Up next" caps at 3, and all Spotify content is dropped when the panel closes.
  - Queue matching compares Windows' current track title against Spotify's `/v1/me/player/queue` (up to 4 tries at
    900 ms), so if Spotify plays on another device or titles differ, the plus and "Up next" stay hidden.
- **Verification status.** `beeline-spotify` (PKCE, callback parsing, API requests, JSON parsing, device selection,
  hostile image URL rejection, error mapping), `beeline-platform` (`HttpClient`, `secrets`, `decode_picture`,
  `open_spotify`, `computer_name`), `config`, `layout` and the local loopback server are covered by unit tests. The
  HTTPS client was tried on Spotify's servers with made-up keys. With a real account, signing in, "Up next", covers and the liked state were seen working (2026-12-31); the order of playlists and jumping in "Up next" were tried with made-up answers only.
