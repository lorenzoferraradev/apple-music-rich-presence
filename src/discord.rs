use std::collections::VecDeque;
use std::error::Error;
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use discord_rich_presence::{
    DiscordIpc, DiscordIpcClient,
    activity::{Activity, ActivityType, Assets, Button, StatusDisplayType, Timestamps},
};
use serde_json::{Value, json};

use crate::cache::TrackMetadata;
use crate::media::{PlaybackStatus, TimelineInfo, TrackInfo};

const MAX_DISCORD_TEXT_LEN: usize = 128;
const BUTTON_LABEL: &str = "Listen on Apple Music";
const ZERO_WIDTH_SPACE: char = '\u{200B}';
const TIMESTAMP_JITTER_TOLERANCE_SECS: i64 = 3;
const RATE_LIMIT_MAX_UPDATES: usize = 4;
const RATE_LIMIT_WINDOW_SECS: i64 = 20;

/// Normalized Rich Presence payload derived from SMTC playback and iTunes metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresencePayload {
    pub details: String,
    pub state: String,
    pub large_image: Option<String>,
    pub large_text: Option<String>,
    /// `(start_unix_secs, end_unix_secs)` for Discord's progress bar.
    pub timestamps: Option<(i64, i64)>,
    /// `(label, url)` for Discord's clickable button.
    pub button: Option<(String, String)>,
}

impl PresencePayload {
    /// Returns `true` when two payloads match except for small timestamp rounding jitter.
    pub fn is_equivalent(&self, other: &PresencePayload) -> bool {
        if self.details != other.details
            || self.state != other.state
            || self.large_image != other.large_image
            || self.large_text != other.large_text
            || self.button != other.button
        {
            return false;
        }

        match (self.timestamps, other.timestamps) {
            (None, None) => true,
            (Some((s1, e1)), Some((s2, e2))) => {
                (s1 - s2).abs() <= TIMESTAMP_JITTER_TOLERANCE_SECS
                    && (e1 - e2).abs() <= TIMESTAMP_JITTER_TOLERANCE_SECS
            }
            _ => false,
        }
    }
}

struct RateLimiter {
    max_updates: usize,
    window_secs: i64,
    recent_unix_secs: VecDeque<i64>,
}

impl RateLimiter {
    fn new(max_updates: usize, window_secs: i64) -> Self {
        Self {
            max_updates,
            window_secs,
            recent_unix_secs: VecDeque::new(),
        }
    }

    fn prune(&mut self, now_unix_secs: i64) {
        while let Some(&oldest) = self.recent_unix_secs.front() {
            if now_unix_secs.saturating_sub(oldest) >= self.window_secs {
                self.recent_unix_secs.pop_front();
            } else {
                break;
            }
        }
    }

    fn can_send(&mut self, now_unix_secs: i64) -> bool {
        self.prune(now_unix_secs);
        self.recent_unix_secs.len() < self.max_updates
    }

    fn record(&mut self, now_unix_secs: i64) {
        self.prune(now_unix_secs);
        self.recent_unix_secs.push_back(now_unix_secs);
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn check_ipc_response(op: u32, payload: &Value) -> Result<(), DiscordError> {
    if op == 2 {
        return Err(DiscordError::Ipc(
            "Discord closed the IPC connection".to_string(),
        ));
    }

    if payload.get("evt").and_then(Value::as_str) == Some("ERROR") {
        let message = payload
            .get("data")
            .and_then(|d| d.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("unknown RPC error");
        return Err(DiscordError::Ipc(message.to_string()));
    }

    Ok(())
}

/// Drains Discord's acknowledgement frame so Windows' 4 KB Named Pipe buffer never fills up.
fn recv_ack(client: &mut DiscordIpcClient) -> Result<(), DiscordError> {
    for _ in 0..4 {
        let (op, payload) = client
            .recv()
            .map_err(|err| DiscordError::Ipc(err.to_string()))?;
        if op == 3 {
            // Respond to IPC PING with PONG and keep waiting for the command reply.
            client
                .send(json!({}), 4)
                .map_err(|err| DiscordError::Ipc(err.to_string()))?;
            continue;
        }
        return check_ipc_response(op, &payload);
    }

    Err(DiscordError::Ipc(
        "did not receive acknowledgement from Discord IPC".to_string(),
    ))
}

#[derive(Debug)]
pub enum DiscordError {
    Ipc(String),
}

impl fmt::Display for DiscordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DiscordError::Ipc(msg) => write!(f, "Discord IPC error: {msg}"),
        }
    }
}

impl Error for DiscordError {}

/// Manages the local Discord Desktop IPC connection and Rich Presence lifecycle.
pub struct DiscordPresence {
    app_id: String,
    client: Option<DiscordIpcClient>,
    connected: bool,
    has_active_presence: bool,
    rate_limiter: RateLimiter,
}

impl DiscordPresence {
    pub fn new(app_id: String) -> Self {
        Self {
            app_id,
            client: None,
            connected: false,
            has_active_presence: false,
            rate_limiter: RateLimiter::new(RATE_LIMIT_MAX_UPDATES, RATE_LIMIT_WINDOW_SECS),
        }
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub fn has_active_presence(&self) -> bool {
        self.has_active_presence
    }

    pub fn can_send_now(&mut self, now_unix_secs: i64) -> bool {
        self.rate_limiter.can_send(now_unix_secs)
    }

    pub fn try_connect(&mut self) -> Result<(), DiscordError> {
        if self.connected {
            return Ok(());
        }

        let mut client = DiscordIpcClient::new(&self.app_id);
        client
            .connect()
            .map_err(|err| DiscordError::Ipc(err.to_string()))?;

        self.client = Some(client);
        self.connected = true;
        Ok(())
    }

    pub fn set_presence(&mut self, payload: &PresencePayload) -> Result<(), DiscordError> {
        if !self.connected {
            self.try_connect()?;
        }

        if let Err(first_err) = self.send_activity(payload) {
            self.reset_connection();
            self.try_connect().map_err(|_| first_err)?;
            self.send_activity(payload)?;
        }

        self.rate_limiter.record(now_unix_secs());
        self.has_active_presence = true;
        Ok(())
    }

    pub fn clear_presence(&mut self) -> Result<(), DiscordError> {
        if !self.has_active_presence {
            return Ok(());
        }

        let clear_result = if self.connected {
            if let Some(client) = self.client.as_mut() {
                client
                    .clear_activity()
                    .map_err(|err| DiscordError::Ipc(err.to_string()))
                    .and_then(|()| recv_ack(client))
            } else {
                Ok(())
            }
        } else {
            Ok(())
        };

        self.has_active_presence = false;
        if let Err(err) = clear_result {
            self.reset_connection();
            return Err(err);
        }

        Ok(())
    }

    fn send_activity(&mut self, payload: &PresencePayload) -> Result<(), DiscordError> {
        let client = self
            .client
            .as_mut()
            .ok_or_else(|| DiscordError::Ipc("not connected".to_string()))?;

        let mut activity = Activity::new()
            .name("Apple Music")
            .activity_type(ActivityType::Listening)
            .status_display_type(StatusDisplayType::Name)
            .details(&payload.details)
            .state(&payload.state);

        if payload.large_image.is_some() || payload.large_text.is_some() {
            let mut assets = Assets::new();
            if let Some(image_url) = &payload.large_image {
                assets = assets.large_image(image_url);
            }
            if let Some(hover_text) = &payload.large_text {
                assets = assets.large_text(hover_text);
            }
            if let Some((_, url)) = &payload.button {
                assets = assets.large_url(url);
            }
            activity = activity.assets(assets);
        }

        if let Some((start_secs, end_secs)) = payload.timestamps {
            // `discord-rich-presence` 1.x expects Unix timestamps in milliseconds.
            activity = activity.timestamps(
                Timestamps::new()
                    .start(start_secs * 1000)
                    .end(end_secs * 1000),
            );
        }

        if let Some((label, url)) = &payload.button {
            activity = activity
                .details_url(url)
                .buttons(vec![Button::new(label, url)]);
        }

        client
            .set_activity(activity)
            .map_err(|err| DiscordError::Ipc(err.to_string()))?;

        recv_ack(client)
    }

    fn reset_connection(&mut self) {
        if let Some(mut client) = self.client.take() {
            let _ = client.close();
        }
        self.connected = false;
    }
}

impl Drop for DiscordPresence {
    fn drop(&mut self) {
        let _ = self.clear_presence();
        self.reset_connection();
    }
}

/// Sanitizes a text field for Discord Rich Presence (2..=`max_chars` characters).
pub fn sanitize_discord_text(input: &str, max_chars: usize) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() || max_chars == 0 {
        return None;
    }

    let char_count = trimmed.chars().count();
    let mut sanitized = if char_count > max_chars {
        let keep = max_chars.saturating_sub(3);
        let mut truncated: String = trimmed.chars().take(keep).collect();
        if max_chars >= 3 {
            truncated.push_str("...");
        }
        truncated
    } else {
        trimmed.to_string()
    };

    if sanitized.chars().count() == 1 && max_chars >= 2 {
        sanitized.push(ZERO_WIDTH_SPACE);
    }

    Some(sanitized)
}

/// Computes `(start_unix_secs, end_unix_secs)` from SMTC timeline or iTunes duration fallback.
pub fn compute_timestamps(
    timeline: Option<&TimelineInfo>,
    itunes_duration_ms: Option<u64>,
    fallback_start_unix_secs: i64,
    now_unix_secs: i64,
) -> Option<(i64, i64)> {
    if let Some(tl) = timeline
        && tl.duration_secs > 0
    {
        let start = if let Some(ts) = tl.last_updated_unix_secs {
            let elapsed = tl
                .position_secs
                .saturating_add(now_unix_secs.saturating_sub(ts).max(0) as u64);
            if elapsed < tl.duration_secs {
                ts - (tl.position_secs as i64)
            } else {
                now_unix_secs - (tl.duration_secs as i64)
            }
        } else {
            now_unix_secs - (tl.position_secs.min(tl.duration_secs) as i64)
        };
        let end = start + (tl.duration_secs as i64);
        return Some((start, end));
    }

    if let Some(ms) = itunes_duration_ms
        && ms >= 1000
    {
        let duration_secs = (ms / 1000) as i64;
        let start = fallback_start_unix_secs;
        let end = start + duration_secs;
        return Some((start, end));
    }

    None
}

/// Builds a `PresencePayload` when a track is actively playing, or `None` when paused/stopped.
pub fn build_presence_payload(
    track: &TrackInfo,
    metadata: Option<&TrackMetadata>,
    fallback_start_unix_secs: i64,
    now_unix_secs: i64,
) -> Option<PresencePayload> {
    if track.status != PlaybackStatus::Playing {
        return None;
    }

    let details = sanitize_discord_text(&track.title, MAX_DISCORD_TEXT_LEN)?;
    let state = sanitize_discord_text(&track.artist, MAX_DISCORD_TEXT_LEN)?;

    let large_image = metadata.and_then(|m| m.artwork_url.clone());
    let hover_source = if !track.album.trim().is_empty() {
        track.album.as_str()
    } else {
        "Apple Music"
    };
    let large_text = sanitize_discord_text(hover_source, MAX_DISCORD_TEXT_LEN);

    let timestamps = compute_timestamps(
        track.timeline.as_ref(),
        metadata.and_then(|m| m.duration_ms),
        fallback_start_unix_secs,
        now_unix_secs,
    );

    let button = metadata
        .and_then(|m| m.track_url.as_ref())
        .map(|url| (BUTTON_LABEL.to_string(), url.clone()));

    Some(PresencePayload {
        details,
        state,
        large_image,
        large_text,
        timestamps,
        button,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_track(status: PlaybackStatus, timeline: Option<TimelineInfo>) -> TrackInfo {
        TrackInfo {
            title: "GIOVANE K".to_string(),
            artist: "Visino Bianco".to_string(),
            album: "GIOVANE K - Single".to_string(),
            album_artist: "Visino Bianco".to_string(),
            status,
            timeline,
            source_app_id: "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App".to_string(),
        }
    }

    fn sample_metadata() -> TrackMetadata {
        TrackMetadata {
            artwork_url: Some("https://is1-ssl.mzstatic.com/image/thumb/600x600bb.jpg".to_string()),
            track_url: Some("https://music.apple.com/us/album/giovane-k/1886101191".to_string()),
            matched_title: "GIOVANE K".to_string(),
            matched_artist: "Visino Bianco".to_string(),
            matched_album: Some("GIOVANE K - Single".to_string()),
            duration_ms: Some(135_000),
        }
    }

    #[test]
    fn builds_listening_payload_for_playing_track_with_metadata() {
        let track = sample_track(PlaybackStatus::Playing, None);
        let meta = sample_metadata();

        let payload = build_presence_payload(&track, Some(&meta), 1_000, 1_010).unwrap();
        assert_eq!(payload.details, "GIOVANE K");
        assert_eq!(payload.state, "Visino Bianco");
        assert_eq!(
            payload.large_image.as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/600x600bb.jpg")
        );
        assert_eq!(payload.large_text.as_deref(), Some("GIOVANE K - Single"));
        assert_eq!(payload.timestamps, Some((1_000, 1_135)));
        assert_eq!(
            payload.button,
            Some((
                "Listen on Apple Music".to_string(),
                "https://music.apple.com/us/album/giovane-k/1886101191".to_string()
            ))
        );
    }

    #[test]
    fn returns_none_when_track_is_paused_or_stopped() {
        let meta = sample_metadata();
        assert!(
            build_presence_payload(&sample_track(PlaybackStatus::Paused, None), Some(&meta), 0, 10)
                .is_none()
        );
        assert!(
            build_presence_payload(
                &sample_track(PlaybackStatus::Stopped, None),
                Some(&meta),
                0,
                10
            )
            .is_none()
        );
    }

    #[test]
    fn computes_timestamps_from_smtc_timeline() {
        let tl = TimelineInfo {
            position_secs: 30,
            duration_secs: 180,
            last_updated_unix_secs: Some(2_000),
        };
        let ts = compute_timestamps(Some(&tl), Some(999_000), 1_000, 2_015);
        assert_eq!(ts, Some((2_015 - 45, 2_015 - 45 + 180)));
    }

    #[test]
    fn falls_back_to_itunes_duration_when_smtc_timeline_missing() {
        let ts = compute_timestamps(None, Some(135_900), 5_000, 5_020);
        assert_eq!(ts, Some((5_000, 5_135)));
    }

    #[test]
    fn sanitizes_short_and_overlong_discord_fields() {
        assert_eq!(sanitize_discord_text("   ", 128), None);
        assert_eq!(
            sanitize_discord_text("A", 128),
            Some(format!("A{ZERO_WIDTH_SPACE}"))
        );

        let long = "x".repeat(150);
        let sanitized = sanitize_discord_text(&long, 128).unwrap();
        assert_eq!(sanitized.chars().count(), 128);
        assert!(sanitized.ends_with("..."));
    }

    #[test]
    fn treats_small_timestamp_jitter_as_equivalent() {
        let track = sample_track(PlaybackStatus::Playing, None);
        let meta = sample_metadata();

        let p1 = build_presence_payload(&track, Some(&meta), 1_000, 1_010).unwrap();
        let p2 = build_presence_payload(&track, Some(&meta), 1_002, 1_012).unwrap();
        let p3 = build_presence_payload(&track, Some(&meta), 1_010, 1_020).unwrap();

        assert!(p1.is_equivalent(&p2));
        assert!(!p1.is_equivalent(&p3));
    }

    #[test]
    fn rate_limiter_enforces_window_and_recovers() {
        let mut limiter = RateLimiter::new(4, 20);
        assert!(limiter.can_send(100));
        limiter.record(100);
        limiter.record(102);
        limiter.record(104);
        assert!(limiter.can_send(106));
        limiter.record(106);

        assert!(!limiter.can_send(110));
        assert!(limiter.can_send(120));
    }

    #[test]
    fn checks_discord_ipc_error_and_close_responses() {
        let ok_payload = json!({ "cmd": "SET_ACTIVITY", "evt": null, "data": {} });
        assert!(check_ipc_response(1, &ok_payload).is_ok());

        let err_payload = json!({
            "cmd": "SET_ACTIVITY",
            "evt": "ERROR",
            "data": { "code": 4000, "message": "Invalid payload" }
        });
        let err = check_ipc_response(1, &err_payload).unwrap_err();
        assert!(err.to_string().contains("Invalid payload"));

        assert!(check_ipc_response(2, &ok_payload).is_err());
    }
}
