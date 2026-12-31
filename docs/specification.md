# Beeline — Specification (v1)

Status: **draft for approval** (Phase 1 deliverable). Agreed with the project owner on 2026-12-20.

Beeline is a minimalist, very fast Windows 11 launcher inspired by macOS Spotlight:
press the Windows key, type, press Enter. It also calculates and converts currencies inline.

Principles: minimalism, speed, simplicity, consistency, fluid motion, reliability.
A small application that works exceptionally well beats a large unfinished one.

## 1. Invocation

| Requirement | Decision |
|---|---|
| Primary trigger | **Lone tap of the Windows key** via a documented low-level keyboard hook (`WH_KEYBOARD_LL`). No registry or policy changes. |
| Win+combos | Always untouched (Win+E, Win+L, Win+Shift+S, …). |
| Start menu | Still opens by clicking the Start button, with Ctrl+Esc, and whenever Beeline can't act (see limits). |
| Fallback shortcut | **Alt+Space**, configurable; Beeline warns if it is already registered by another app. |
| Pause | Tray menu item to temporarily disable the Win-key takeover. |
| Known limits | Elevated foreground windows, such as Task Manager, bypass the hook (UIPI) → the Start menu opens and Beeline takes its place right away, so Start may flash; with the mouse on the taskbar Start stays, as after a click on it. Secure desktop (UAC, lock screen) unaffected. Some anti-cheat software dislikes hooks. |
| Keyboard focus | Checked every time the panel opens. If Windows refuses it, Beeline asks again for 0.3 s and notes it in the log. |
| Failure | If the hook can't be installed or is removed by Windows, Beeline keeps working via the fallback shortcut and reinstalls the hook (watchdog). |

## 2. Search interface

- Compact, centered panel on the **primary monitor**, appears instantly, focused, ready to type.
- Keyboard: ↑/↓ select, Enter launch, Ctrl+Shift+Enter run as admin, Esc close.
- Closes on Esc, on launch, and when it loses focus (click outside).
- Results update on every keystroke with no debounce for local sources.
- Visuals: see §7.

## 3. Search sources (v1)

1. **Installed applications** — the same set the Start menu shows (`shell:AppsFolder`: Win32 shortcuts + Store/MSIX apps) without its links to websites (`http`/`https`) and help or document files (such as `.chm`, `.pdf`, `.txt`); game links such as `steam://` stay. Cached on disk and refreshed when Start Menu folders or packages change.
2. **Windows Settings pages** — a curated built-in list of `ms-settings:` URIs with names and keywords (Windows has no supported API to enumerate them).

3. **Shut down and Restart** (also found as "power off", "reboot" …).
4. **Timers** (`timer 10m`), see below.
5. **Media buttons** (`play`, `pause`, `next`, `previous`), see below.
6. **Spotify** (`Spotify playlists` opens the playlists view or setup steps; `play <song>` searches Spotify once connected), see below.

Not in v1: files, folders, web search, other system commands.

**Ranking:** forgiving fuzzy matching (prefix, word-start, acronym, subsequence, small typos) blended with **local launch history** (frequency + recency, stored only on this PC, clearable).

## 4. Launching

- Normal launch: `ShellExecuteEx` on the app's `shell:AppsFolder` item (Win32 and packaged apps alike).
- **Run as administrator:** Ctrl+Shift+Enter, or a shield action on the selected result. Uses `ShellExecuteEx` with the `runas` verb; Windows always shows its UAC prompt. Offered exactly when Windows itself offers it in the app's context menu (most Store apps can't be elevated; Windows Terminal can). See ADR-007.
- Beeline itself never runs elevated and never bypasses UAC.
- UAC cancellation is a silent no-op; launch failures show a short, human-readable message (no stack traces).

### Shut down and restart

- The first Enter (or click) shows "Press Enter again to shut down" under the result; a second one carries it out. Typing, Esc or closing the panel takes it back.
- Holding Enter down counts as one press, and a second click within half a second is ignored (double-click).
- Never forced: Windows asks apps to close, and one with unsaved work can hold it up. While someone else is signed in Windows refuses, and Beeline says so.
- Not recorded in the launch history, so it never climbs to the top by itself.

### Timers

- `timer 10m`, `timer 30s`, `timer 10h`, `timer 1h 30m`, up to 99 hours. The row shows when it ends; Enter starts it and closes the panel.
- `timer` lists the running ones with the time left; Enter cancels the selected one.
- While any run, a slim row under the search field shows the time left whenever the panel is open, also above results: a single timer with its length, several side by side (up to five, then "and 2 more"). A click opens the list. The calculator, the settings and the introduction don't show it.
- At the end: a tray notification and the alarm sound set in Windows, once.
- Kept while Beeline runs, not written to disk: quitting Beeline or restarting the PC ends them.

### Media controls

- A row under the empty search field shows the cover, song and artist that is playing or paused (a note if the player sends no cover; wide video pictures are cropped to their middle), with previous, pause and next (only the buttons its player offers). It goes away while something is typed, so results never move because of a song; running timers stay above it. A thin line along the bottom edge shows how far the song is.
- **A click on the song** opens it in place: a bigger cover, the album, the times, a timeline to drag or click, and shuffle and repeat (off, the whole list, this song) if its player offers them. Another click or Esc closes it again; a second Esc closes the panel. Typing hides it, and the panel always opens with it closed.
- `play`, `pause`, `next` (or `skip`) and `previous` find the same buttons; Enter presses one and closes the panel. They only show while they can do something, and are not recorded in the launch history.
- **Cover glow**: a soft light behind the song in the two main colors of its cover, strongest at the cover and gone towards the end of the search text. It goes away with the row, and a song without a cover has none. The setting "Cover glow" turns it off.
- **Setting "Media controls"**: *System-wide* (default; the player Windows treats as the current one), *Spotify only* (the Spotify app; its web player counts as the browser) or *Off*.
- Through Windows' own media controls: no account, no network. Read only while the panel is open. Titles and covers stay in memory, never logged, saved or sent.
- **Living timeline**: while the opened song plays, the played part of its timeline is a soft wave that rises and sinks with the loudness of the PC, compared with the last few seconds, so quiet music moves it as much as loud music. It lies flat when the song is paused, and doesn't move when animations are off in Windows. Windows gives Beeline only the loudness, one number; no sound is captured. The setting "Living timeline" turns it off.
- **Scrolling on the song** changes the volume of the PC, 2 % per notch as the volume keys do, up to louder (which also unmutes). The new level stands in for the artist for a moment.
- **A middle click on the song** opens the mixer.
- Without connecting Spotify, there is no song search or like button (Windows has none for likes).

### Spotify

- Optional, off until connected. Nothing is shown and nothing is sent to Spotify until you connect your own Spotify app. Playback control requires Spotify Premium.
- **Connecting:** click **Connect** on the Spotify row in Beeline settings, or open "Spotify playlists" from the search (also `spotify`, `playlists`, `connect spotify`). The setup view lists three steps:
  1. Create an app at `https://developer.spotify.com/dashboard` and choose **Web API**.
  2. Add `http://127.0.0.1:8000/callback` under **Redirect URIs** (**Copy** copies it).
  3. Paste the 32-character Client ID and press **Connect**.
  Beeline opens Spotify's sign-in page in your default browser (PKCE, no client secret; Beeline never sees your password) and runs a one-shot local server on `127.0.0.1` (a free port) for up to five minutes or until cancelled. ↑/↓ (or Tab) move between the three steps, Enter runs the selected step or cancels while waiting, Esc goes back.
- **`play <song>`:** once connected, typing `play` followed by a space and text searches Spotify after a 250 ms pause (up to 5 tracks and 5 playlists requested; up to 6 rows total, keeping at most 2 matching local items first, then songs and room for up to 2 playlists). Songs show their cover, title, artist and length; playlists show their cover, name and song count. Spotify's logo sits at the end of the search field and opens the selected item in Spotify. Enter (or a click) starts playback and closes the panel; pressing Enter while a search is still in flight plays the top result when it arrives. A song plays inside its album when known, so music continues after it. If no Spotify device is active, Beeline picks this PC (by hostname) or another unrestricted device; if none is ready, it opens Spotify and waits up to 20 seconds for one to appear.
- **Opened song (plus and "Up next"):** when connected and the opened song is playing in the Spotify app (and matches what Spotify reports as currently playing), Beeline shows Spotify's circled plus in the song's controls (for tracks, not episodes) and an **Up next** section underneath. Pressing the plus adds or removes the track in Liked Songs (a white circled plus switches to a green circled check mark, with a short confirmation for 2.5 seconds). **Up next** lists up to three upcoming tracks or episodes; clicking one skips forward to it: the rows slide up at once, the old song dims until the new one plays, and the songs after it fade in (without movement if Windows' animation effects are off). Its header also has a **Playlists** button.
- **Playlists view:** opened from **Playlists** in the opened song or by searching `Spotify playlists`. Shows up to 20 of your playlists as covers, the last ones played first, five per row, up to two rows in view at once (scroll with the wheel or arrows). ← → ↑ ↓ choose, Enter (or a click) plays the playlist, Tab turns shuffle on and plays it, Esc goes back. The view stays open; its footer says what starts and plays, or why it doesn't. Spotify's logo in the header opens the selected playlist in Spotify.
- **Disconnecting:** click **Disconnect** on the Spotify row in Beeline settings. Beeline deletes `%LOCALAPPDATA%\Beeline\spotify.dat`, clears tokens and Spotify data from memory, and stops talking to Spotify. `spotify_client_id` stays in `config.toml` so it is pre-filled if you connect again. Uninstalling Beeline removes both files. Access can also be revoked at `https://www.spotify.com/account/apps/`.
- **Network and stored data:** only after connecting, Beeline talks over HTTPS to `accounts.spotify.com` (sign-in and token refresh), `api.spotify.com` (the text after `play `, playlists, queue, library status and playback commands) and `scdn.co` / `spotifycdn.com` (cover pictures). Search results, queue, playlists and covers stay in memory only and are cleared when the panel closes. `spotify.dat` holds the Client ID, the refresh token and the order in which playlists were played, encrypted by Windows for the signed-in user (DPAPI); the access token stays in memory only. Tokens, songs and typed queries are never logged.

### Mixer

- `mixer` or `volume` in the search opens it, or a middle click anywhere on the song, closed or opened. Esc, "Back to search" or another middle click goes back to where it was opened from.
- "System", the volume of the whole PC, comes first, then the apps that have opened sound, each with its icon, name and level. An app appears and disappears while the mixer is open. All tabs of a browser share one bar, and a program with a separate helper program can have two, as in Windows' own mixer.
- ← → (or Tab) choose, going around at the ends; ↑ ↓ change the volume by 2 %; Enter mutes and unmutes. Changing the volume of a muted app unmutes it. Dragging or clicking a bar and scrolling over it work too.
- From the song, the app playing it is chosen at the start; otherwise, or when that app isn't found, System.
- The chosen bar is white. With more than five apps the row moves sideways to the chosen one, or by dragging it anywhere beside the bars, such as by the icons; System stays in view. A dragged row stays where it was left until something is chosen or changed. A click on an icon or name chooses its app.
- 100 % of an app is the volume of the PC. Windows remembers the levels of the apps; Beeline saves nothing.
- Without apps: "Apps appear here once they play sound." Without an output: "No speakers or headphones are connected."

### Speed test

- `speedtest` or `speed test` in the search starts it as soon as the word is complete. Earlier, "Speed test" is among the results; Enter opens it.
- Shows the ping, the download and the upload, in the order they are measured, with a line for the progress. Speeds are in megabits a second.
- It takes about six seconds on a fast line and up to twelve on a slow one. Underneath it then says which server was used and how much data.
- Enter tests again once it is over. Typing something else, Esc, the settings and closing the panel stop it. Opening the settings also clears the field, so going back doesn't start another test.
- Servers: the public ones of LibreSpeed, the nearest that works. Beeline sends nothing but the test data; the servers see the IP address, as with any website. Results aren't saved.
- Without a connection: "The connection failed. Check your internet." Without a working server: "No test server answers right now. Try again later."

### Introduction

- Shown the first time Beeline opens, until it was on screen for three seconds or was skipped; `tour_seen` in Beeline's settings file remembers it. "How to use Beeline" in the tray menu, or in the search (also `tutorial`), shows it again.
- Ten steps: the keys, search, calculator, conversions, timers and power, speed test, media, Spotify, mixer, settings. The speed test is a made-up example and uses no data. The Spotify step shows made-up songs and asks Spotify nothing. The mixer step shows made-up apps, two of which it turns by itself. The media step shows the song that is playing, or a sample when there is none. The panel types examples into its own field and shows the real results; a caption at the bottom explains them.
- Enter or → goes on, ← back, Esc skips. Nothing shown in it can be opened, copied, started or shut down.
- With Windows' animations off, examples appear at once and the key doesn't move.

## 5. Calculator

Recognized when the input is a valid expression containing at least one operator or function (a lone number is not a calculation).

| Item | Decision |
|---|---|
| Operators | `+ − * / ^ %`, parentheses, unary minus, implicit multiplication (`2(3+4)`, `2pi`) |
| Functions | `sqrt abs round ln log sin cos tan` (more only if requested) |
| Constants | `pi`, `e` |
| Trig units | **Degrees** |
| Percent | Calculator-style: `200 + 10%` = 220, `200 − 10%` = 180, `50% of 80` = 40, `10%` = 0.1 |
| Decimal separator | Both `.` and `,` accepted as decimal point; no thousands separators in input |
| Output format | Windows regional number format |
| Precision | **Exact decimal** arithmetic (`0.1 + 0.2 = 0.3`); f64 only for transcendental functions, rounded for display |
| Errors | Invalid or unfinished syntax → no answer (apps are searched instead). Quiet hints: "Can’t divide by zero", "Result is too large", "No real result" (`sqrt(-1)`, `ln(0)`). `tan(90)` → no answer. Never a crash |
| Large and small numbers | 15 significant digits; from 10¹⁵ or below 10⁻⁹ scientific notation, e.g. `1,2676506 × 10³⁰` |
| Limits | 256 characters, 64 levels of nesting |
| Safety | Hand-written lexer/parser/evaluator; no code execution of any kind |

UI: inline result + copy (Enter copies; the answer reads "Copied"), and a **calculator button shown only when a valid expression is present** (Tab does the same). The button expands the panel into the calculator view: expression editor with a clickable **history tape** and an optional compact keypad. Esc (or "Back to search") returns to the compact search, keeping the expression.

- Copied text uses the regional decimal point without thousands separators (`1234567,5`), so it pastes into spreadsheets and forms.
- In the calculator view a lone number counts as a result (it is often the previous result). Enter or `=` saves `expression = result` to History and continues from the result; a lone number is not saved again. Keypad keys and History items insert at the cursor (replacing a selection).
- History keeps the last 50 calculations while Beeline runs; it is not written to disk. The keypad's shown/hidden state is remembered the same way.

## 6. Currency conversion

| Item | Decision |
|---|---|
| Provider | **Frankfurter** (European Central Bank reference rates): free, no API key, ~30 major currencies, updated on ECB working days |
| Fetching | At most once per day, on a background thread; cached in `rates.json`. A failed download is retried when the panel opens, at most every 15 minutes |
| Staleness | The row under the field shows the rate date ("European Central Bank rate from 21 Dec 2026"); after a failed download saved rates read "Offline. Using saved rates from …" |
| Home currency | **EUR** by default; any of the 30 currencies in Beeline settings |
| Query forms | `10 CZK to USD`, `10 czk in usd`, `10czk usd`, `10 € to $`, `£5 in Kč`, `10 USD` (→ home currency). Codes in any case; symbols before or after the amount: € $ (USD) £ ¥ (JPY) ₹ ₩ ₺ ₪ ₱ R$, Kč/kc, zł/zl, Ft, lei (`kr` is ambiguous and not accepted). `.` or `,` as decimal point. A query in the home currency without a target (`10 EUR`) is a normal search. |
| Display | The answer sits at the end of the field (`= 0,44 USD`, regional format, the target currency's decimals; JPY, KRW, ISK none). The result list is replaced by one row: the rate (`1 CZK = 0,04372 USD`, 4 significant digits), its source and date, and **Swap** |
| Keys | Enter copies the converted amount (number only, regional decimal point, no grouping); Tab swaps |
| Swap | Rewrites the query as `10 USD to CZK` and recalculates instantly; the rate row fades back in (240 ms) |
| Errors | Unsupported code → no currency result. No saved rates: "Loading rates" after 400 ms while the first download runs, then "Exchange rates aren’t available yet" with a wifi-off icon if it fails |

### Units, time zones and number systems

They use the same row, Enter (copy) and Tab (Swap) as currencies, need no internet connection and are read before currencies.

| Item | Decision |
|---|---|
| Length, mass, area, volume, speed, temperature | `10 km to mi`, `72 °F in °C`, `6 ft`. Metric, US and imperial units; a plain gallon, pint, cup or fluid ounce is the US one, `imp gal` the imperial one. Names, abbreviations and `m2`/`m^2`/`sq m` in any case |
| Data | `kB MB GB TB PB` count in 1000, `KiB MiB GiB TiB PiB` in 1024 (what Windows calls KB, MB, GB). `mb` is a megabyte; only the spelling `Mb`, or `Mbit`, is a megabit |
| No target | The usual counterpart: metric ↔ US units, °C ↔ °F, `500 GB` → GiB. One-letter units need a target or `°` (`20 °C`). `6 ft` is feet, `6 Ft` forints |
| Precision | Exact factors; results of up to 10 significant digits in full, longer ones rounded to 7 (whole-number digits always stay) |
| Number systems | `255 to hex`, `0xFF`, `1010 binary to decimal`, `100 to base 7` (2–36), `2026 to roman` (1–3999). Whole numbers up to 64 bits. The second line shows the other common systems |
| Time zones | `15:00 London to Tokyo`, `3pm EST`, `3pm in Tokyo` (3 pm here), `time in Tokyo`. About 110 cities, their countries, common abbreviations and `UTC+5:30`. `EST`, `CET` … have a fixed offset; `ET`, `PT` and cities follow daylight saving time. 12- or 24-hour as set in Windows |

## 7. Visual design (approved 2026-12-20; full tokens in `docs/design-system.md`)

- Dark only. **Acrylic** backdrop, solid fallback when transparency is off or unsupported.
- **No color accent**: selection, focus and highlights use white/neutral tones only.
- Font: **Segoe UI Variable** (Windows 11 system font, not bundled), Display / Text / Small optical sizes.
- **Window corner radius 24 px**, larger than the native 8 px, so Beeline draws its own rounded backdrop and shadow (ADR-006); nested radii scale down from it.
- **Real app icons** in results (extracted via the Shell, cached); Settings pages show the pictogram Windows Settings uses for that page (Segoe Fluent Icons, a system font), white in a neutral tile.
- Motion: opening 300 ms, closing 180 ms, calculator expand 400 ms; typing and keyboard selection are instant; respects the Windows "Animation effects" (reduced motion) setting.
- English UI only; strings kept in one place.
- Design work uses the `/frontend-design` skill throughout.

## 8. Settings, startup, tray

- Tray icon: Open Beeline, Settings, How to use Beeline (the introduction again), Pause Windows key (the same switch as in settings), Quit.
- **Beeline settings** view inside the panel (tray menu, or search "Beeline settings"), styled like the calculator view: back button, eight rows, footer with the version and "Made with Slint". ↑↓ (or Tab) move between rows, Space/Enter switch or act, ←→ change the currency or media source, Esc goes back.
  - *Open with the Windows key* (on by default; Alt+Space always works).
  - *Start with Windows* (off by default).
  - *Home currency* (EUR by default).
  - *Media controls*: System-wide (default), Spotify only or Off.
  - *Spotify*: Connect (opens the three-step setup) or Disconnect once connected.
  - *Cover glow* (on by default).
  - *Living timeline* (on by default).
  - *Check for updates* (on by default; see §9).
- Settings are kept in a human-readable `config.toml` in `%APPDATA%\Beeline\` (including `spotify_client_id`, empty by default; it names the user's Spotify app and is not a secret).
- **Start with Windows** (optional, off until enabled): per-user `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` entry, removed when disabled.
- Single instance: launching Beeline again just shows the panel.
- Caches and local state (index, icons, rates, launch history, update check, `spotify.dat` encrypted with DPAPI while Spotify is connected, logs) live in `%LOCALAPPDATA%\Beeline\`. The log records events only (start, downloads, settings changes, failures), never what was typed, songs or tokens.

## 9. Distribution

- Open source (MIT OR Apache-2.0) on GitHub; per-user installer `Beeline-Setup-<version>.exe` published on GitHub Releases with a `SHA256SUMS.txt`.
- **Website**: a single static page (`website/`, GitHub Pages) that looks and works like the search panel, with the download as its first result. No trackers; it asks GitHub for the newest release.
- **Setup**: installs to `%LOCALAPPDATA%\Programs\Beeline` without administrator rights, adds `Beeline` and `Uninstall Beeline` to the Start menu, starts Beeline. Running a newer setup quits the running copy and replaces it, keeping settings. Adds Beeline to Windows Settings > Apps > Installed apps through the per-user key `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Beeline`, its only registry change (Start with Windows stays a setting). `--silent` for scripted installs.
- **Uninstall** (Start menu or Installed apps): asks first, then quits Beeline and removes the program, the shortcuts, the Run entry, the Installed apps key and Beeline's data in `%LOCALAPPDATA%\Beeline` and `%APPDATA%\Beeline`.
- **Update notice only** (no self-update): one check per day, and one whenever the setting is turned on, against the repository's latest GitHub release (not drafts or pre-releases); "Check for updates" in Beeline settings, on by default. A newer version shows one tray notification (a click opens settings) and a line in the settings footer with "Open release page". The address comes from `repository` in `Cargo.toml`.
- Unsigned for now (SmartScreen warning documented); signing revisited before a wider release.
- Minimum OS: Windows 11 22H2 (build 22621) for the acrylic backdrop API; Windows 11 in general for everything else.

## 10. Performance targets

Measured, not assumed. Baselines from Phase 1 prototypes in `docs/decisions.md`.

| Metric | Target |
|---|---|
| Hotkey → first visible frame | ≤ 50 ms |
| Keystroke → updated results | < 2 ms search time for ~2,000 entries; next frame |
| Cold start → ready | < 300 ms (index loaded from cache) |
| Idle CPU while hidden | ~0 % (no polling timers) |
| Idle memory | < 50 MB working set (prototype: 32 MB) |
| Win-key hook callback | < 1 ms worst case (prototype: 0.5 ms max) |
| Release binary | < 15 MB (prototype: 10 MB) |

## 11. Open decisions

1. **Project licence** — MIT/Apache-2.0 (recommended; Slint used under its royalty-free licence, requires a visible "Made with Slint" attribution, e.g. in About) or GPL-3.0.
2. ~~Search over localized names~~ — resolved in Phase 3: apps are matched by the name Windows shows (now English on the owner's PC); accents are ignored.
