# Apple Music Rich Presence for Windows

![Version](https://img.shields.io/badge/Version-1.0-FA243C)
![Rust](https://img.shields.io/badge/Rust-2024%20Edition-orange?logo=rust)
![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%7C%2011-0078D6?logo=windows)
![Discord](https://img.shields.io/badge/Discord-Rich%20Presence-5865F2?logo=discord&logoColor=white)

A lightweight Windows desktop application written in **Rust** that displays a Spotify-like Discord Rich Presence for the modern **Apple Music** app (Microsoft Store), complete with an on-demand **WebView2 + HeroUI v3** dashboard that uses **0 MB of RAM when closed**.

---

## Features

- **Spotify-like Discord Status**: displays *"Listening to Apple Music"* (`ActivityType::Listening`) with track title, artist, album hover text, high-resolution cover art, live progress bar, clickable track link, and an optional **Listen on Apple Music** button.
- **On-Demand WebView2 Dashboard (`HeroUI v3`)**:
  - Runs as a separate `--gui` subprocess inside a fixed `904 × 400` frameless Win32 DWM window (rounded corners, drop shadow, custom titlebar with Minimize/Close controls). Closing the window terminates the subprocess so Windows releases 100% of WebView2 memory.
  - **Dark (`#343434` / ivory)** and **Light (ivory / `#343434`)** themes with a 300ms full-window crossfade transition.
  - **Now Playing**: dynamic liquid mesh backdrop extracted from album artwork, hover cover download at up to `3000×3000` via a native Win32 Save File dialog, clickable Apple Music links (`musics://` via `ShellExecuteW`), and `ScrollShadow` horizontal marquee for long titles/artists/albums.
  - **Settings**: organized into **General** (*Start with Windows*, *Enable Rich Presence*, *Skip debounce delay* 0–10s) and **Appearance** (*Theme*, *Status display style*: `Apple Music`, `Artist`, `Track`, `Track - Artist`, *Show "Listen on Apple Music" button*).
  - **Cache & Logs**: live *Cached tracks*, *Disk footprint*, and *Log footprint* stats with one-click *Open Cache Folder*, *Clear Cache*, and *Clear Logs* actions.
- **Native Windows SMTC Detection**: reads playback state and metadata from `AppleInc.AppleMusicWin` via `GlobalSystemMediaTransportControls` (`windows` crate), normalizing Apple Music's `Artist — Album` formatting automatically.
- **High-Res Artwork & Links (iTunes API)**: queries `https://itunes.apple.com/search` and falls back to relational artist lookups (`https://itunes.apple.com/lookup?id=<artistId>&entity=song`) to handle collaborations, `- Single` / `- EP` suffixes, and search index gaps, capturing track, artist, and album Apple Music URLs and upgrading covers to `600×600` (and up to `3000×3000` on manual download).
- **Persistent Cache & 7-Day Rolling File Logs**:
  - Metadata cache stored in `%LOCALAPPDATA%\apple-music-rich-presence\itunes_cache.json` with atomic writes and differentiated TTLs (**30 days** for matches, **6 hours** for misses).
  - Daily UTC log files (`YYYY-MM-DD.log`) stored in `%LOCALAPPDATA%\apple-music-rich-presence\logs\` with automatic 7-day retention pruning.
- **Accurate Progress Bar**: uses the real SMTC timeline when exposed by Apple Music and falls back to iTunes track duration with pause/resume elapsed-time tracking.
- **Smooth Discord Sync**:
  - Configurable trailing debounce (default **2 seconds**) + **16-second global cooldown** (`max(last_change + debounce, last_send + 16s)`): skips intermediate tracks during rapid skipping and prevents Discord Desktop's silent ~15s `SET_ACTIVITY` drops.
  - **Named Pipe response draining & auto-reconnect**: reads every IPC acknowledgement frame (handling `PING`/`PONG` and errors) to keep Windows' Named Pipe buffer healthy and reconnects cleanly if Discord restarts.
  - **Spotify-style pause & instant disable**: clears your Rich Presence when paused/stopped and disconnects IPC immediately when Rich Presence is toggled off.
- **Windows System Tray & Single-Binary Packaging**:
  - Unified custom squircle icon embedded into the `.exe` (`build.rs` + `assets/app.rc`), System Tray, window chrome, and titlebar.
  - Console-free execution in `--release` builds (`windows_subsystem = "windows"`) with **static MSVC CRT** (`+crt-static`) and LTO/stripped release profile for portable distribution without requiring the Visual C++ Redistributable.
  - Single-instance Mutex guard preventing duplicate processes.
  - Optional **Start with Windows** via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (no admin rights required).

---

## Architecture

| Path | Responsibility |
| --- | --- |
| `src/main.rs` | Entry point, CLI flag parsing, System Tray host, and 500ms background worker loop |
| `src/gui/mod.rs` | On-demand `--gui` WebView2 window (`wry` + `tao`), frameless Win32 DWM chrome, `amrp://` asset protocol, `/cover-thumb` proxy, and `3000×3000` cover download dialog |
| `src/ui_bridge.rs` | Per-session token-authenticated loopback JSON bridge between the daemon and GUI plus `musics://` launcher |
| `src/media.rs` | Windows SMTC reader, Apple Music session filtering, artist/album normalization, timeline parsing |
| `src/itunes.rs` | Multi-stage iTunes Search & Artist Lookup client with track scoring, artist/album URLs, and artwork upgrade |
| `src/cache.rs` | Persistent JSON metadata cache with TTL expiration, atomic saves, and clear support |
| `src/logger.rs` | Daily UTC rolling file logger (`YYYY-MM-DD.log`) with 7-day retention pruning and folder size stats |
| `src/discord.rs` | Discord IPC client (`discord-rich-presence`), 4 status display styles, instant disconnect, and `PresenceScheduler` |
| `src/tray.rs` | Native Win32 message loop, embedded app icon, tooltip, and tray context menu |
| `src/autostart.rs` | Per-user Windows Registry auto-start toggle (`HKCU\...\Run`) |
| `src/instance.rs` | Named Win32 Mutex guard enforcing a single running tray daemon and GUI window |
| `src/config.rs` | `DISCORD_APP_ID` loader (`.env` / env var / default) and persistent `config.toml` preferences |
| `build.rs` | Auto-discovers Windows SDK `rc.exe` to embed `assets/icon.ico` into the `.exe` |
| `ui/` | Embedded frontend built with **React 19**, **HeroUI v3**, **Tailwind CSS v4**, **Vite**, and **TypeScript** |

---

## Prerequisites

### Running the app
- **Windows 10 / 11**
- **Microsoft Edge WebView2 Runtime** (preinstalled on Windows 11 and modern Windows 10)
- **Apple Music** (modern Microsoft Store app)
- **Discord Desktop** (with *"Share my detected activity"* enabled in *User Settings → Activity Privacy*)

### Building from source
- **Rust** toolchain (`stable-x86_64-pc-windows-msvc` via `rustup`/`cargo`)
- **Microsoft Visual Studio C++ Build Tools** with the *"Desktop development with C++"* workload (MSVC v143 + Windows 10/11 SDK)
- **Node.js (20+)** (only needed when rebuilding `ui/dist/` after frontend changes)

---

## Quick Start

```powershell
# Clone the repository
git clone https://github.com/lorenzoferraradev/apple-music-rich-presence.git
cd apple-music-rich-presence

# (Optional) Rebuild the embedded HeroUI v3 frontend
cd ui
npm ci
npm run build
cd ..

# Run in development mode (console logs + System Tray icon)
cargo run

# Run in release mode (silent background app, System Tray only)
cargo run --release

# Build an optimized, statically linked portable binary
cargo build --release

# Run the unit test suite (61 tests)
cargo test
```

The release executable is output to `target\release\apple-music-rich-presence.exe` with the frontend bundle and icon already embedded.

---

## Configuration & Storage

The Discord Application ID is resolved in the following priority order:

1. `DISCORD_APP_ID` environment variable
2. `.env` in the current working directory
3. `.env` next to the executable (`<exe_dir>\.env`)
4. `%APPDATA%\apple-music-rich-presence\.env`
5. Built-in public default (`1587235439662866577`)

To use your own Discord Developer Portal application, copy `.env.example` to `.env` (already excluded from Git) and set `DISCORD_APP_ID`:

```env
DISCORD_APP_ID=your_discord_application_id_here
```

Local application files:

| File / Folder | Purpose |
| --- | --- |
| `%APPDATA%\apple-music-rich-presence\config.toml` | Persistent user settings (theme, display style, debounce, button toggle, enabled state) |
| `%LOCALAPPDATA%\apple-music-rich-presence\itunes_cache.json` | Cached iTunes metadata and artwork URLs |
| `%LOCALAPPDATA%\apple-music-rich-presence\logs\` | Daily UTC rolling log files (`YYYY-MM-DD.log`, 7-day retention) |

---

## CLI Options

| Command | Description |
| --- | --- |
| `apple-music-rich-presence` | Default mode: runs in the Windows System Tray with background monitoring |
| `--gui` | Internal flag used by the tray daemon to launch the on-demand WebView2 dashboard subprocess |
| `--no-tray` | Runs the live sync loop directly in the console without a tray icon |
| `--once` | Prints active SMTC sessions, current Apple Music track, and resolved metadata, then exits (no Discord changes) |
| `--lookup <title> <artist> [album]` | Queries the iTunes API / local cache directly for a single track and prints the result |
| `--debug` | Enables verbose logging (raw Discord IPC JSON replies and SMTC timeline updates) |

---

## System Tray Menu

Left-click the tray icon near the Windows clock to open the dashboard, or right-click to access:

- **Open Dashboard**: launches the on-demand WebView2 dashboard
- **Now playing**: current playback state, title, and artist
- **Discord**: live connection state (`Connected`, `Waiting for Discord...`, or `Paused (disabled)`)
- **Enable Rich Presence**: pauses RPC and clears Discord status immediately without closing the app
- **Start with Windows**: toggles automatic startup on login
- **Open Cache Folder**: opens `%LOCALAPPDATA%\apple-music-rich-presence` in File Explorer
- **Clear Metadata Cache**: removes cached entries and re-fetches the active track
- **Quit**: clears Discord Rich Presence and exits cleanly

---

## Notes & Known Discord Limits

- **Discord's ~15s presence cooldown**: all third-party Discord IPC apps share Discord Desktop's internal rate limit of roughly one `SET_ACTIVITY` update every 15 seconds. Normal track listening updates immediately after the configured debounce (default 2s); rapid skipping coalesces cleanly and publishes the final track as soon as the 16-second window opens.
- **Self-clicking buttons**: Discord does not allow clicking your own Rich Presence buttons. Other users see and can click **Listen on Apple Music** (or click the track title/artwork).

---

## Roadmap

- [x] Set up the base Rust project (`Cargo.toml`, `src/main.rs`) and verify the first build
- [x] Read the Apple Music session via Windows SMTC (title, artist, album, playback state, and timeline)
- [x] Fetch metadata, artwork, and links via the iTunes Search API with local caching
- [x] Integrate Discord Rich Presence over IPC (`ActivityType::Listening`, progress bar, and button)
- [x] Add the Windows System Tray, configuration management, and optional auto-start
- [x] On-demand HeroUI v3 WebView2 dashboard (`--gui`), persistent TOML settings, and 7-day rolling logs
- [x] Custom `.exe` / tray / window icon embedding (`build.rs`) and optimized static-CRT release build (`v1.0`)
- [ ] Optional: Windows installer (Inno Setup / NSIS), code signing, and GitHub Actions release pipeline
