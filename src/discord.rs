use std::error::Error;
use std::fmt;

use discord_rich_presence::{
    DiscordIpc, DiscordIpcClient,
    activity::{Activity, ActivityType, Assets, Button, StatusDisplayType, Timestamps},
};

use crate::cache::TrackMetadata;
use crate::media::{PlaybackStatus, TimelineInfo, TrackInfo};

const MAX_DISCORD_TEXT_LEN: usize = 128;
const BUTTON_LABEL: &str = "Listen on Apple Music";
const ZERO_WIDTH_SPACE: char = '\u{200B}';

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
}

impl DiscordPresence {
    pub fn new(app_id: String) -> Self {
        Self {
            app_id,
            client: None,
            connected: false,
            has_active_presence: false,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub fn has_active_presence(&self) -> bool {
        self.has_active_presence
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

        self.has_active_presence = true;
        Ok(())
    }

    pub fn clear_presence(&mut self) -> Result<(), DiscordError> {
        if !self.has_active_presence {
            return Ok(());
        }

        if self.connected
            && let Some(client) = self.client.as_mut()
            && let Err(err) = client.clear_activity()
        {
            self.reset_connection();
            self.has_active_presence = false;
            return Err(DiscordError::Ipc(err.to_string()));
        }

        self.has_active_presence = false;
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
            .map_err(|err| DiscordError::Ipc(err.to_string()))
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
        let extra_elapsed = tl
            .last_updated_unix_secs
            .map(|ts| now_unix_secs.saturating_sub(ts).max(0) as u64)
            .unwrap_or(0);
        let effective_pos = tl.position_secs.saturating_add(extra_elapsed).min(tl.duration_secs);
        let start = now_unix_secs - (effective_pos as i64);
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
}
