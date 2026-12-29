#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod cache;
mod config;
mod discord;
mod instance;
mod itunes;
mod media;
mod tray;

use std::env;
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cache::MetadataCache;
use config::AppConfig;
use discord::{DiscordPresence, IpcReply, PresencePayload, build_presence_payload};
use instance::SingleInstanceGuard;
use itunes::{ItunesClient, LookupOutcome};
use media::{PlaybackStatus, SmtcReader, TrackInfo, format_mm_ss};
use tray::{TrayNotifier, TrayStatusUpdate, WorkerCommand, format_tooltip};

fn main() -> ExitCode {
    println!("Apple Music Rich Presence v{}", env!("CARGO_PKG_VERSION"));

    let args: Vec<String> = env::args().skip(1).collect();
    let cfg = match AppConfig::load() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("Configuration error: {err}");
            return ExitCode::FAILURE;
        }
    };

    println!("Configuration loaded successfully.");
    println!("Discord Application ID: {}", cfg.discord_app_id);

    if let Some(pos) = args.iter().position(|arg| arg == "--lookup") {
        let lookup_args = &args[pos + 1..];
        if lookup_args.len() < 2 {
            eprintln!("Usage: apple-music-rich-presence --lookup <title> <artist> [album]");
            return ExitCode::FAILURE;
        }
        let mut itunes = match ItunesClient::new() {
            Ok(client) => client,
            Err(err) => {
                eprintln!("Failed to initialize iTunes API client: {err}");
                return ExitCode::FAILURE;
            }
        };
        println!("Metadata cache: {}", itunes.cache_path().display());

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

    let once = args.iter().any(|arg| arg == "--once");
    if once {
        let mut itunes = match ItunesClient::new() {
            Ok(client) => client,
            Err(err) => {
                eprintln!("Failed to initialize iTunes API client: {err}");
                return ExitCode::FAILURE;
            }
        };
        println!("Metadata cache: {}", itunes.cache_path().display());

        let reader = match SmtcReader::new() {
            Ok(reader) => reader,
            Err(err) => {
                eprintln!("Failed to initialize Windows SMTC reader: {err}");
                return ExitCode::FAILURE;
            }
        };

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

    let debug = args.iter().any(|arg| arg == "--debug");
    let no_tray = args.iter().any(|arg| arg == "--no-tray");
    if no_tray {
        return run_worker_loop(cfg, debug, None, None);
    }

    let _guard = match SingleInstanceGuard::acquire() {
        Ok(Some(guard)) => guard,
        Ok(None) => {
            println!("Apple Music Rich Presence is already running.");
            return ExitCode::SUCCESS;
        }
        Err(err) => {
            eprintln!("Single-instance check failed: {err}");
            return ExitCode::FAILURE;
        }
    };

    let cache_dir = config::cache_directory(&MetadataCache::default_path());
    match tray::run_tray(cache_dir, move |cmd_rx, notifier| {
        thread::spawn(move || {
            let _ = run_worker_loop(cfg, debug, Some(cmd_rx), Some(notifier));
        })
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("System Tray error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_worker_loop(
    cfg: AppConfig,
    debug: bool,
    cmd_rx: Option<Receiver<WorkerCommand>>,
    notifier: Option<TrayNotifier>,
) -> ExitCode {
    let mut itunes = match ItunesClient::new() {
        Ok(client) => client,
        Err(err) => {
            eprintln!("Failed to initialize iTunes API client: {err}");
            if let Some(n) = &notifier {
                n.send(TrayStatusUpdate {
                    track_label: "Error: iTunes client failed".to_string(),
                    discord_label: "Discord: Stopped".to_string(),
                    tooltip: format_tooltip("Initialization error", false),
                });
            }
            return ExitCode::FAILURE;
        }
    };
    println!("Metadata cache: {}", itunes.cache_path().display());

    let reader = match SmtcReader::new() {
        Ok(reader) => reader,
        Err(err) => {
            eprintln!("Failed to initialize Windows SMTC reader: {err}");
            if let Some(n) = &notifier {
                n.send(TrayStatusUpdate {
                    track_label: "Error: Windows SMTC failed".to_string(),
                    discord_label: "Discord: Stopped".to_string(),
                    tooltip: format_tooltip("SMTC error", false),
                });
            }
            return ExitCode::FAILURE;
        }
    };

    let app_started_at = now_unix_secs();
    let mut discord = DiscordPresence::new(cfg.discord_app_id);
    match discord.try_connect() {
        Ok(()) => println!(
            "{} [IPC] Connected to Discord IPC.",
            log_prefix(app_started_at, now_unix_secs())
        ),
        Err(err) => println!(
            "{} [IPC] Discord Desktop not detected yet ({err}); will retry automatically.",
            log_prefix(app_started_at, now_unix_secs())
        ),
    }

    println!(
        "{} Watching Apple Music via Windows SMTC (Ctrl+C to stop)...",
        log_prefix(app_started_at, now_unix_secs())
    );

    let mut rpc_enabled = true;
    let mut last_state: Option<(String, String, String, PlaybackStatus)> = None;
    let mut last_track_key: Option<(String, String, String)> = None;
    let mut last_timeline_key: Option<Option<(u64, u64, Option<i64>)>> = None;
    let mut last_lookup: Option<LookupOutcome> = None;
    let mut last_sent_payload: Option<PresencePayload> = None;
    let mut last_tray_update: Option<TrayStatusUpdate> = None;
    let mut defer_logged_key: Option<String> = None;
    let mut discord_waiting_logged = false;
    let mut announced_idle = false;
    let mut track_started_at = app_started_at;
    let mut paused_at: Option<i64> = None;

    loop {
        let now = now_unix_secs();
        let prefix = log_prefix(app_started_at, now);
        let mut tray_track_text = "Idle".to_string();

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
                let current_timeline_key = track
                    .timeline
                    .as_ref()
                    .map(|tl| (tl.position_secs, tl.duration_secs, tl.last_updated_unix_secs));

                tray_track_text = format!("{status}: {title} — {artist}");

                if last_track_key.as_ref() != Some(&current_track_key) {
                    last_lookup = fetch_metadata(&mut itunes, &track);
                    last_track_key = Some(current_track_key);
                    last_timeline_key = None;
                    last_sent_payload = None;
                    defer_logged_key = None;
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
                    last_timeline_key = Some(current_timeline_key);
                    announced_idle = false;
                } else if last_timeline_key.as_ref() != Some(&current_timeline_key) {
                    if debug {
                        match current_timeline_key {
                            Some((pos, dur, updated)) => println!(
                                "{prefix} [SMTC] timeline changed: {} / {} (updated={updated:?})",
                                format_mm_ss(pos),
                                format_mm_ss(dur)
                            ),
                            None => println!("{prefix} [SMTC] timeline changed: unavailable"),
                        }
                    }
                    last_timeline_key = Some(current_timeline_key);
                }

                let metadata = last_lookup.as_ref().and_then(|o| o.metadata.as_ref());
                let payload_opt = if rpc_enabled {
                    build_presence_payload(&track, metadata, track_started_at, now)
                } else {
                    None
                };

                if let Some(payload) = payload_opt {
                    let changed = !last_sent_payload
                        .as_ref()
                        .is_some_and(|prev| prev.is_equivalent(&payload));
                    if !discord.is_connected() || changed {
                        if let Some(wait_secs) = discord.rate_limit_remaining_secs(now) {
                            let key = format!("set:{}", payload.details);
                            if defer_logged_key.as_deref() != Some(key.as_str()) {
                                println!(
                                    "{prefix} [IPC DEFER] Discord cooldown (~{wait_secs}s left), queued \"{}\"",
                                    payload.details
                                );
                                defer_logged_key = Some(key);
                            }
                        } else {
                            defer_logged_key = None;
                            let since_last = discord
                                .seconds_since_last_send(now)
                                .map(|s| format!("{s}s"))
                                .unwrap_or_else(|| "never".to_string());
                            println!(
                                "{prefix} [IPC ->] SET_ACTIVITY (since_last={since_last}) details=\"{}\" state=\"{}\" ts={:?} img={} btn={}",
                                payload.details,
                                payload.state,
                                payload.timestamps,
                                payload.large_image.is_some(),
                                payload.button.is_some()
                            );
                            match discord.set_presence(&payload) {
                                Ok(reply) => {
                                    print_ipc_reply(&prefix, "OK", &reply, debug);
                                    last_sent_payload = Some(payload);
                                    discord_waiting_logged = false;
                                }
                                Err(err) => {
                                    last_sent_payload = None;
                                    if !discord_waiting_logged {
                                        eprintln!(
                                            "{prefix} [IPC ERR] SET_ACTIVITY failed: {err}"
                                        );
                                        discord_waiting_logged = true;
                                    }
                                }
                            }
                        }
                    }
                } else if last_sent_payload.is_some() || discord.has_active_presence() {
                    if let Some(wait_secs) = discord.rate_limit_remaining_secs(now) {
                        if defer_logged_key.as_deref() != Some("clear") {
                            println!(
                                "{prefix} [IPC DEFER] Discord cooldown (~{wait_secs}s left), queued clear"
                            );
                            defer_logged_key = Some("clear".to_string());
                        }
                    } else {
                        let since_last = discord
                            .seconds_since_last_send(now)
                            .map(|s| format!("{s}s"))
                            .unwrap_or_else(|| "never".to_string());
                        println!("{prefix} [IPC ->] CLEAR_ACTIVITY (since_last={since_last})");
                        match discord.clear_presence() {
                            Ok(Some(reply)) => print_ipc_reply(&prefix, "CLEAR OK", &reply, debug),
                            Ok(None) => println!("{prefix} [IPC <-] CLEAR skipped (not active)"),
                            Err(err) => eprintln!("{prefix} [IPC ERR] CLEAR_ACTIVITY failed: {err}"),
                        }
                        last_sent_payload = None;
                        defer_logged_key = None;
                    }
                }
            }
            Ok(None) => {
                if last_sent_payload.is_some() || discord.has_active_presence() {
                    if let Some(wait_secs) = discord.rate_limit_remaining_secs(now) {
                        if defer_logged_key.as_deref() != Some("clear") {
                            println!(
                                "{prefix} [IPC DEFER] Discord cooldown (~{wait_secs}s left), queued clear"
                            );
                            defer_logged_key = Some("clear".to_string());
                        }
                    } else {
                        let since_last = discord
                            .seconds_since_last_send(now)
                            .map(|s| format!("{s}s"))
                            .unwrap_or_else(|| "never".to_string());
                        println!("{prefix} [IPC ->] CLEAR_ACTIVITY (since_last={since_last})");
                        match discord.clear_presence() {
                            Ok(Some(reply)) => print_ipc_reply(&prefix, "CLEAR OK", &reply, debug),
                            Ok(None) => println!("{prefix} [IPC <-] CLEAR skipped (not active)"),
                            Err(err) => eprintln!("{prefix} [IPC ERR] CLEAR_ACTIVITY failed: {err}"),
                        }
                        last_sent_payload = None;
                        defer_logged_key = None;
                    }
                }

                if !announced_idle {
                    println!("{prefix} No active Apple Music playback detected.");
                    last_state = None;
                    last_track_key = None;
                    last_timeline_key = None;
                    last_lookup = None;
                    defer_logged_key = None;
                    paused_at = None;
                    announced_idle = true;
                }
            }
            Err(err) => {
                eprintln!("{prefix} [SMTC ERR] read error: {err}");
            }
        }

        if let Some(notifier) = &notifier {
            let discord_label = if !rpc_enabled {
                "Discord: Paused (disabled)".to_string()
            } else if discord.is_connected() {
                "Discord: Connected".to_string()
            } else {
                "Discord: Waiting for Discord...".to_string()
            };
            let update = TrayStatusUpdate {
                track_label: format!("Now playing: {tray_track_text}"),
                discord_label,
                tooltip: format_tooltip(&tray_track_text, rpc_enabled),
            };
            if last_tray_update.as_ref() != Some(&update) {
                notifier.send(update.clone());
                last_tray_update = Some(update);
            }
        }

        let Some(rx) = &cmd_rx else {
            thread::sleep(Duration::from_secs(2));
            continue;
        };

        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(cmd) => {
                if !handle_worker_command(
                    cmd,
                    &prefix,
                    &mut rpc_enabled,
                    &mut itunes,
                    &mut last_track_key,
                    &mut last_lookup,
                    &mut last_sent_payload,
                    &mut defer_logged_key,
                ) {
                    break;
                }
                while let Ok(next_cmd) = rx.try_recv() {
                    if !handle_worker_command(
                        next_cmd,
                        &prefix,
                        &mut rpc_enabled,
                        &mut itunes,
                        &mut last_track_key,
                        &mut last_lookup,
                        &mut last_sent_payload,
                        &mut defer_logged_key,
                    ) {
                        return ExitCode::SUCCESS;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    println!(
        "{} Shutting down cleanly...",
        log_prefix(app_started_at, now_unix_secs())
    );
    ExitCode::SUCCESS
}

#[allow(clippy::too_many_arguments)]
fn handle_worker_command(
    cmd: WorkerCommand,
    prefix: &str,
    rpc_enabled: &mut bool,
    itunes: &mut ItunesClient,
    last_track_key: &mut Option<(String, String, String)>,
    last_lookup: &mut Option<LookupOutcome>,
    last_sent_payload: &mut Option<PresencePayload>,
    defer_logged_key: &mut Option<String>,
) -> bool {
    match cmd {
        WorkerCommand::SetEnabled(enabled) => {
            *rpc_enabled = enabled;
            *defer_logged_key = None;
            if enabled {
                *last_sent_payload = None;
                println!("{prefix} [TRAY] Rich Presence enabled.");
            } else {
                println!("{prefix} [TRAY] Rich Presence disabled.");
            }
            true
        }
        WorkerCommand::ClearCache => {
            match itunes.clear_cache() {
                Ok(()) => println!("{prefix} [TRAY] Metadata cache cleared."),
                Err(err) => eprintln!("{prefix} [TRAY ERR] failed to clear cache: {err}"),
            }
            *last_track_key = None;
            *last_lookup = None;
            *last_sent_payload = None;
            *defer_logged_key = None;
            true
        }
        WorkerCommand::Shutdown => {
            println!("{prefix} [TRAY] Quit requested.");
            false
        }
    }
}

fn log_prefix(started_at: i64, now: i64) -> String {
    format!("[+{:04}s | unix={now}]", now.saturating_sub(started_at))
}

fn print_ipc_reply(prefix: &str, label: &str, reply: &IpcReply, debug: bool) {
    if debug {
        println!(
            "{prefix} [IPC <-] {label} ({}ms) op={} cmd={} evt={} | raw={}",
            reply.elapsed_ms,
            reply.opcode,
            reply.cmd.as_deref().unwrap_or("none"),
            reply.evt.as_deref().unwrap_or("null"),
            reply.raw_json
        );
    } else {
        let details = reply.echoed_details.as_deref().unwrap_or("none");
        println!(
            "{prefix} [IPC <-] {label} ({}ms) evt={} details={details}",
            reply.elapsed_ms,
            reply.evt.as_deref().unwrap_or("null")
        );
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
