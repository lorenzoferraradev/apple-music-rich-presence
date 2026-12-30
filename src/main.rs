#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod cache;
mod config;
mod discord;
mod gui;
mod instance;
mod itunes;
mod logger;
mod media;
mod tray;
mod ui_bridge;

use std::env;
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cache::{CacheStats, MetadataCache};
use config::{AppConfig, UserSettings};
use discord::{
    DiscordPresence, IpcReply, PRESENCE_COOLDOWN_MS, PresenceScheduler, SchedulerDecision,
    build_presence_payload,
};
use instance::SingleInstanceGuard;
use itunes::{ItunesClient, LookupOutcome};
use logger::FileLogger;
use media::{PlaybackStatus, SmtcReader, TrackInfo, format_mm_ss};
use tray::{TrayNotifier, TrayStatusUpdate, WorkerCommand, format_tooltip};
use ui_bridge::{UiBridgeServer, UiSnapshot, UiTrackSnapshot};

const POLL_INTERVAL: Duration = Duration::from_millis(500);

fn display_version(pkg_version: &str) -> &str {
    pkg_version.strip_suffix(".0").unwrap_or(pkg_version)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();

    // Lightweight on-demand WebView2 dashboard subprocess (zero RAM when closed).
    if args.iter().any(|arg| arg == "--gui") {
        return match gui::run_gui() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("GUI error: {err}");
                ExitCode::FAILURE
            }
        };
    }

    println!(
        "Apple Music Rich Presence v{}",
        display_version(env!("CARGO_PKG_VERSION"))
    );

    let cfg = match AppConfig::load() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("Configuration error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let settings = UserSettings::load();
    println!("Configuration loaded successfully.");
    println!(
        "Discord Application ID: {}",
        settings.effective_discord_app_id(&cfg.discord_app_id)
    );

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
        return run_worker_loop(cfg, settings, debug, None, None, None);
    }

    let _guard = match SingleInstanceGuard::acquire_daemon() {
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

    let cache_path = MetadataCache::default_path();
    let cache_dir = config::cache_directory(&cache_path);
    let initial_snapshot = UiSnapshot {
        app_version: display_version(env!("CARGO_PKG_VERSION")).to_string(),
        effective_app_id: settings.effective_discord_app_id(&cfg.discord_app_id),
        default_app_id: cfg.discord_app_id.clone(),
        settings: settings.clone(),
        autostart: autostart::is_enabled(),
        apple_music_status: "Idle".to_string(),
        track: None,
        discord_connected: false,
        discord_status_label: "Discord: Connecting...".to_string(),
        sync_status: "Starting".to_string(),
        cache: CacheStats {
            entry_count: 0,
            file_size_bytes: 0,
            path: cache_path.display().to_string(),
        },
        log_size_bytes: logger::log_dir_size_bytes(&cache_dir.join("logs")),
    };

    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>();
    let bridge = match UiBridgeServer::start(initial_snapshot, cmd_tx.clone(), cache_dir.clone()) {
        Ok(server) => server,
        Err(err) => {
            eprintln!("Failed to start local UI bridge: {err}");
            return ExitCode::FAILURE;
        }
    };

    let ui_state = bridge.state_handle();
    let gui_endpoint = (bridge.port(), bridge.token().to_string());
    let initial_enabled = settings.enabled;

    match tray::run_tray(
        cache_dir,
        gui_endpoint,
        initial_enabled,
        cmd_tx,
        cmd_rx,
        move |worker_rx, notifier| {
            thread::spawn(move || {
                let _ = run_worker_loop(
                    cfg,
                    settings,
                    debug,
                    Some(worker_rx),
                    Some(notifier),
                    Some(ui_state),
                );
            })
        },
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("System Tray error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn emit_log(logger: &mut FileLogger, line: String, is_err: bool) {
    if is_err {
        eprintln!("{line}");
    } else {
        println!("{line}");
    }
    logger.log(&line);
}

fn run_worker_loop(
    cfg: AppConfig,
    mut settings: UserSettings,
    debug: bool,
    cmd_rx: Option<Receiver<WorkerCommand>>,
    notifier: Option<TrayNotifier>,
    ui_state: Option<Arc<Mutex<UiSnapshot>>>,
) -> ExitCode {
    let logs_dir = config::cache_directory(&MetadataCache::default_path()).join("logs");
    let mut logger = FileLogger::new(logs_dir);
    emit_log(&mut logger, "Daemon started".to_string(), false);

    let mut itunes = match ItunesClient::new() {
        Ok(client) => client,
        Err(err) => {
            emit_log(
                &mut logger,
                format!("Failed to initialize iTunes API client: {err}"),
                true,
            );
            if let Some(n) = &notifier {
                n.send(TrayStatusUpdate {
                    track_label: "Error: iTunes client failed".to_string(),
                    discord_label: "Discord: Stopped".to_string(),
                    tooltip: format_tooltip("Initialization error", false),
                    rpc_enabled: settings.enabled,
                    autostart_enabled: autostart::is_enabled(),
                });
            }
            return ExitCode::FAILURE;
        }
    };
    emit_log(
        &mut logger,
        format!("Metadata cache: {}", itunes.cache_path().display()),
        false,
    );

    let reader = match SmtcReader::new() {
        Ok(reader) => reader,
        Err(err) => {
            emit_log(
                &mut logger,
                format!("Failed to initialize Windows SMTC reader: {err}"),
                true,
            );
            if let Some(n) = &notifier {
                n.send(TrayStatusUpdate {
                    track_label: "Error: Windows SMTC failed".to_string(),
                    discord_label: "Discord: Stopped".to_string(),
                    tooltip: format_tooltip("SMTC error", false),
                    rpc_enabled: settings.enabled,
                    autostart_enabled: autostart::is_enabled(),
                });
            }
            return ExitCode::FAILURE;
        }
    };

    let app_started_at = now_unix_secs();
    let mono_start = Instant::now();
    let initial_app_id = settings.effective_discord_app_id(&cfg.discord_app_id);
    let mut discord = DiscordPresence::new(initial_app_id);
    if settings.enabled {
        match discord.try_connect() {
            Ok(()) => emit_log(
                &mut logger,
                format!(
                    "{} [IPC] Connected to Discord IPC.",
                    log_prefix(app_started_at, now_unix_secs())
                ),
                false,
            ),
            Err(err) => emit_log(
                &mut logger,
                format!(
                    "{} [IPC] Discord Desktop not detected yet ({err}); will retry automatically.",
                    log_prefix(app_started_at, now_unix_secs())
                ),
                false,
            ),
        }
    } else {
        emit_log(
            &mut logger,
            format!(
                "{} [IPC] Rich Presence disabled; staying disconnected from Discord.",
                log_prefix(app_started_at, now_unix_secs())
            ),
            false,
        );
    }

    emit_log(
        &mut logger,
        format!(
            "{} Watching Apple Music via Windows SMTC (Ctrl+C to stop)...",
            log_prefix(app_started_at, now_unix_secs())
        ),
        false,
    );

    let mut scheduler =
        PresenceScheduler::with_timings(settings.debounce_secs * 1_000, PRESENCE_COOLDOWN_MS);
    let mut last_state: Option<(String, String, String, PlaybackStatus)> = None;
    let mut last_track_key: Option<(String, String, String)> = None;
    let mut last_timeline_key: Option<Option<(u64, u64, Option<i64>)>> = None;
    let mut last_lookup: Option<LookupOutcome> = None;
    let mut last_tray_update: Option<TrayStatusUpdate> = None;
    let mut wait_logged_key: Option<String> = None;
    let mut discord_waiting_logged = false;
    let mut announced_idle = false;
    let mut track_started_at = app_started_at;
    let mut paused_at: Option<i64> = None;
    let mut sync_status: String;

    loop {
        let now = now_unix_secs();
        let now_ms = mono_start.elapsed().as_millis() as u64;
        let prefix = log_prefix(app_started_at, now);
        let mut tray_track_text = "Idle".to_string();
        let mut apple_music_status = "Idle".to_string();
        let mut ui_track: Option<UiTrackSnapshot> = None;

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

                apple_music_status = status.to_string();
                tray_track_text = format!("{status}: {title} — {artist}");

                if last_track_key.as_ref() != Some(&current_track_key) {
                    last_lookup = fetch_metadata(&mut itunes, &track);
                    last_track_key = Some(current_track_key);
                    last_timeline_key = None;
                    wait_logged_key = None;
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
                    emit_log(
                        &mut logger,
                        format!("{prefix} [SMTC] {status}: {title} — {artist}"),
                        false,
                    );
                    last_state = Some(current_state);
                    last_timeline_key = Some(current_timeline_key);
                    announced_idle = false;
                } else if last_timeline_key.as_ref() != Some(&current_timeline_key) {
                    if debug {
                        match current_timeline_key {
                            Some((pos, dur, updated)) => emit_log(
                                &mut logger,
                                format!(
                                    "{prefix} [SMTC] timeline changed: {} / {} (updated={updated:?})",
                                    format_mm_ss(pos),
                                    format_mm_ss(dur)
                                ),
                                false,
                            ),
                            None => emit_log(
                                &mut logger,
                                format!("{prefix} [SMTC] timeline changed: unavailable"),
                                false,
                            ),
                        }
                    }
                    last_timeline_key = Some(current_timeline_key);
                }

                let metadata = last_lookup.as_ref().and_then(|o| o.metadata.as_ref());
                let desired_payload = if settings.enabled {
                    build_presence_payload(
                        &track,
                        metadata,
                        track_started_at,
                        now,
                        settings.display_style,
                        settings.show_button,
                    )
                } else {
                    None
                };

                let (position_secs, duration_secs, started_at_unix_secs, ends_at_unix_secs) =
                    if status == PlaybackStatus::Playing {
                        if let Some((start, end)) = discord::compute_timestamps(
                            track.timeline.as_ref(),
                            metadata.and_then(|m| m.duration_ms),
                            track_started_at,
                            now,
                        ) {
                            let pos = now.saturating_sub(start).max(0) as u64;
                            let dur = end.saturating_sub(start).max(0) as u64;
                            (Some(pos.min(dur)), Some(dur), Some(start), Some(end))
                        } else {
                            (
                                None,
                                metadata.and_then(|m| m.duration_ms.map(|ms| ms / 1000)),
                                None,
                                None,
                            )
                        }
                    } else if let Some(tl) = &track.timeline {
                        (Some(tl.position_secs), Some(tl.duration_secs), None, None)
                    } else {
                        (
                            None,
                            metadata.and_then(|m| m.duration_ms.map(|ms| ms / 1000)),
                            None,
                            None,
                        )
                    };

                let metadata_source = match &last_lookup {
                    Some(outcome) if outcome.from_cache => "Local cache".to_string(),
                    Some(_) => "iTunes API".to_string(),
                    None => "SMTC only".to_string(),
                };

                ui_track = Some(UiTrackSnapshot {
                    title: track.title.clone(),
                    artist: track.artist.clone(),
                    album: track.album.clone(),
                    artwork_url: metadata.and_then(|m| m.artwork_url.clone()),
                    track_url: metadata.and_then(|m| m.track_url.clone()),
                    artist_url: metadata.and_then(|m| m.artist_url.clone()),
                    album_url: metadata.and_then(|m| {
                        m.album_url
                            .as_deref()
                            .and_then(ui_bridge::derive_album_url)
                            .or_else(|| m.album_url.clone())
                            .or_else(|| {
                                m.track_url
                                    .as_deref()
                                    .and_then(ui_bridge::derive_album_url)
                            })
                    }),
                    metadata_source,
                    position_secs,
                    duration_secs,
                    started_at_unix_secs,
                    ends_at_unix_secs,
                    is_playing: status == PlaybackStatus::Playing,
                });

                if settings.enabled {
                    let force_resync = desired_payload.is_some() && !discord.is_connected();
                    scheduler.observe(desired_payload, now_ms, force_resync);
                } else {
                    if discord.is_connected() {
                        discord.disconnect();
                    }
                    scheduler.reset_all();
                }
            }
            Ok(None) => {
                if !announced_idle {
                    emit_log(
                        &mut logger,
                        format!("{prefix} No active Apple Music playback detected."),
                        false,
                    );
                    last_state = None;
                    last_track_key = None;
                    last_timeline_key = None;
                    last_lookup = None;
                    wait_logged_key = None;
                    paused_at = None;
                    announced_idle = true;
                }

                if settings.enabled {
                    scheduler.observe(None, now_ms, false);
                } else {
                    if discord.is_connected() {
                        discord.disconnect();
                    }
                    scheduler.reset_all();
                }
            }
            Err(err) => {
                emit_log(
                    &mut logger,
                    format!("{prefix} [SMTC ERR] read error: {err}"),
                    true,
                );
            }
        }

        match scheduler.poll_ready(now_ms) {
            SchedulerDecision::Idle => {
                wait_logged_key = None;
                if !settings.enabled {
                    sync_status = "Disabled".to_string();
                } else if ui_track.as_ref().is_some_and(|t| t.is_playing) {
                    sync_status = "Synced".to_string();
                } else {
                    sync_status = "Idle".to_string();
                }
            }
            SchedulerDecision::Wait {
                target,
                remaining_ms,
                waiting_for_debounce,
            } => {
                let label = target
                    .as_ref()
                    .map(|p| p.details.as_str())
                    .unwrap_or("clear");
                let reason = if waiting_for_debounce {
                    "debounce"
                } else {
                    "Discord cooldown"
                };
                let wait_secs = remaining_ms.div_ceil(1_000);
                sync_status = if waiting_for_debounce {
                    format!("Debounce ({wait_secs}s)")
                } else {
                    format!("Cooldown ({wait_secs}s)")
                };
                let key = format!("{reason}:{label}");
                if wait_logged_key.as_deref() != Some(key.as_str()) {
                    emit_log(
                        &mut logger,
                        format!("{prefix} [IPC WAIT] {reason} (~{wait_secs}s left) for \"{label}\""),
                        false,
                    );
                    wait_logged_key = Some(key);
                }
            }
            SchedulerDecision::Ready(Some(target)) => {
                let payload = target.clone();
                wait_logged_key = None;
                let since_last = discord
                    .seconds_since_last_send(now)
                    .map(|s| format!("{s}s"))
                    .unwrap_or_else(|| "never".to_string());
                emit_log(
                    &mut logger,
                    format!(
                        "{prefix} [IPC ->] SET_ACTIVITY (since_last={since_last}) details=\"{}\" state=\"{}\"",
                        payload.details, payload.state
                    ),
                    false,
                );
                match discord.set_presence(&payload) {
                    Ok(reply) => {
                        let line = format_ipc_reply(&prefix, "OK", &reply, debug);
                        emit_log(&mut logger, line, false);
                        scheduler.mark_sent(Some(payload), now_ms);
                        sync_status = "Synced".to_string();
                        discord_waiting_logged = false;
                    }
                    Err(err) => {
                        scheduler.reset_sent_state();
                        sync_status = "Waiting for Discord".to_string();
                        if !discord_waiting_logged {
                            emit_log(
                                &mut logger,
                                format!("{prefix} [IPC ERR] SET_ACTIVITY failed: {err}"),
                                true,
                            );
                            discord_waiting_logged = true;
                        }
                    }
                }
            }
            SchedulerDecision::Ready(None) => {
                wait_logged_key = None;
                if discord.has_active_presence() {
                    let since_last = discord
                        .seconds_since_last_send(now)
                        .map(|s| format!("{s}s"))
                        .unwrap_or_else(|| "never".to_string());
                    emit_log(
                        &mut logger,
                        format!("{prefix} [IPC ->] CLEAR_ACTIVITY (since_last={since_last})"),
                        false,
                    );
                    match discord.clear_presence() {
                        Ok(Some(reply)) => {
                            let line = format_ipc_reply(&prefix, "CLEAR OK", &reply, debug);
                            emit_log(&mut logger, line, false);
                        }
                        Ok(None) => emit_log(
                            &mut logger,
                            format!("{prefix} [IPC <-] CLEAR skipped (not active)"),
                            false,
                        ),
                        Err(err) => emit_log(
                            &mut logger,
                            format!("{prefix} [IPC ERR] CLEAR_ACTIVITY failed: {err}"),
                            true,
                        ),
                    }
                    scheduler.mark_sent(None, now_ms);
                } else {
                    scheduler.mark_cleared_without_ipc();
                }
                sync_status = if settings.enabled {
                    "Idle".to_string()
                } else {
                    "Disabled".to_string()
                };
            }
        }

        let autostart_enabled = autostart::is_enabled();
        let discord_label = if !settings.enabled {
            "Discord: Paused (disabled)".to_string()
        } else if discord.is_connected() {
            "Discord: Connected".to_string()
        } else {
            "Discord: Waiting for Discord...".to_string()
        };

        // Apply any queued UI commands before publishing the snapshot to avoid poll flicker.
        if let Some(rx) = &cmd_rx {
            while let Ok(cmd) = rx.try_recv() {
                if !handle_worker_command(
                    cmd,
                    &prefix,
                    &cfg,
                    &mut settings,
                    &mut itunes,
                    &mut discord,
                    &mut last_track_key,
                    &mut last_lookup,
                    &mut scheduler,
                    &mut wait_logged_key,
                    &mut logger,
                ) {
                    emit_log(
                        &mut logger,
                        format!(
                            "{} Shutting down cleanly...",
                            log_prefix(app_started_at, now_unix_secs())
                        ),
                        false,
                    );
                    return ExitCode::SUCCESS;
                }
            }
        }

        if let Some(state) = &ui_state
            && let Ok(mut snap) = state.lock()
        {
            snap.settings = settings.clone();
            snap.effective_app_id = settings.effective_discord_app_id(&cfg.discord_app_id);
            snap.autostart = autostart_enabled;
            snap.apple_music_status = apple_music_status;
            snap.track = ui_track;
            snap.discord_connected = discord.is_connected();
            snap.discord_status_label = discord_label.clone();
            snap.sync_status = sync_status.clone();
            snap.cache = itunes.cache_stats();
            snap.log_size_bytes = logger.total_size_bytes();
        }

        if let Some(notifier) = &notifier {
            let update = TrayStatusUpdate {
                track_label: format!("Now playing: {tray_track_text}"),
                discord_label,
                tooltip: format_tooltip(&tray_track_text, settings.enabled),
                rpc_enabled: settings.enabled,
                autostart_enabled,
            };
            if last_tray_update.as_ref() != Some(&update) {
                notifier.send(update.clone());
                last_tray_update = Some(update);
            }
        }

        let Some(rx) = &cmd_rx else {
            thread::sleep(POLL_INTERVAL);
            continue;
        };

        match rx.recv_timeout(POLL_INTERVAL) {
            Ok(cmd) => {
                if !handle_worker_command(
                    cmd,
                    &prefix,
                    &cfg,
                    &mut settings,
                    &mut itunes,
                    &mut discord,
                    &mut last_track_key,
                    &mut last_lookup,
                    &mut scheduler,
                    &mut wait_logged_key,
                    &mut logger,
                ) {
                    break;
                }
                while let Ok(next_cmd) = rx.try_recv() {
                    if !handle_worker_command(
                        next_cmd,
                        &prefix,
                        &cfg,
                        &mut settings,
                        &mut itunes,
                        &mut discord,
                        &mut last_track_key,
                        &mut last_lookup,
                        &mut scheduler,
                        &mut wait_logged_key,
                        &mut logger,
                    ) {
                        return ExitCode::SUCCESS;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    emit_log(
        &mut logger,
        format!(
            "{} Shutting down cleanly...",
            log_prefix(app_started_at, now_unix_secs())
        ),
        false,
    );
    ExitCode::SUCCESS
}

#[allow(clippy::too_many_arguments)]
fn handle_worker_command(
    cmd: WorkerCommand,
    prefix: &str,
    cfg: &AppConfig,
    settings: &mut UserSettings,
    itunes: &mut ItunesClient,
    discord: &mut DiscordPresence,
    last_track_key: &mut Option<(String, String, String)>,
    last_lookup: &mut Option<LookupOutcome>,
    scheduler: &mut PresenceScheduler,
    wait_logged_key: &mut Option<String>,
    logger: &mut FileLogger,
) -> bool {
    let mut persist = false;

    match cmd {
        WorkerCommand::SetEnabled(enabled) => {
            settings.enabled = enabled;
            persist = true;
            *wait_logged_key = None;
            scheduler.reset_all();
            if enabled {
                emit_log(logger, format!("{prefix} [UI] Rich Presence enabled."), false);
                match discord.try_connect() {
                    Ok(()) => emit_log(
                        logger,
                        format!("{prefix} [IPC] Reconnected to Discord IPC."),
                        false,
                    ),
                    Err(err) => emit_log(
                        logger,
                        format!(
                            "{prefix} [IPC] Discord not running yet; will retry automatically ({err})."
                        ),
                        false,
                    ),
                }
            } else {
                discord.disconnect();
                emit_log(
                    logger,
                    format!("{prefix} [UI] Rich Presence disabled (disconnected from Discord IPC)."),
                    false,
                );
            }
        }
        WorkerCommand::SetTheme(theme) => {
            settings.theme = theme;
            persist = true;
            emit_log(logger, format!("{prefix} [UI] Theme set to {theme:?}."), false);
        }
        WorkerCommand::SetDisplayStyle(display_style) => {
            settings.display_style = display_style;
            persist = true;
            scheduler.reset_sent_state();
            *wait_logged_key = None;
            emit_log(
                logger,
                format!("{prefix} [UI] Discord display style set to {display_style:?}."),
                false,
            );
        }
        WorkerCommand::SetShowButton(show_button) => {
            settings.show_button = show_button;
            persist = true;
            scheduler.reset_sent_state();
            *wait_logged_key = None;
            emit_log(
                logger,
                format!("{prefix} [UI] Show Apple Music button: {show_button}."),
                false,
            );
        }
        WorkerCommand::SetDebounceSecs(secs) => {
            settings.debounce_secs = secs;
            persist = true;
            scheduler.set_debounce_ms(secs * 1_000);
            emit_log(
                logger,
                format!("{prefix} [UI] Skip debounce set to {secs}s."),
                false,
            );
        }
        WorkerCommand::SetDiscordAppId(app_id) => {
            settings.discord_app_id = app_id;
            persist = true;
            let effective = settings.effective_discord_app_id(&cfg.discord_app_id);
            discord.set_app_id(effective.clone());
            scheduler.reset_sent_state();
            *wait_logged_key = None;
            emit_log(
                logger,
                format!("{prefix} [UI] Discord Application ID updated ({effective})."),
                false,
            );
        }
        WorkerCommand::ClearCache => {
            match itunes.clear_cache() {
                Ok(()) => emit_log(
                    logger,
                    format!("{prefix} [UI] Metadata cache cleared."),
                    false,
                ),
                Err(err) => emit_log(
                    logger,
                    format!("{prefix} [UI ERR] failed to clear cache: {err}"),
                    true,
                ),
            }
            *last_track_key = None;
            *last_lookup = None;
            scheduler.reset_sent_state();
            *wait_logged_key = None;
        }
        WorkerCommand::ClearLogs => match logger.clear_logs() {
            Ok(()) => println!("{prefix} [UI] Logs cleared."),
            Err(err) => eprintln!("{prefix} [UI ERR] failed to clear logs: {err}"),
        },
        WorkerCommand::Shutdown => {
            emit_log(logger, format!("{prefix} [TRAY] Quit requested."), false);
            return false;
        }
    }

    if persist && let Err(err) = settings.save() {
        emit_log(
            logger,
            format!("{prefix} [CFG ERR] failed to save settings: {err}"),
            true,
        );
    }

    true
}

fn log_prefix(started_at: i64, now: i64) -> String {
    format!("[+{:04}s | unix={now}]", now.saturating_sub(started_at))
}

fn format_ipc_reply(prefix: &str, label: &str, reply: &IpcReply, debug: bool) -> String {
    if debug {
        format!(
            "{prefix} [IPC <-] {label} ({}ms) op={} cmd={} evt={} | raw={}",
            reply.elapsed_ms,
            reply.opcode,
            reply.cmd.as_deref().unwrap_or("none"),
            reply.evt.as_deref().unwrap_or("null"),
            reply.raw_json
        )
    } else {
        let details = reply.echoed_details.as_deref().unwrap_or("none");
        format!(
            "{prefix} [IPC <-] {label} ({}ms) evt={} details={details}",
            reply.elapsed_ms,
            reply.evt.as_deref().unwrap_or("null")
        )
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

#[cfg(test)]
mod tests {
    use super::display_version;

    #[test]
    fn display_version_strips_trailing_zero_patch() {
        assert_eq!(display_version("1.0.0"), "1.0");
        assert_eq!(display_version("1.2.0"), "1.2");
        assert_eq!(display_version("1.0.1"), "1.0.1");
    }
}
