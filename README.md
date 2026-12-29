# Apple Music Rich Presence for Windows

![Rust](https://img.shields.io/badge/Rust-2024%20Edition-orange?logo=rust)
![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%7C%2011-0078D6?logo=windows)
![Discord](https://img.shields.io/badge/Discord-Rich%20Presence-5865F2?logo=discord&logoColor=white)

A lightweight Windows desktop application written in **Rust** that displays a Spotify-like Discord Rich Presence for the modern **Apple Music** app (Microsoft Store): *"Listening to Apple Music"* (`ActivityType::Listening`, `StatusDisplayType::Name`) with track title, artist, album, high-resolution artwork, live progress bar, and a clickable Apple Music link button.

---

## Features

- **Spotify-like Discord Status**: displays *"Listening to Apple Music"* with title, artist, album hover text, cover art, clickable track link, and a **Listen on Apple Music** button.
- **Native Windows SMTC Detection**: reads playback state and metadata from `AppleInc.AppleMusicWin` via `GlobalSystemMediaTransportControls` (`windows` crate), normalizing Apple Music's `Artist — Album` formatting automatically.
- **High-Res Artwork & Links (iTunes API)**: queries `https://itunes.apple.com/search` and falls back to relational artist lookups (`https://itunes.apple.com/lookup?id=<artistId>&entity=song`) to handle collaborations, `- Single` / `- EP` suffixes, and search index gaps, upgrading covers to `600×600`.
- **Persistent Local Cache**: stores lookup results in `%LOCALAPPDATA%\apple-music-rich-presence\itunes_cache.json` with atomic writes and differentiated TTLs (**30 days** for matches, **6 hours** for misses).
- **Accurate Progress Bar**: uses the real SMTC timeline when exposed by Apple Music and falls back to iTunes track duration with pause/resume elapsed-time tracking.
- **Smooth Discord Sync**:
  - **2-second trailing debounce + 16-second global cooldown** (`max(last_change + 2s, last_send + 16s)`): skips intermediate tracks during rapid skipping and prevents Discord Desktop's silent ~15s `SET_ACTIVITY` drops.
  - **Named Pipe response draining & auto-reconnect**: reads every IPC acknowledgement frame (handling `PING`/`PONG` and errors) to keep Windows' Named Pipe buffer healthy and reconnects cleanly if Discord restarts.
  - **Spotify-style pause behavior**: clears your Rich Presence when playback is paused, stopped, or closed.
- **Windows System Tray & Background UX**:
  - Built-in Apple Music–inspired tray icon with live tooltip and context menu.
  - Console-free GUI execution in `--release` builds (`windows_subsystem = "windows"`).
  - Single-instance Mutex guard preventing duplicate processes.
  - Optional **Start with Windows** via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (no admin rights required).

---

## Architecture

| Module | Responsibility |
| --- | --- |
| `src/main.rs` | Entry point, CLI flag parsing, System Tray host, and 500ms background worker loop |
| `src/media.rs` | Windows SMTC reader, Apple Music session filtering, artist/album normalization, timeline parsing |
| `src/itunes.rs` | Multi-stage iTunes Search & Artist Lookup client with track scoring and `600×600` artwork upgrade |
| `src/cache.rs` | Persistent JSON metadata cache with TTL expiration, atomic saves, and clear support |
| `src/discord.rs` | Discord IPC client (`discord-rich-presence`), response draining, payload sanitization, and `PresenceScheduler` |
| `src/tray.rs` | Native Win32 message loop, generated 32×32 RGBA icon, tooltip, and tray context menu |
| `src/autostart.rs` | Per-user Windows Registry auto-start toggle (`HKCU\...\Run`) |
| `src/instance.rs` | Named Win32 Mutex guard enforcing a single running tray instance |
| `src/config.rs` | `DISCORD_APP_ID` loader with multi-path `.env` lookup and built-in public default |

---

## Prerequisites

- **Windows 10 / 11**
- **Apple Music** (modern Microsoft Store app)
- **Discord Desktop** (with *"Share my detected activity"* enabled in *User Settings → Activity Privacy*)
- **To build from source**:
  - **Rust** toolchain (`stable-x86_64-pc-windows-msvc` via `rustup`/`cargo`)
  - **Microsoft Visual Studio C++ Build Tools** with the *"Desktop development with C++"* workload (MSVC v143 + Windows 10/11 SDK)

---

## Quick Start

```powershell
# Clone the repository
git clone https://github.com/lorenzoferraradev/apple-music-rich-presence.git
cd apple-music-rich-presence

# Run in development mode (console logs + System Tray icon)
cargo run

# Run in release mode (silent background app, System Tray only)
cargo run --release

# Build an optimized binary without running it
cargo build --release

# Run the unit test suite (42 tests)
cargo test
```

---

## Configuration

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

Metadata cache is stored at:

```text
%LOCALAPPDATA%\apple-music-rich-presence\itunes_cache.json
```

---

## CLI Options

| Command | Description |
| --- | --- |
| `apple-music-rich-presence` | Default mode: runs in the Windows System Tray with background monitoring |
| `--no-tray` | Runs the live sync loop directly in the console without a tray icon |
| `--once` | Prints active SMTC sessions, current Apple Music track, and resolved metadata, then exits (no Discord changes) |
| `--lookup <title> <artist> [album]` | Queries the iTunes API / local cache directly for a single track and prints the result |
| `--debug` | Enables verbose logging (raw Discord IPC JSON replies and SMTC timeline updates) |

---

## System Tray Menu

Right-click the tray icon near the Windows clock to access:

- **Now playing**: current playback state, title, and artist
- **Discord**: live connection state (`Connected`, `Waiting for Discord...`, or `Paused (disabled)`)
- **Enable Rich Presence**: pauses RPC and clears Discord status without closing the app
- **Start with Windows**: toggles automatic startup on login
- **Open Cache Folder**: opens `%LOCALAPPDATA%\apple-music-rich-presence` in File Explorer
- **Clear Metadata Cache**: removes cached entries and re-fetches the active track
- **Quit**: clears Discord Rich Presence and exits cleanly

---

## Notes & Known Discord Limits

- **Discord's ~15s presence cooldown**: all third-party Discord IPC apps share Discord Desktop's internal rate limit of roughly one `SET_ACTIVITY` update every 15 seconds. Normal track listening updates immediately after the 2-second debounce; rapid skipping coalesces cleanly and publishes the final track as soon as the 16-second window opens.
- **Self-clicking buttons**: Discord does not allow clicking your own Rich Presence buttons. Other users see and can click **Listen on Apple Music** (or click the track title/artwork).

---

## Roadmap

- [x] Set up the base Rust project (`Cargo.toml`, `src/main.rs`) and verify the first build
- [x] Read the Apple Music session via Windows SMTC (title, artist, album, playback state, and timeline)
- [x] Fetch metadata, artwork, and links via the iTunes Search API with local caching
- [x] Integrate Discord Rich Presence over IPC (`ActivityType::Listening`, progress bar, and button)
- [x] Add the Windows System Tray, configuration management, and optional auto-start
- [ ] Optional: release packaging, `.exe` icon embedding (`build.rs`), and Windows installer
