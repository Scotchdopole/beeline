# Beeline

A minimalist, very fast launcher for Windows 11, inspired by macOS Spotlight.
Tap the Windows key, type, press Enter. Beeline also calculates (`25 * (8 + 2)`) and converts currencies (`10 CZK to USD`), units (`10 km to mi`), time zones (`3pm London to Tokyo`) and number systems (`255 to hex`) inline.
It sets timers, controls your music, has a volume slider for each app and tests your internet speed.

You can also connect your own Spotify app (Spotify Premium needed) to search and play songs (`play <song>`), browse your playlists, see what is up next and save tracks to Liked Songs. Without connecting, nothing is sent to Spotify.

**[Download Beeline](https://scotchdopole.github.io/beeline/)** for Windows 11. Free and open source.

<p align="center">
  <img src="docs/screenshots/song.png" width="720" alt="The Beeline search bar with a running timer and the current song: cover, title, buttons and timeline">
</p>
<p align="center">
  <img src="docs/screenshots/apps.png" width="49%" alt="Typing calc finds Calculator">
  <img src="docs/screenshots/money.png" width="49%" alt="100 USD to EUR shows the converted amount and the rate">
  <img src="docs/screenshots/zone.png" width="49%" alt="3pm London to Tokyo shows the time in Tokyo">
  <img src="docs/screenshots/timer.png" width="49%" alt="timer 10m offers a timer for 10 minutes">
  <img src="docs/screenshots/mixer.png" width="49%" alt="The volume mixer: a bar for the system and one for each app with sound">
  <img src="docs/screenshots/speed.png" width="49%" alt="speedtest shows the ping, the download and the upload">
  <img src="docs/screenshots/calculator.png" width="49%" alt="The calculator with keypad and history">
  <img src="docs/screenshots/settings.png" width="49%" alt="Beeline settings">
</p>

## Install

1. Download `Beeline-Setup-<version>.exe` from the [latest release](https://github.com/Scotchdopole/beeline/releases/latest).
2. Run it. Beeline installs for your account only, in `%LOCALAPPDATA%\Programs\Beeline`; no administrator rights are needed.
   The setup isn't code-signed, so Windows SmartScreen may warn the first time: choose **More info → Run anyway** if the file's
   SHA-256 matches `SHA256SUMS.txt` in the same release.
3. Tap the Windows key (or press Alt+Space) and start typing.

To get a newer version, run the newer setup: it replaces the installed copy and keeps your settings.

To remove Beeline, open **Uninstall Beeline** from the Start menu, or use Settings > Apps > Installed apps. It removes the program,
its Start menu shortcuts, its registry entries, and its settings, history and saved exchange rates.

## Using it

| Type | You get |
|---|---|
| `word` | Apps and Windows settings pages; Enter opens, Ctrl+Shift+Enter opens as administrator (Windows asks first) |
| `25 * (8 + 2)`, `sqrt(2)`, `15%` | The answer inline; Enter copies it, Tab opens the calculator |
| `100 USD`, `€50 to CZK`, `10 GBP in JPY` | The converted amount from the European Central Bank's daily rates; Enter copies it, Tab swaps the direction |
| `10 km to mi`, `72 °F in °C`, `500 MB to GiB`, `255 to hex` | The converted value; Enter copies it, Tab swaps |
| `time in Tokyo`, `15:00 London to New York` | The time there, daylight saving time included |
| `timer 10m`, `timer 1h 30m`, `timer` | A timer with an alarm; `timer` alone lists the running ones, Enter cancels. Running timers also show under the search field |
| `play`, `pause`, `next`, `previous` | The buttons of the current media player. With nothing typed, the song shows under the search field; a click on it opens the timeline, shuffle and repeat, scrolling on it changes the volume |
| `play <song>`, `spotify` | Once Spotify is connected: search and play songs or playlists, or browse your playlists (Enter plays, Tab shuffles). The opened song also shows a plus for Liked Songs and what is up next |
| `mixer`, `volume` | The volume of the PC and of each app with sound: ← → choose, ↑ ↓ change, Enter mutes, or use the mouse; drag the icons to see more apps. A middle click on the song opens it too |
| `speedtest` | Tests your internet connection at once: ping, download and upload. Enter tests again |
| `shut down`, `restart` | Asks first; a second Enter confirms |
| `tutorial` | The introduction from the first launch again |
| `Beeline settings` | Windows key on/off, Start with Windows, home currency, media controls (system-wide, Spotify only or off), Spotify (connect or disconnect), cover glow, living timeline, update check |

Esc closes the panel. The tray icon has Open, Settings, How to use Beeline, Pause Windows key and Quit.

The Start menu still opens with Ctrl+Esc or a click on the Start button. Over windows with administrator rights, such as Task Manager,
Windows hides the Windows key from Beeline: the Start menu may flash there before Beeline takes its place.

## Connect Spotify

Connecting Spotify is optional and needs Spotify Premium. Because Spotify limits development apps to five users, each user creates their own app:

1. Open the [Spotify Developer Dashboard](https://developer.spotify.com/dashboard), create an app (any name works) and choose **Web API**.
2. Under **Redirect URIs**, add `http://127.0.0.1:8000/callback` and save.
3. Copy the app's **Client ID**.
4. In Beeline, open **Beeline settings > Spotify > Connect** (or type `spotify`), paste the Client ID, click **Connect** and agree in your browser.

To disconnect later, click **Disconnect** on the Spotify row in Beeline settings. You can also remove access in your [Spotify account](https://www.spotify.com/account/apps/).

## What it touches

- **Files:** `%LOCALAPPDATA%\Programs\Beeline` (the program), `%LOCALAPPDATA%\Beeline` (app list, icons, history, exchange rates, log, and `spotify.dat`, the encrypted Spotify refresh key and playlist order while connected)
  and `%APPDATA%\Beeline\config.toml` (settings, including `spotify_client_id` once entered). Clicking **Disconnect** in settings or uninstalling Beeline deletes `spotify.dat`.
- **Registry:** two per-user entries: the `Uninstall\Beeline` key that lists Beeline in Installed apps, and the `Run` value `Beeline`
  while "Start with Windows" is on.
- **Keyboard:** a keyboard hook notices the Windows key tapped alone. It doesn't record what you type.
- **Windows in front:** Beeline watches which window is in front, only to notice the Start menu over a window with administrator rights.
- **Network:**
  - once a day, exchange rates from `api.frankfurter.dev`;
  - once a day, if "Check for updates" is on, the latest release from GitHub;
  - only when you type `speedtest`, a test with the nearest public server of [LibreSpeed](https://librespeed.org), an open source
    project. The servers see your IP address, and a test on a fast line uses a few hundred megabytes;
  - only after you connect Spotify: `accounts.spotify.com` (sign-in and renewing access), `api.spotify.com` (what you type after `play `, your playlists, what you played last, your queue, Liked Songs status and playback commands) and cover pictures from `scdn.co` and `spotifycdn.com`. Access can be removed at any time in Beeline settings or at [spotify.com/account/apps](https://www.spotify.com/account/apps/).

  Nothing else you type is ever sent anywhere.

## Building from source

Requirements: Windows 11, Rust stable with the `x86_64-pc-windows-msvc` toolchain, Visual Studio 2022 Build Tools (C++ workload).

```powershell
cargo build --release
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

`scripts\package.ps1` builds the installer into `dist\`. Pushing a tag such as `v0.2.0` (matching the version in `Cargo.toml`)
runs `.github/workflows/release.yml`, which checks the code and publishes the installer as a GitHub release.
The download page lives in `website/`; pushing a change to it publishes it through `.github/workflows/website.yml`.

## Documentation

- [Specification](docs/specification.md): what v1 does
- [Architecture](docs/architecture.md): how it is built
- [Decisions](docs/decisions.md): why, with measurements

## Licence

Beeline is available under either the [MIT](LICENSE-MIT) or the [Apache 2.0](LICENSE-APACHE) licence, at your option.

Its interface is built with [Slint](https://slint.dev), used under the Slint Royalty-free Desktop, Mobile, and Web Applications
License, which asks for this badge here and on the download page:

<a href="https://slint.dev">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg">
    <img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="48">
  </picture>
</a>

Beeline is not made or endorsed by Spotify, and Spotify's name, logo and marks belong to Spotify.
