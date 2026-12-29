# Apple Music Rich Presence for Windows

A lightweight Windows desktop application, written in **Rust**, that displays a Discord Rich Presence for **Apple Music** (the modern Microsoft Store app) with a Spotify-like appearance: *"Listening to Apple Music"* (`ActivityType::Listening`).

## Planned Features

- Automatic detection of the currently playing track from `AppleMusic.exe`
- Display of **title**, **artist**, and **album** on your Discord profile
- High-resolution **album artwork** and **track link** via the iTunes Search API with local caching
- Track **progress bar** (when retrievable from the media session or via UI Automation)
- **Clickable button** to open the track on Apple Music
- Lightweight background execution in the Windows **System Tray**, with optional **auto-start** with Windows

## Architecture

- **Track Detection**: reads the `AppleMusic.exe` session via the Windows SMTC API (`GlobalSystemMediaTransportControls` through the `windows` crate), with optional UI Automation support for timeline/progress.
- **Metadata & Artwork**: queries the iTunes Search API (`https://itunes.apple.com/search`) with a local cache to avoid redundant requests.
- **Discord IPC**: connects locally to Discord Desktop via Named Pipes using an **Application ID** created in the Discord Developer Portal.
- **Background / UX**: Windows System Tray icon and menu.

## Prerequisites

- Windows 10 / 11 with **Apple Music** (Microsoft Store)
- **Discord Desktop**
- **Rust** toolchain (`stable-x86_64-pc-windows-msvc` via `rustup`/`cargo`)
- **Microsoft Visual Studio C++ Build Tools** with the *"Desktop development with C++"* workload (including MSVC v143 and the Windows 10/11 SDK)
- A **Discord Application ID** from the Discord Developer Portal (stored locally and excluded from Git)

## Roadmap

- [x] Set up the base Rust project (`Cargo.toml`, `src/main.rs`) and verify the first build
- [x] Read the Apple Music session via Windows SMTC (title, artist, album, playback state, and timeline)
- [x] Fetch metadata, artwork, and links via the iTunes Search API with local caching
- [x] Integrate Discord Rich Presence over IPC (`ActivityType::Listening`, progress bar, and button)
- [x] Add the Windows System Tray, configuration management, and optional auto-start
