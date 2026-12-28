mod config;
mod media;

use std::env;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use config::AppConfig;
use media::{PlaybackStatus, SmtcReader, TrackInfo, format_mm_ss};

fn main() -> ExitCode {
    println!("Apple Music Rich Presence v{}", env!("CARGO_PKG_VERSION"));

    let cfg = match AppConfig::load() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("Configuration error: {err}");
            eprintln!(
                "Copy `.env.example` to `.env` or set the `DISCORD_APP_ID` environment variable."
            );
            return ExitCode::FAILURE;
        }
    };

    println!("Configuration loaded successfully.");
    println!("Discord Application ID: {}", cfg.discord_app_id);

    let reader = match SmtcReader::new() {
        Ok(reader) => reader,
        Err(err) => {
            eprintln!("Failed to initialize Windows SMTC reader: {err}");
            return ExitCode::FAILURE;
        }
    };

    let once = env::args().any(|arg| arg == "--once");
    if once {
        match reader.list_session_app_ids() {
            Ok(ids) if ids.is_empty() => println!("Active SMTC sessions: (none)"),
            Ok(ids) => println!("Active SMTC sessions: {}", ids.join(", ")),
            Err(err) => eprintln!("Failed to list SMTC sessions: {err}"),
        }

        return match reader.current_apple_music_track() {
            Ok(Some(track)) => {
                print_track(&track);
                ExitCode::SUCCESS
            }
            Ok(None) => {
                println!("No active Apple Music playback detected.");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("Failed to read Apple Music track: {err}");
                ExitCode::FAILURE
            }
        };
    }

    println!("Watching Apple Music via Windows SMTC (Ctrl+C to stop)...");
    let mut last_state: Option<(String, String, String, PlaybackStatus)> = None;
    let mut announced_idle = false;

    loop {
        match reader.current_apple_music_track() {
            Ok(Some(track)) => {
                let (title, artist, album, status) = track.summary_key();
                let current_state = (title.to_string(), artist.to_string(), album.to_string(), status);
                if last_state.as_ref() != Some(&current_state) {
                    print_track(&track);
                    last_state = Some(current_state);
                    announced_idle = false;
                }
            }
            Ok(None) => {
                if !announced_idle {
                    println!("No active Apple Music playback detected.");
                    last_state = None;
                    announced_idle = true;
                }
            }
            Err(err) => {
                eprintln!("SMTC read error: {err}");
            }
        }

        thread::sleep(Duration::from_secs(2));
    }
}

fn print_track(track: &TrackInfo) {
    println!();
    println!("[{}]", track.status);
    println!("  Title:        {}", track.title);
    println!("  Artist:       {}", track.artist);
    if !track.album.is_empty() {
        println!("  Album:        {}", track.album);
    } else {
        println!("  Album:        (none)");
    }
    if !track.album_artist.is_empty() && track.album_artist != track.artist {
        println!("  Album Artist: {}", track.album_artist);
    }
    match &track.timeline {
        Some(tl) => {
            let updated = tl
                .last_updated_unix_secs
                .map(|ts| format!(" (updated unix {ts})"))
                .unwrap_or_default();
            println!(
                "  Timeline:     {} / {}{}",
                format_mm_ss(tl.position_secs),
                format_mm_ss(tl.duration_secs),
                updated
            );
        }
        None => println!("  Timeline:     unavailable via SMTC"),
    }
    println!("  Source:       {}", track.source_app_id);
}
