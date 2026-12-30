use std::collections::hash_map::RandomState;
use std::env;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows::core::PCWSTR;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::autostart;
use crate::cache::CacheStats;
use crate::config::{self, DisplayStyle, ThemeMode, UserSettings};
use crate::tray::WorkerCommand;

pub const GUI_PORT_ENV: &str = "AMRP_GUI_PORT";
pub const GUI_TOKEN_ENV: &str = "AMRP_GUI_TOKEN";
const MAX_LOG_LINES: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiTrackSnapshot {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub artwork_url: Option<String>,
    pub track_url: Option<String>,
    pub artist_url: Option<String>,
    pub album_url: Option<String>,
    pub metadata_source: String,
    pub position_secs: Option<u64>,
    pub duration_secs: Option<u64>,
    pub started_at_unix_secs: Option<i64>,
    pub ends_at_unix_secs: Option<i64>,
    pub is_playing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiSnapshot {
    pub app_version: String,
    pub settings: UserSettings,
    pub effective_app_id: String,
    pub default_app_id: String,
    pub autostart: bool,
    pub apple_music_status: String,
    pub track: Option<UiTrackSnapshot>,
    pub discord_connected: bool,
    pub discord_status_label: String,
    pub sync_status: String,
    pub cache: CacheStats,
    pub logs: Vec<String>,
}

pub fn push_log(logs: &mut Vec<String>, line: String) {
    if logs.len() >= MAX_LOG_LINES {
        let excess = logs.len() + 1 - MAX_LOG_LINES;
        logs.drain(0..excess);
    }
    logs.push(line);
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum UiAction {
    GetState,
    SetEnabled { enabled: bool },
    SetAutostart { enabled: bool },
    SetTheme { theme: ThemeMode },
    SetDisplayStyle { display_style: DisplayStyle },
    SetShowButton { show_button: bool },
    SetDebounceSecs { debounce_secs: u64 },
    SetDiscordAppId { app_id: Option<String> },
    OpenCacheFolder,
    ClearCache,
    OpenExternalUrl { url: String },
    OpenAppleMusic { url: Option<String> },
}

#[derive(Debug, Deserialize)]
struct BridgeRequest {
    token: String,
    #[serde(flatten)]
    action: UiAction,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BridgeResponse {
    pub ok: bool,
    pub error: Option<String>,
    pub snapshot: Option<UiSnapshot>,
}

impl BridgeResponse {
    fn ok(snapshot: UiSnapshot) -> Self {
        Self {
            ok: true,
            error: None,
            snapshot: Some(snapshot),
        }
    }

    fn err(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
            snapshot: None,
        }
    }
}

/// Authenticated localhost TCP bridge linking the tray daemon and on-demand `--gui` process.
pub struct UiBridgeServer {
    port: u16,
    token: String,
    shared_state: Arc<Mutex<UiSnapshot>>,
}

impl UiBridgeServer {
    pub fn start(
        initial_state: UiSnapshot,
        cmd_tx: Sender<WorkerCommand>,
        cache_dir: PathBuf,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let token = generate_session_token();
        let shared_state = Arc::new(Mutex::new(initial_state));

        let server_state = Arc::clone(&shared_state);
        let server_token = token.clone();

        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                handle_connection(stream, &server_token, &server_state, &cmd_tx, &cache_dir);
            }
        });

        Ok(Self {
            port,
            token,
            shared_state,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn state_handle(&self) -> Arc<Mutex<UiSnapshot>> {
        Arc::clone(&self.shared_state)
    }
}

fn handle_connection(
    mut stream: TcpStream,
    expected_token: &str,
    shared_state: &Arc<Mutex<UiSnapshot>>,
    cmd_tx: &Sender<WorkerCommand>,
    cache_dir: &PathBuf,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));

    let mut line = String::new();
    let mut reader = match stream.try_clone() {
        Ok(cloned) => BufReader::new(cloned),
        Err(_) => return,
    };

    if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
        return;
    }

    let response = match serde_json::from_str::<BridgeRequest>(&line) {
        Ok(req) if req.token == expected_token => {
            dispatch_action(req.action, shared_state, cmd_tx, cache_dir)
        }
        Ok(_) => BridgeResponse::err("unauthorized"),
        Err(err) => BridgeResponse::err(format!("invalid request: {err}")),
    };

    if let Ok(mut encoded) = serde_json::to_string(&response) {
        encoded.push('\n');
        let _ = stream.write_all(encoded.as_bytes());
        let _ = stream.flush();
    }
}

fn dispatch_action(
    action: UiAction,
    shared_state: &Arc<Mutex<UiSnapshot>>,
    cmd_tx: &Sender<WorkerCommand>,
    cache_dir: &PathBuf,
) -> BridgeResponse {
    match action {
        UiAction::GetState => snapshot_response(shared_state),
        UiAction::SetEnabled { enabled } => {
            if let Ok(mut s) = shared_state.lock() {
                s.settings.enabled = enabled;
                if !enabled {
                    s.discord_connected = false;
                    s.sync_status = "Disabled".to_string();
                    s.discord_status_label = "Discord: Paused (disabled)".to_string();
                }
            }
            let _ = cmd_tx.send(WorkerCommand::SetEnabled(enabled));
            snapshot_response(shared_state)
        }
        UiAction::SetAutostart { enabled } => match autostart::set_enabled(enabled) {
            Ok(()) => {
                if let Ok(mut s) = shared_state.lock() {
                    s.autostart = enabled;
                }
                snapshot_response(shared_state)
            }
            Err(err) => BridgeResponse::err(err.to_string()),
        },
        UiAction::SetTheme { theme } => {
            if let Ok(mut s) = shared_state.lock() {
                s.settings.theme = theme;
            }
            let _ = cmd_tx.send(WorkerCommand::SetTheme(theme));
            snapshot_response(shared_state)
        }
        UiAction::SetDisplayStyle { display_style } => {
            if let Ok(mut s) = shared_state.lock() {
                s.settings.display_style = display_style;
            }
            let _ = cmd_tx.send(WorkerCommand::SetDisplayStyle(display_style));
            snapshot_response(shared_state)
        }
        UiAction::SetShowButton { show_button } => {
            if let Ok(mut s) = shared_state.lock() {
                s.settings.show_button = show_button;
            }
            let _ = cmd_tx.send(WorkerCommand::SetShowButton(show_button));
            snapshot_response(shared_state)
        }
        UiAction::SetDebounceSecs { debounce_secs } => {
            let clamped = debounce_secs.clamp(0, 10);
            if let Ok(mut s) = shared_state.lock() {
                s.settings.debounce_secs = clamped;
            }
            let _ = cmd_tx.send(WorkerCommand::SetDebounceSecs(clamped));
            snapshot_response(shared_state)
        }
        UiAction::SetDiscordAppId { app_id } => {
            let normalized = match app_id.as_deref().map(str::trim) {
                None | Some("") => None,
                Some(raw) => match config::validate_app_id(raw) {
                    Ok(valid) => Some(valid),
                    Err(err) => return BridgeResponse::err(err.to_string()),
                },
            };

            if let Ok(mut s) = shared_state.lock() {
                s.settings.discord_app_id = normalized.clone();
                s.effective_app_id = s.settings.effective_discord_app_id(&s.default_app_id);
            }
            let _ = cmd_tx.send(WorkerCommand::SetDiscordAppId(normalized));
            snapshot_response(shared_state)
        }
        UiAction::OpenCacheFolder => {
            if !cache_dir.exists() {
                let _ = fs::create_dir_all(cache_dir);
            }
            let _ = Command::new("explorer.exe").arg(cache_dir).spawn();
            snapshot_response(shared_state)
        }
        UiAction::ClearCache => {
            let _ = cmd_tx.send(WorkerCommand::ClearCache);
            if let Ok(mut s) = shared_state.lock() {
                s.cache.entry_count = 0;
                s.cache.file_size_bytes = 0;
            }
            snapshot_response(shared_state)
        }
        UiAction::OpenExternalUrl { url } => {
            if !url.starts_with("https://") {
                return BridgeResponse::err("only https:// links are allowed");
            }
            match open_shell_uri(&url) {
                Ok(()) => snapshot_response(shared_state),
                Err(err) => BridgeResponse::err(err),
            }
        }
        UiAction::OpenAppleMusic { url } => match to_apple_music_app_uri(url.as_deref()) {
            Ok(uri) => match open_shell_uri(&uri) {
                Ok(()) => snapshot_response(shared_state),
                Err(err) => BridgeResponse::err(err),
            },
            Err(err) => BridgeResponse::err(err),
        },
    }
}

fn open_shell_uri(uri: &str) -> Result<(), String> {
    let verb: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let target: Vec<u16> = uri.encode_utf16().chain(std::iter::once(0)).collect();

    let hinst = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };

    if (hinst.0 as isize) > 32 {
        Ok(())
    } else {
        Err(format!("failed to open URI (ShellExecuteW code {})", hinst.0 as isize))
    }
}

/// Removes iTunes tracking query parameters (`uo=...`) while preserving functional ones like `i=<trackId>`.
fn strip_uo_query_param(url: &str) -> String {
    let Some((base, query)) = url.split_once('?') else {
        return url.to_string();
    };

    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| !pair.is_empty() && !pair.starts_with("uo="))
        .collect();

    if kept.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", kept.join("&"))
    }
}

/// Converts an Apple Music web URL into a native `musics://` / `music://` URI
/// that opens directly inside the Apple Music Windows app.
pub fn to_apple_music_app_uri(url: Option<&str>) -> Result<String, String> {
    let Some(raw) = url.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok("music://".to_string());
    };

    let cleaned = strip_uo_query_param(raw);

    if let Some(rest) = cleaned.strip_prefix("https://music.apple.com/") {
        return Ok(format!("musics://music.apple.com/{rest}"));
    }
    if let Some(rest) = cleaned.strip_prefix("https://itunes.apple.com/") {
        return Ok(format!("musics://itunes.apple.com/{rest}"));
    }
    if let Some(rest) = cleaned.strip_prefix("http://music.apple.com/") {
        return Ok(format!("music://music.apple.com/{rest}"));
    }
    if let Some(rest) = cleaned.strip_prefix("http://itunes.apple.com/") {
        return Ok(format!("music://itunes.apple.com/{rest}"));
    }
    if cleaned.starts_with("music://") || cleaned.starts_with("musics://") {
        return Ok(cleaned);
    }

    Err("only Apple Music links are allowed".to_string())
}

/// Strips track query parameters (like `?i=...&uo=4`) from an Apple Music album/track URL
/// so older cached entries without `album_url` still link directly to the album page.
pub fn derive_album_url(track_url: &str) -> Option<String> {
    if !track_url.contains("/album/") {
        return None;
    }
    let base = track_url.split('?').next().unwrap_or(track_url).trim();
    if base.starts_with("https://music.apple.com/") || base.starts_with("https://itunes.apple.com/")
    {
        Some(base.to_string())
    } else {
        None
    }
}

fn snapshot_response(shared_state: &Arc<Mutex<UiSnapshot>>) -> BridgeResponse {
    match shared_state.lock() {
        Ok(guard) => BridgeResponse::ok(guard.clone()),
        Err(_) => BridgeResponse::err("state lock poisoned"),
    }
}

fn generate_session_token() -> String {
    let mut hasher_a = RandomState::new().build_hasher();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    hasher_a.write_u128(nanos);
    hasher_a.write_u32(std::process::id());
    let part_a = hasher_a.finish();

    let mut hasher_b = RandomState::new().build_hasher();
    hasher_b.write_u64(part_a ^ 0x9e37_79b9_7f4a_7c15);
    let part_b = hasher_b.finish();

    format!("{part_a:016x}{part_b:016x}")
}

/// Client used by the on-demand `--gui` subprocess to talk to the tray daemon.
#[derive(Clone)]
pub struct UiBridgeClient {
    port: u16,
    token: String,
}

impl UiBridgeClient {
    pub fn from_env() -> Result<Self, String> {
        let port: u16 = env::var(GUI_PORT_ENV)
            .map_err(|_| format!("missing `{GUI_PORT_ENV}` environment variable"))?
            .parse()
            .map_err(|_| format!("invalid `{GUI_PORT_ENV}` port value"))?;
        let token = env::var(GUI_TOKEN_ENV)
            .map_err(|_| format!("missing `{GUI_TOKEN_ENV}` environment variable"))?;
        Ok(Self { port, token })
    }

    pub fn request(&self, action: UiAction) -> Result<BridgeResponse, String> {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port))
            .map_err(|err| format!("failed to connect to daemon bridge: {err}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));

        let action_json = serde_json::to_value(&action)
            .map_err(|err| format!("failed to serialize action: {err}"))?;
        let mut obj = action_json
            .as_object()
            .cloned()
            .ok_or_else(|| "action must serialize to a JSON object".to_string())?;
        obj.insert(
            "token".to_string(),
            serde_json::Value::String(self.token.clone()),
        );

        let mut payload = serde_json::to_string(&obj)
            .map_err(|err| format!("failed to encode bridge request: {err}"))?;
        payload.push('\n');

        stream
            .write_all(payload.as_bytes())
            .map_err(|err| format!("failed to send bridge request: {err}"))?;
        stream
            .flush()
            .map_err(|err| format!("failed to flush bridge request: {err}"))?;

        let mut line = String::new();
        let mut reader = BufReader::new(stream);
        reader
            .read_line(&mut line)
            .map_err(|err| format!("failed to read bridge response: {err}"))?;

        serde_json::from_str::<BridgeResponse>(&line)
            .map_err(|err| format!("failed to parse bridge response: {err}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn sample_snapshot() -> UiSnapshot {
        UiSnapshot {
            app_version: "0.1.0".to_string(),
            settings: UserSettings::default(),
            effective_app_id: config::DEFAULT_DISCORD_APP_ID.to_string(),
            default_app_id: config::DEFAULT_DISCORD_APP_ID.to_string(),
            autostart: false,
            apple_music_status: "Idle".to_string(),
            track: None,
            discord_connected: false,
            discord_status_label: "Discord: Waiting...".to_string(),
            sync_status: "Idle".to_string(),
            cache: CacheStats {
                entry_count: 3,
                file_size_bytes: 2048,
                path: r"C:\cache\itunes_cache.json".to_string(),
            },
            logs: vec!["started".to_string()],
        }
    }

    #[test]
    fn bridge_returns_snapshot_for_valid_token_and_rejects_invalid_token() {
        let (tx, _rx) = mpsc::channel();
        let server = UiBridgeServer::start(sample_snapshot(), tx, PathBuf::from(".")).unwrap();

        let valid = UiBridgeClient {
            port: server.port(),
            token: server.token().to_string(),
        };
        let resp = valid.request(UiAction::GetState).unwrap();
        assert!(resp.ok);
        assert_eq!(resp.snapshot.unwrap().cache.entry_count, 3);

        let invalid = UiBridgeClient {
            port: server.port(),
            token: "wrong-token".to_string(),
        };
        let err_resp = invalid.request(UiAction::GetState).unwrap();
        assert!(!err_resp.ok);
        assert_eq!(err_resp.error.as_deref(), Some("unauthorized"));
    }

    #[test]
    fn push_log_keeps_only_latest_lines() {
        let mut logs = Vec::new();
        for i in 0..(MAX_LOG_LINES + 15) {
            push_log(&mut logs, format!("line {i}"));
        }
        assert_eq!(logs.len(), MAX_LOG_LINES);
        assert_eq!(logs.first().unwrap(), "line 15");
        assert_eq!(logs.last().unwrap(), &format!("line {}", MAX_LOG_LINES + 14));
    }

    #[test]
    fn to_apple_music_app_uri_converts_web_links_and_rejects_other_hosts() {
        assert_eq!(
            to_apple_music_app_uri(Some("https://music.apple.com/us/album/foo/123?i=456&uo=4")),
            Ok("musics://music.apple.com/us/album/foo/123?i=456".to_string())
        );
        assert_eq!(
            to_apple_music_app_uri(Some("https://itunes.apple.com/us/artist/foo/789?uo=4")),
            Ok("musics://itunes.apple.com/us/artist/foo/789".to_string())
        );
        assert_eq!(
            to_apple_music_app_uri(Some("http://music.apple.com/us/album/foo/123")),
            Ok("music://music.apple.com/us/album/foo/123".to_string())
        );
        assert_eq!(to_apple_music_app_uri(None), Ok("music://".to_string()));
        assert_eq!(to_apple_music_app_uri(Some("  ")), Ok("music://".to_string()));
        assert!(to_apple_music_app_uri(Some("https://example.com/foo")).is_err());
    }

    #[test]
    fn derive_album_url_strips_track_query_params() {
        assert_eq!(
            derive_album_url("https://music.apple.com/us/album/giovane-k/1886101191?i=1886101194&uo=4"),
            Some("https://music.apple.com/us/album/giovane-k/1886101191".to_string())
        );
        assert_eq!(
            derive_album_url("https://music.apple.com/us/artist/visino-bianco/123"),
            None
        );
    }
}
