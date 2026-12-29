mod cache;
mod config;
mod discord;
mod itunes;
mod media;

use std::env;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use config::AppConfig;
use discord::{DiscordPresence, PresencePayload, build_presence_payload};
use itunes::{ItunesClient, LookupOutcome};
use media::{PlaybackStatus, SmtcReader, TrackInfo, format_mm_ss};

fn main() -> ExitCode {
    println!("Apple Music Rich Presence v{}", env!("CARGO_PKG_VERSION"));

    let args: Vec<String> = env::args().skip(1).collect();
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

    let mut itunes = match ItunesClient::new() {
        Ok(client) => client,
        Err(err) => {
            eprintln!("Failed to initialize iTunes API client: {err}");
            return ExitCode::FAILURE;
        }
    };
    println!("Metadata cache: {}", itunes.cache_path().display());

    if let Some(pos) = args.iter().position(|arg| arg == "--lookup") {
        let lookup_args = &args[pos + 1..];
        if lookup_args.len() < 2 {
            eprintln!("Usage: apple-music-rich-presence --lookup <title> <artist> [album]");
            return ExitCode::FAILURE;
        }
        let title = &lookup_args[0];
        let artist = &lookup_args[1];
        let album = lookup_args.get(2).map(String::as_str).unwrap_or("");

        return match itunes.lookup(title, artist, album) {
            Ok(outcome) => {
                print_lookup_outcome(title, artist, album, &outcome);
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("Lookup failed: {err}");
                ExitCode::FAILURE
            }
        };
    }

    let reader = match SmtcReader::new() {
        Ok(reader) => reader,
        Err(err) => {
            eprintln!("Failed to initialize Windows SMTC reader: {err}");
            return ExitCode::FAILURE;
        }
    };

    let once = args.iter().any(|arg| arg == "--once");
    if once {
        match reader.list_session_app_ids() {
            Ok(ids) if ids.is_empty() => println!("Active SMTC sessions: (none)"),
            Ok(ids) => println!("Active SMTC sessions: {}", ids.join(", ")),
            Err(err) => eprintln!("Failed to list SMTC sessions: {err}"),
        }

        return match reader.current_apple_music_track() {
            Ok(Some(track)) => {
                let lookup = fetch_metadata(&mut itunes, &track);
                print_track(&track, lookup.as_ref());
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

    let mut discord = DiscordPresence::new(cfg.discord_app_id);
    match discord.try_connect() {
        Ok(()) => println!("Connected to Discord IPC."),
        Err(_) => {
            println!("Discord Desktop not detected yet; will retry automatically when available.");
        }
    }

    println!("Watching Apple Music via Windows SMTC (Ctrl+C to stop)...");
    let mut last_state: Option<(String, String, String, PlaybackStatus)> = None;
    let mut last_track_key: Option<(String, String, String)> = None;
    let mut last_lookup: Option<LookupOutcome> = None;
    let mut last_sent_payload: Option<PresencePayload> = None;
    let mut discord_waiting_logged = false;
    let mut announced_idle = false;
    let mut track_started_at = now_unix_secs();
    let mut paused_at: Option<i64> = None;

    loop {
        let now = now_unix_secs();

        match reader.current_apple_music_track() {
            Ok(Some(track)) => {
                let (title, artist, album, status) = track.summary_key();
                let current_track_key = (title.to_string(), artist.to_string(), album.to_string());
                let current_state = (
                    current_track_key.0.clone(),
                    current_track_key.1.clone(),
                    current_track_key.2.clone(),
                    status,
                );

                if last_track_key.as_ref() != Some(&current_track_key) {
                    last_lookup = fetch_metadata(&mut itunes, &track);
                    last_track_key = Some(current_track_key);
                    last_sent_payload = None;
                    track_started_at = now;
                    paused_at = None;
                }

                if status == PlaybackStatus::Playing {
                    if let Some(p) = paused_at.take() {
                        track_started_at = track_started_at.saturating_add(now.saturating_sub(p));
                    }
                } else if paused_at.is_none() {
                    paused_at = Some(now);
                }

                if last_state.as_ref() != Some(&current_state) {
                    print_track(&track, last_lookup.as_ref());
                    last_state = Some(current_state);
                    announced_idle = false;
                }

                let metadata = last_lookup.as_ref().and_then(|o| o.metadata.as_ref());
                if let Some(payload) =
                    build_presence_payload(&track, metadata, track_started_at, now)
                {
                    let changed = !last_sent_payload
                        .as_ref()
                        .is_some_and(|prev| prev.is_equivalent(&payload));
                    if (!discord.is_connected() || changed) && discord.can_send_now(now) {
                        match discord.set_presence(&payload) {
                            Ok(()) => {
                                println!("  Discord:      Rich Presence updated");
                                last_sent_payload = Some(payload);
                                discord_waiting_logged = false;
                            }
                            Err(err) => {
                                last_sent_payload = None;
                                if !discord_waiting_logged {
                                    eprintln!(
                                        "  Discord:      waiting for Discord Desktop ({err})"
                                    );
                                    discord_waiting_logged = true;
                                }
                            }
                        }
                    }
                } else if last_sent_payload.is_some() || discord.has_active_presence() {
                    if let Err(err) = discord.clear_presence() {
                        eprintln!("  Discord:      failed to clear presence ({err})");
                    } else {
                        println!("  Discord:      Rich Presence cleared");
                    }
                    last_sent_payload = None;
                }
            }
            Ok(None) => {
                if last_sent_payload.is_some() || discord.has_active_presence() {
                    if let Err(err) = discord.clear_presence() {
                        eprintln!("  Discord:      failed to clear presence ({err})");
                    } else {
                        println!("  Discord:      Rich Presence cleared");
                    }
                    last_sent_payload = None;
                }

                if !announced_idle {
                    println!("No active Apple Music playback detected.");
                    last_state = None;
                    last_track_key = None;
                    last_lookup = None;
                    paused_at = None;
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

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn fetch_metadata(itunes: &mut ItunesClient, track: &TrackInfo) -> Option<LookupOutcome> {
    match itunes.lookup(&track.title, &track.artist, &track.album) {
        Ok(outcome) => Some(outcome),
        Err(err) => {
            eprintln!("Metadata lookup error: {err}");
            None
        }
    }
}

fn print_lookup_outcome(title: &str, artist: &str, album: &str, outcome: &LookupOutcome) {
    let source = if outcome.from_cache {
        "local cache"
    } else {
        "iTunes Search API"
    };

    println!();
    println!("Lookup query:");
    println!("  Title:       {title}");
    println!("  Artist:      {artist}");
    if !album.is_empty() {
        println!("  Album:       {album}");
    }
    println!("  Source:      {source}");

    match &outcome.metadata {
        Some(meta) => {
            println!(
                "  Matched:     {} — {}",
                meta.matched_title, meta.matched_artist
            );
            if let Some(matched_album) = &meta.matched_album {
                println!("  Album Match: {matched_album}");
            }
            if let Some(ms) = meta.duration_ms {
                println!("  Duration:    {}", format_mm_ss(ms / 1000));
            }
            println!(
                "  Artwork:     {}",
                meta.artwork_url.as_deref().unwrap_or("not found")
            );
            println!(
                "  Apple Music: {}",
                meta.track_url.as_deref().unwrap_or("not found")
            );
        }
        None => println!("  Result:      no matching track found"),
    }
}

fn print_track(track: &TrackInfo, lookup: Option<&LookupOutcome>) {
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

    let itunes_duration_ms = lookup
        .and_then(|o| o.metadata.as_ref())
        .and_then(|m| m.duration_ms);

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
        None => match itunes_duration_ms {
            Some(ms) => println!(
                "  Timeline:     unavailable via SMTC (iTunes duration: {})",
                format_mm_ss(ms / 1000)
            ),
            None => println!("  Timeline:     unavailable via SMTC"),
        },
    }

    println!("  Source:       {}", track.source_app_id);

    match lookup {
        Some(outcome) => {
            let origin = if outcome.from_cache {
                "local cache"
            } else {
                "iTunes Search API"
            };
            println!("  Metadata:     {origin}");
            match &outcome.metadata {
                Some(meta) => {
                    println!(
                        "  Artwork:      {}",
                        meta.artwork_url.as_deref().unwrap_or("not found")
                    );
                    println!(
                        "  Apple Music:  {}",
                        meta.track_url.as_deref().unwrap_or("not found")
                    );
                }
                None => {
                    println!("  Artwork:      not found");
                    println!("  Apple Music:  not found");
                }
            }
        }
        None => {
            println!("  Metadata:     unavailable (lookup error)");
        }
    }
}
