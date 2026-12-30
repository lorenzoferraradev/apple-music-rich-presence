use std::error::Error;
use std::fmt;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use discord_rich_presence::{
    DiscordIpc, DiscordIpcClient,
    activity::{Activity, ActivityType, Assets, Button, StatusDisplayType, Timestamps},
};
use serde_json::{Value, json};

use crate::cache::TrackMetadata;
use crate::config::DisplayStyle;
use crate::media::{PlaybackStatus, TimelineInfo, TrackInfo};

const MAX_DISCORD_TEXT_LEN: usize = 128;
const BUTTON_LABEL: &str = "Listen on Apple Music";
const ZERO_WIDTH_SPACE: char = '\u{200B}';
const TIMESTAMP_JITTER_TOLERANCE_SECS: i64 = 3;
#[cfg(test)]
pub const PRESENCE_DEBOUNCE_MS: u64 = 2_000;
pub const PRESENCE_COOLDOWN_MS: u64 = 16_000;

/// Structured acknowledgement returned by Discord's local IPC pipe.
#[derive(Debug, Clone)]
pub struct IpcReply {
    pub opcode: u32,
    pub cmd: Option<String>,
    pub evt: Option<String>,
    pub echoed_details: Option<String>,
    pub raw_json: String,
    pub elapsed_ms: u128,
}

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
    pub display_style: DisplayStyle,
}

impl PresencePayload {
    /// Returns `true` when two payloads match except for small timestamp rounding jitter.
    pub fn is_equivalent(&self, other: &PresencePayload) -> bool {
        if self.details != other.details
            || self.state != other.state
            || self.large_image != other.large_image
            || self.large_text != other.large_text
            || self.button != other.button
            || self.display_style != other.display_style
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

fn desired_equivalent(a: &Option<PresencePayload>, b: &Option<PresencePayload>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(p1), Some(p2)) => p1.is_equivalent(p2),
        _ => false,
    }
}

/// Decision returned by [`PresenceScheduler::poll_ready`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchedulerDecision<'a> {
    Idle,
    Wait {
        target: &'a Option<PresencePayload>,
        remaining_ms: u64,
        waiting_for_debounce: bool,
    },
    Ready(&'a Option<PresencePayload>),
}

/// Combines a 2-second trailing debounce with Discord's 16-second global cooldown.
///
/// Rapid track skips reset the debounce timer so intermediate tracks are skipped completely,
/// while the cooldown prevents Discord Desktop from silently dropping `SET_ACTIVITY` updates.
pub struct PresenceScheduler {
    debounce_ms: u64,
    cooldown_ms: u64,
    last_sent: Option<PresencePayload>,
    last_sent_at_ms: Option<u64>,
    pending_desired: Option<Option<PresencePayload>>,
    pending_since_ms: Option<u64>,
}

impl PresenceScheduler {
    #[cfg(test)]
    pub fn new() -> Self {
        Self::with_timings(PRESENCE_DEBOUNCE_MS, PRESENCE_COOLDOWN_MS)
    }

    pub fn with_timings(debounce_ms: u64, cooldown_ms: u64) -> Self {
        Self {
            debounce_ms,
            cooldown_ms,
            last_sent: None,
            last_sent_at_ms: None,
            pending_desired: None,
            pending_since_ms: None,
        }
    }

    pub fn observe(&mut self, desired: Option<PresencePayload>, now_ms: u64, force_resync: bool) {
        if !force_resync && desired_equivalent(&desired, &self.last_sent) {
            self.pending_desired = None;
            self.pending_since_ms = None;
            return;
        }

        if let Some(prev_pending) = &self.pending_desired
            && desired_equivalent(&desired, prev_pending)
        {
            // Keep the existing debounce timer running while refreshing the latest payload snapshot.
            self.pending_desired = Some(desired);
            return;
        }

        self.pending_desired = Some(desired);
        self.pending_since_ms = Some(now_ms);
    }

    pub fn poll_ready(&self, now_ms: u64) -> SchedulerDecision<'_> {
        let (Some(target), Some(changed_at)) = (&self.pending_desired, self.pending_since_ms)
        else {
            return SchedulerDecision::Idle;
        };

        let debounce_ready_at = changed_at.saturating_add(self.debounce_ms);
        let cooldown_ready_at = self
            .last_sent_at_ms
            .map(|t| t.saturating_add(self.cooldown_ms))
            .unwrap_or(0);
        let ready_at = debounce_ready_at.max(cooldown_ready_at);

        if now_ms >= ready_at {
            SchedulerDecision::Ready(target)
        } else {
            SchedulerDecision::Wait {
                target,
                remaining_ms: ready_at - now_ms,
                waiting_for_debounce: debounce_ready_at >= cooldown_ready_at,
            }
        }
    }

    pub fn mark_sent(&mut self, sent: Option<PresencePayload>, now_ms: u64) {
        self.last_sent = sent;
        self.last_sent_at_ms = Some(now_ms);
        self.pending_desired = None;
        self.pending_since_ms = None;
    }

    pub fn mark_cleared_without_ipc(&mut self) {
        self.last_sent = None;
        self.pending_desired = None;
        self.pending_since_ms = None;
    }

    pub fn reset_sent_state(&mut self) {
        self.last_sent = None;
    }

    pub fn reset_all(&mut self) {
        self.last_sent = None;
        self.last_sent_at_ms = None;
        self.pending_desired = None;
        self.pending_since_ms = None;
    }

    pub fn set_debounce_ms(&mut self, debounce_ms: u64) {
        self.debounce_ms = debounce_ms;
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn check_ipc_response(op: u32, payload: &Value, raw_json: &str) -> Result<(), DiscordError> {
    if op == 2 {
        return Err(DiscordError::Ipc(format!(
            "Discord closed the IPC connection (raw={raw_json})"
        )));
    }

    if payload.get("evt").and_then(Value::as_str) == Some("ERROR") {
        let message = payload
            .get("data")
            .and_then(|d| d.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("unknown RPC error");
        return Err(DiscordError::Ipc(format!("{message} (raw={raw_json})")));
    }

    Ok(())
}

/// Drains Discord's acknowledgement frame so Windows' 4 KB Named Pipe buffer never fills up.
fn recv_ack(client: &mut DiscordIpcClient) -> Result<IpcReply, DiscordError> {
    let started = Instant::now();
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
        let raw_json = payload.to_string();
        check_ipc_response(op, &payload, &raw_json)?;
        return Ok(IpcReply {
            opcode: op,
            cmd: payload
                .get("cmd")
                .and_then(Value::as_str)
                .map(str::to_string),
            evt: payload
                .get("evt")
                .and_then(Value::as_str)
                .map(str::to_string),
            echoed_details: payload
                .get("data")
                .and_then(|d| d.get("details"))
                .and_then(Value::as_str)
                .map(str::to_string),
            raw_json,
            elapsed_ms: started.elapsed().as_millis(),
        });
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
    last_send_unix_secs: Option<i64>,
}

impl DiscordPresence {
    pub fn new(app_id: String) -> Self {
        Self {
            app_id,
            client: None,
            connected: false,
            has_active_presence: false,
            last_send_unix_secs: None,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub fn has_active_presence(&self) -> bool {
        self.has_active_presence
    }

    pub fn set_app_id(&mut self, app_id: String) {
        if self.app_id != app_id {
            self.disconnect();
            self.app_id = app_id;
        }
    }

    /// Fully closes the Discord IPC pipe (same effect as exiting the app),
    /// causing Discord Desktop to remove the Rich Presence immediately.
    pub fn disconnect(&mut self) {
        self.reset_connection();
        self.has_active_presence = false;
        self.last_send_unix_secs = None;
    }

    pub fn seconds_since_last_send(&self, now_unix_secs: i64) -> Option<i64> {
        self.last_send_unix_secs
            .map(|last| now_unix_secs.saturating_sub(last))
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

    pub fn set_presence(&mut self, payload: &PresencePayload) -> Result<IpcReply, DiscordError> {
        if !self.connected {
            self.try_connect()?;
        }

        let reply = match self.send_activity(payload) {
            Ok(reply) => reply,
            Err(first_err) => {
                self.reset_connection();
                self.try_connect().map_err(|_| first_err)?;
                self.send_activity(payload)?
            }
        };

        let now = now_unix_secs();
        self.last_send_unix_secs = Some(now);
        self.has_active_presence = true;
        Ok(reply)
    }

    pub fn clear_presence(&mut self) -> Result<Option<IpcReply>, DiscordError> {
        if !self.has_active_presence {
            return Ok(None);
        }

        let clear_result = if self.connected {
            if let Some(client) = self.client.as_mut() {
                client
                    .clear_activity()
                    .map_err(|err| DiscordError::Ipc(err.to_string()))
                    .and_then(|()| recv_ack(client).map(Some))
            } else {
                Ok(None)
            }
        } else {
            Ok(None)
        };

        let now = now_unix_secs();
        self.last_send_unix_secs = Some(now);
        self.has_active_presence = false;
        match clear_result {
            Ok(reply) => Ok(reply),
            Err(err) => {
                self.reset_connection();
                Err(err)
            }
        }
    }

    fn send_activity(&mut self, payload: &PresencePayload) -> Result<IpcReply, DiscordError> {
        let client = self
            .client
            .as_mut()
            .ok_or_else(|| DiscordError::Ipc("not connected".to_string()))?;

        let display_type = match payload.display_style {
            DisplayStyle::AppName => StatusDisplayType::Name,
            DisplayStyle::Artist => StatusDisplayType::State,
            DisplayStyle::Track | DisplayStyle::TrackArtist => StatusDisplayType::Details,
        };

        let mut activity = Activity::new()
            .name("Apple Music")
            .activity_type(ActivityType::Listening)
            .status_display_type(display_type)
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
    display_style: DisplayStyle,
    show_button: bool,
) -> Option<PresencePayload> {
    if track.status != PlaybackStatus::Playing {
        return None;
    }

    let title = sanitize_discord_text(&track.title, MAX_DISCORD_TEXT_LEN)?;
    let artist = sanitize_discord_text(&track.artist, MAX_DISCORD_TEXT_LEN)?;

    let (details, state) = match display_style {
        DisplayStyle::TrackArtist => {
            let combined = sanitize_discord_text(
                &format!("{} - {}", track.title.trim(), track.artist.trim()),
                MAX_DISCORD_TEXT_LEN,
            )?;
            let secondary = if !track.album.trim().is_empty() {
                sanitize_discord_text(&track.album, MAX_DISCORD_TEXT_LEN)
                    .unwrap_or_else(|| "Apple Music".to_string())
            } else {
                "Apple Music".to_string()
            };
            (combined, secondary)
        }
        _ => (title, artist),
    };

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

    let button = if show_button {
        metadata
            .and_then(|m| m.track_url.as_ref())
            .map(|url| (BUTTON_LABEL.to_string(), url.clone()))
    } else {
        None
    };

    Some(PresencePayload {
        details,
        state,
        large_image,
        large_text,
        timestamps,
        button,
        display_style,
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
            artist_url: None,
            album_url: None,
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

        let payload = build_presence_payload(
            &track,
            Some(&meta),
            1_000,
            1_010,
            DisplayStyle::AppName,
            true,
        )
        .unwrap();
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
        assert_eq!(payload.display_style, DisplayStyle::AppName);
    }

    #[test]
    fn omits_button_when_disabled_and_tracks_display_style() {
        let track = sample_track(PlaybackStatus::Playing, None);
        let meta = sample_metadata();

        let p_app = build_presence_payload(
            &track,
            Some(&meta),
            1_000,
            1_010,
            DisplayStyle::AppName,
            false,
        )
        .unwrap();
        let p_artist = build_presence_payload(
            &track,
            Some(&meta),
            1_000,
            1_010,
            DisplayStyle::Artist,
            false,
        )
        .unwrap();

        assert_eq!(p_app.button, None);
        assert!(!p_app.is_equivalent(&p_artist));
    }

    #[test]
    fn builds_track_artist_display_style_payload() {
        let track = sample_track(PlaybackStatus::Playing, None);
        let meta = sample_metadata();

        let p_track = build_presence_payload(
            &track,
            Some(&meta),
            1_000,
            1_010,
            DisplayStyle::Track,
            true,
        )
        .unwrap();
        let p_track_artist = build_presence_payload(
            &track,
            Some(&meta),
            1_000,
            1_010,
            DisplayStyle::TrackArtist,
            true,
        )
        .unwrap();

        assert_eq!(p_track_artist.details, "GIOVANE K - Visino Bianco");
        assert_eq!(p_track_artist.state, "GIOVANE K - Single");
        assert_eq!(p_track_artist.display_style, DisplayStyle::TrackArtist);
        assert!(!p_track_artist.is_equivalent(&p_track));

        let mut no_album_track = track;
        no_album_track.album = String::new();
        let p_fallback = build_presence_payload(
            &no_album_track,
            Some(&meta),
            1_000,
            1_010,
            DisplayStyle::TrackArtist,
            true,
        )
        .unwrap();
        assert_eq!(p_fallback.state, "Apple Music");
    }

    #[test]
    fn returns_none_when_track_is_paused_or_stopped() {
        let meta = sample_metadata();
        assert!(
            build_presence_payload(
                &sample_track(PlaybackStatus::Paused, None),
                Some(&meta),
                0,
                10,
                DisplayStyle::AppName,
                true,
            )
            .is_none()
        );
        assert!(
            build_presence_payload(
                &sample_track(PlaybackStatus::Stopped, None),
                Some(&meta),
                0,
                10,
                DisplayStyle::AppName,
                true,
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

        let p1 = build_presence_payload(
            &track,
            Some(&meta),
            1_000,
            1_010,
            DisplayStyle::AppName,
            true,
        )
        .unwrap();
        let p2 = build_presence_payload(
            &track,
            Some(&meta),
            1_002,
            1_012,
            DisplayStyle::AppName,
            true,
        )
        .unwrap();
        let p3 = build_presence_payload(
            &track,
            Some(&meta),
            1_010,
            1_020,
            DisplayStyle::AppName,
            true,
        )
        .unwrap();

        assert!(p1.is_equivalent(&p2));
        assert!(!p1.is_equivalent(&p3));
    }

    fn named_payload(title: &str) -> PresencePayload {
        PresencePayload {
            details: title.to_string(),
            state: "Artist".to_string(),
            large_image: None,
            large_text: Some("Album".to_string()),
            timestamps: Some((1_000, 1_180)),
            button: None,
            display_style: DisplayStyle::AppName,
        }
    }

    #[test]
    fn scheduler_waits_2s_debounce_before_first_send() {
        let mut sched = PresenceScheduler::new();
        let song1 = Some(named_payload("Song 1"));

        sched.observe(song1.clone(), 0, false);
        assert!(matches!(
            sched.poll_ready(1_500),
            SchedulerDecision::Wait {
                remaining_ms: 500,
                waiting_for_debounce: true,
                ..
            }
        ));
        assert_eq!(sched.poll_ready(2_000), SchedulerDecision::Ready(&song1));
    }

    #[test]
    fn scheduler_resets_2s_debounce_and_skips_intermediate_song() {
        let mut sched = PresenceScheduler::new();
        let song1 = Some(named_payload("Song 1"));
        let song2 = Some(named_payload("Song 2"));
        let song3 = Some(named_payload("Song 3"));

        // Song 1 was sent long ago, so global cooldown is already free.
        sched.mark_sent(song1, 0);

        sched.observe(song2, 60_000, false);
        assert!(matches!(
            sched.poll_ready(61_000),
            SchedulerDecision::Wait {
                remaining_ms: 1_000,
                waiting_for_debounce: true,
                ..
            }
        ));

        // User skips to Song 3 before the 2s debounce expires -> timer resets, Song 2 skipped.
        sched.observe(song3.clone(), 61_000, false);
        assert!(matches!(
            sched.poll_ready(62_500),
            SchedulerDecision::Wait {
                remaining_ms: 500,
                waiting_for_debounce: true,
                ..
            }
        ));
        assert_eq!(sched.poll_ready(63_000), SchedulerDecision::Ready(&song3));
    }

    #[test]
    fn scheduler_respects_max_of_16s_cooldown_and_2s_debounce() {
        let mut sched = PresenceScheduler::new();
        let song1 = Some(named_payload("Song 1"));
        let song2 = Some(named_payload("Song 2"));

        // Case A: change at +10s -> debounce ends at +12s, cooldown ends at +16s -> ready at +16s.
        sched.mark_sent(song1.clone(), 0);
        sched.observe(song2.clone(), 10_000, false);
        assert!(matches!(
            sched.poll_ready(12_000),
            SchedulerDecision::Wait {
                remaining_ms: 4_000,
                waiting_for_debounce: false,
                ..
            }
        ));
        assert_eq!(sched.poll_ready(16_000), SchedulerDecision::Ready(&song2));

        // Case B: change at +15s -> cooldown ends at +16s, debounce ends at +17s -> ready at +17s.
        sched.mark_sent(song1, 0);
        sched.observe(song2.clone(), 15_000, false);
        assert!(matches!(
            sched.poll_ready(16_000),
            SchedulerDecision::Wait {
                remaining_ms: 1_000,
                waiting_for_debounce: true,
                ..
            }
        ));
        assert_eq!(sched.poll_ready(17_000), SchedulerDecision::Ready(&song2));
    }

    #[test]
    fn scheduler_cancels_pending_change_if_reverted_within_debounce() {
        let mut sched = PresenceScheduler::new();
        let song1 = Some(named_payload("Song 1"));

        sched.mark_sent(song1.clone(), 0);
        // Brief pause at t=30s...
        sched.observe(None, 30_000, false);
        assert!(matches!(
            sched.poll_ready(31_000),
            SchedulerDecision::Wait { .. }
        ));
        // ...resumed at t=31s before the 2s debounce expires -> cancelled cleanly.
        sched.observe(song1, 31_000, false);
        assert_eq!(sched.poll_ready(35_000), SchedulerDecision::Idle);
    }

    #[test]
    fn scheduler_reset_all_clears_pending_and_cooldown() {
        let mut sched = PresenceScheduler::new();
        let song1 = Some(named_payload("Song 1"));
        let song2 = Some(named_payload("Song 2"));

        sched.mark_sent(song1, 10_000);
        sched.observe(song2.clone(), 11_000, false);
        assert!(matches!(
            sched.poll_ready(12_000),
            SchedulerDecision::Wait { .. }
        ));

        sched.reset_all();
        assert_eq!(sched.poll_ready(12_000), SchedulerDecision::Idle);

        // After reset_all, cooldown is gone so only the 2s debounce applies.
        sched.observe(song2.clone(), 12_000, false);
        assert_eq!(sched.poll_ready(14_000), SchedulerDecision::Ready(&song2));
    }

    #[test]
    fn checks_discord_ipc_error_and_close_responses() {
        let ok_payload = json!({ "cmd": "SET_ACTIVITY", "evt": null, "data": {} });
        let ok_raw = ok_payload.to_string();
        assert!(check_ipc_response(1, &ok_payload, &ok_raw).is_ok());

        let err_payload = json!({
            "cmd": "SET_ACTIVITY",
            "evt": "ERROR",
            "data": { "code": 4000, "message": "Invalid payload" }
        });
        let err_raw = err_payload.to_string();
        let err = check_ipc_response(1, &err_payload, &err_raw).unwrap_err();
        assert!(err.to_string().contains("Invalid payload"));

        assert!(check_ipc_response(2, &ok_payload, &ok_raw).is_err());
    }
}
