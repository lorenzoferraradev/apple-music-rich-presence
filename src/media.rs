use std::error::Error;
use std::fmt;

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};

const TICKS_PER_SEC: i64 = 10_000_000;
const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStatus {
    Closed,
    Opened,
    Changing,
    Stopped,
    Playing,
    Paused,
    Unknown,
}

impl fmt::Display for PlaybackStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            PlaybackStatus::Closed => "Closed",
            PlaybackStatus::Opened => "Opened",
            PlaybackStatus::Changing => "Changing",
            PlaybackStatus::Stopped => "Stopped",
            PlaybackStatus::Playing => "Playing",
            PlaybackStatus::Paused => "Paused",
            PlaybackStatus::Unknown => "Unknown",
        };
        f.write_str(label)
    }
}

impl From<GlobalSystemMediaTransportControlsSessionPlaybackStatus> for PlaybackStatus {
    fn from(status: GlobalSystemMediaTransportControlsSessionPlaybackStatus) -> Self {
        match status {
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Closed => {
                PlaybackStatus::Closed
            }
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Opened => {
                PlaybackStatus::Opened
            }
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Changing => {
                PlaybackStatus::Changing
            }
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Stopped => {
                PlaybackStatus::Stopped
            }
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing => {
                PlaybackStatus::Playing
            }
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused => {
                PlaybackStatus::Paused
            }
            _ => PlaybackStatus::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineInfo {
    pub position_secs: u64,
    pub duration_secs: u64,
    pub last_updated_unix_secs: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackInfo {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub status: PlaybackStatus,
    pub timeline: Option<TimelineInfo>,
    pub source_app_id: String,
}

impl TrackInfo {
    /// Returns a compact key representing track identity and playback state.
    pub fn summary_key(&self) -> (&str, &str, &str, PlaybackStatus) {
        (&self.title, &self.artist, &self.album, self.status)
    }
}

#[derive(Debug)]
pub enum MediaError {
    Windows(windows::core::Error),
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MediaError::Windows(err) => write!(f, "Windows SMTC error: {err}"),
        }
    }
}

impl Error for MediaError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            MediaError::Windows(err) => Some(err),
        }
    }
}

impl From<windows::core::Error> for MediaError {
    fn from(err: windows::core::Error) -> Self {
        MediaError::Windows(err)
    }
}

/// Reads active media sessions from Windows System Media Transport Controls (SMTC).
pub struct SmtcReader {
    manager: GlobalSystemMediaTransportControlsSessionManager,
}

impl SmtcReader {
    pub fn new() -> Result<Self, MediaError> {
        let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.get()?;
        Ok(Self { manager })
    }

    pub fn list_session_app_ids(&self) -> Result<Vec<String>, MediaError> {
        let sessions = self.manager.GetSessions()?;
        let mut ids = Vec::new();
        for session in sessions {
            ids.push(session.SourceAppUserModelId()?.to_string());
        }
        Ok(ids)
    }

    pub fn current_apple_music_track(&self) -> Result<Option<TrackInfo>, MediaError> {
        let Some((session, source_app_id, status)) = self.find_apple_music_session()? else {
            return Ok(None);
        };

        let props = session.TryGetMediaPropertiesAsync()?.get()?;
        let title = props.Title()?.to_string().trim().to_string();
        if title.is_empty() {
            return Ok(None);
        }

        let raw_artist = props.Artist()?.to_string();
        let raw_album = props.AlbumTitle()?.to_string();
        let album_artist = normalize_album_artist(&props.AlbumArtist()?.to_string());
        let (artist, album) = normalize_artist_and_album(&raw_artist, &raw_album);

        let timeline_props = session.GetTimelineProperties()?;
        let pos_ticks = timeline_props.Position()?.Duration;
        let end_ticks = timeline_props.EndTime()?.Duration;
        let last_updated_ticks = timeline_props.LastUpdatedTime()?.UniversalTime;
        let timeline = timeline_from_ticks(pos_ticks, end_ticks, last_updated_ticks);

        Ok(Some(TrackInfo {
            title,
            artist,
            album,
            album_artist,
            status,
            timeline,
            source_app_id,
        }))
    }

    fn find_apple_music_session(
        &self,
    ) -> Result<
        Option<(
            GlobalSystemMediaTransportControlsSession,
            String,
            PlaybackStatus,
        )>,
        MediaError,
    > {
        let sessions = self.manager.GetSessions()?;
        let mut fallback = None;

        for session in sessions {
            let app_id = session.SourceAppUserModelId()?.to_string();
            if !is_apple_music_app_id(&app_id) {
                continue;
            }

            let status = PlaybackStatus::from(session.GetPlaybackInfo()?.PlaybackStatus()?);
            if status == PlaybackStatus::Playing {
                return Ok(Some((session, app_id, status)));
            }

            if fallback.is_none() {
                fallback = Some((session, app_id, status));
            }
        }

        Ok(fallback)
    }
}

pub fn format_mm_ss(secs: u64) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

fn is_apple_music_app_id(app_id: &str) -> bool {
    app_id.to_ascii_lowercase().contains("applemusic")
}

fn normalize_artist_and_album(raw_artist: &str, raw_album: &str) -> (String, String) {
    let artist = raw_artist.trim();
    let album = raw_album.trim();

    if album.is_empty() {
        for sep in [" \u{2014} ", " \u{2013} "] {
            if let Some((a, alb)) = artist.split_once(sep) {
                return (a.trim().to_string(), alb.trim().to_string());
            }
        }
    }

    (artist.to_string(), album.to_string())
}

fn normalize_album_artist(raw_album_artist: &str) -> String {
    let trimmed = raw_album_artist.trim();
    for sep in [" \u{2014} ", " \u{2013} "] {
        if let Some((artist, _)) = trimmed.split_once(sep) {
            return artist.trim().to_string();
        }
    }
    trimmed.to_string()
}

fn timeline_from_ticks(
    position_100ns: i64,
    end_100ns: i64,
    last_updated_100ns: i64,
) -> Option<TimelineInfo> {
    if end_100ns <= 0 {
        return None;
    }

    let duration_secs = (end_100ns / TICKS_PER_SEC) as u64;
    if duration_secs == 0 {
        return None;
    }

    let position_secs = if position_100ns <= 0 {
        0
    } else {
        (position_100ns / TICKS_PER_SEC) as u64
    }
    .min(duration_secs);

    let last_updated_unix_secs = if last_updated_100ns > 0 {
        let ts = (last_updated_100ns / TICKS_PER_SEC) - WINDOWS_TO_UNIX_EPOCH_SECS;
        (ts > 0).then_some(ts)
    } else {
        None
    };

    Some(TimelineInfo {
        position_secs,
        duration_secs,
        last_updated_unix_secs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_apple_music_aumids() {
        assert!(is_apple_music_app_id(
            "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App"
        ));
        assert!(is_apple_music_app_id("AppleMusic.exe"));
        assert!(!is_apple_music_app_id("Spotify.exe"));
        assert!(!is_apple_music_app_id("msedge.exe"));
    }

    #[test]
    fn splits_em_dash_artist_when_album_is_empty() {
        let (artist, album) = normalize_artist_and_album("Daft Punk \u{2014} Discovery", "");
        assert_eq!(artist, "Daft Punk");
        assert_eq!(album, "Discovery");
    }

    #[test]
    fn keeps_artist_and_album_when_album_is_present() {
        let (artist, album) =
            normalize_artist_and_album("Daft Punk \u{2014} Live", "Alive 2007");
        assert_eq!(artist, "Daft Punk \u{2014} Live");
        assert_eq!(album, "Alive 2007");
    }

    #[test]
    fn converts_windows_ticks_to_timeline() {
        let position_ticks = 45 * TICKS_PER_SEC;
        let end_ticks = 200 * TICKS_PER_SEC;
        let unix_ts = 1_700_000_000_i64;
        let last_updated_ticks = (unix_ts + WINDOWS_TO_UNIX_EPOCH_SECS) * TICKS_PER_SEC;

        let timeline = timeline_from_ticks(position_ticks, end_ticks, last_updated_ticks).unwrap();
        assert_eq!(timeline.position_secs, 45);
        assert_eq!(timeline.duration_secs, 200);
        assert_eq!(timeline.last_updated_unix_secs, Some(unix_ts));
    }

    #[test]
    fn ignores_zero_duration_timeline() {
        assert_eq!(timeline_from_ticks(10 * TICKS_PER_SEC, 0, 0), None);
        assert_eq!(timeline_from_ticks(0, -5, 0), None);
    }

    #[test]
    fn formats_mm_ss_correctly() {
        assert_eq!(format_mm_ss(0), "00:00");
        assert_eq!(format_mm_ss(65), "01:05");
        assert_eq!(format_mm_ss(239), "03:59");
    }

    #[test]
    fn normalizes_em_dash_album_artist() {
        assert_eq!(
            normalize_album_artist("Visino Bianco \u{2014} GIOVANE K - Single"),
            "Visino Bianco"
        );
        assert_eq!(normalize_album_artist("Daft Punk"), "Daft Punk");
    }
}
