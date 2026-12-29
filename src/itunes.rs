use std::error::Error;
use std::fmt;
use std::path::Path;
use std::time::Duration;

use reqwest::blocking::Client;
use serde::Deserialize;

use crate::cache::{MetadataCache, TrackMetadata};

const ITUNES_SEARCH_URL: &str = "https://itunes.apple.com/search";
const ARTWORK_SIZE_PX: u32 = 600;
const MIN_MATCH_SCORE: i32 = 80;

/// Result of a track metadata lookup, including whether it came from the local cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupOutcome {
    pub metadata: Option<TrackMetadata>,
    pub from_cache: bool,
}

#[derive(Debug)]
pub enum ItunesError {
    Http(reqwest::Error),
}

impl fmt::Display for ItunesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ItunesError::Http(err) => write!(f, "iTunes Search API request failed: {err}"),
        }
    }
}

impl Error for ItunesError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            ItunesError::Http(err) => Some(err),
        }
    }
}

impl From<reqwest::Error> for ItunesError {
    fn from(err: reqwest::Error) -> Self {
        ItunesError::Http(err)
    }
}

#[derive(Debug, Deserialize)]
struct ItunesSearchResponse {
    #[serde(default)]
    results: Vec<ItunesTrackResult>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItunesTrackResult {
    track_name: Option<String>,
    artist_name: Option<String>,
    collection_name: Option<String>,
    #[serde(rename = "artworkUrl100")]
    artwork_url100: Option<String>,
    #[serde(rename = "artworkUrl60")]
    artwork_url60: Option<String>,
    track_view_url: Option<String>,
    collection_view_url: Option<String>,
    track_time_millis: Option<u64>,
}

/// Client for querying the iTunes Search API with a persistent local cache.
pub struct ItunesClient {
    http: Client,
    cache: MetadataCache,
}

impl ItunesClient {
    pub fn new() -> Result<Self, ItunesError> {
        let http = Client::builder()
            .timeout(Duration::from_secs(8))
            .user_agent(concat!(
                "apple-music-rich-presence/",
                env!("CARGO_PKG_VERSION")
            ))
            .build()?;
        let cache = MetadataCache::load(MetadataCache::default_path());

        Ok(Self { http, cache })
    }

    pub fn cache_path(&self) -> &Path {
        self.cache.path()
    }

    /// Looks up high-resolution artwork and an Apple Music link for a track.
    pub fn lookup(
        &mut self,
        title: &str,
        artist: &str,
        album: &str,
    ) -> Result<LookupOutcome, ItunesError> {
        if let Some(cached) = self.cache.get(title, artist, album) {
            return Ok(LookupOutcome {
                metadata: cached,
                from_cache: true,
            });
        }

        let has_album = !album.trim().is_empty();
        let primary_term = if has_album {
            format!("{title} {artist} {album}")
        } else {
            format!("{title} {artist}")
        };

        let primary_results = self.search(&primary_term)?;
        let mut best_match =
            select_best_match(&primary_results, title, artist, album).map(to_track_metadata);

        if best_match.is_none() && has_album {
            let fallback_term = format!("{title} {artist}");
            let fallback_results = self.search(&fallback_term)?;
            best_match =
                select_best_match(&fallback_results, title, artist, album).map(to_track_metadata);
        }

        if let Err(err) = self.cache.insert(title, artist, album, best_match.clone()) {
            eprintln!("Warning: failed to persist metadata cache: {err}");
        }

        Ok(LookupOutcome {
            metadata: best_match,
            from_cache: false,
        })
    }

    fn search(&self, term: &str) -> Result<Vec<ItunesTrackResult>, ItunesError> {
        let response: ItunesSearchResponse = self
            .http
            .get(ITUNES_SEARCH_URL)
            .query(&[
                ("term", term),
                ("media", "music"),
                ("entity", "song"),
                ("limit", "10"),
            ])
            .send()?
            .error_for_status()?
            .json()?;

        Ok(response.results)
    }
}

fn to_track_metadata(result: &ItunesTrackResult) -> TrackMetadata {
    let artwork_url = result
        .artwork_url100
        .as_deref()
        .or(result.artwork_url60.as_deref())
        .map(|url| upgrade_artwork_url(url, ARTWORK_SIZE_PX));

    let track_url = result
        .track_view_url
        .clone()
        .or_else(|| result.collection_view_url.clone());

    TrackMetadata {
        artwork_url,
        track_url,
        matched_title: result.track_name.clone().unwrap_or_default(),
        matched_artist: result.artist_name.clone().unwrap_or_default(),
        matched_album: result.collection_name.clone(),
        duration_ms: result.track_time_millis,
    }
}

fn upgrade_artwork_url(url: &str, size: u32) -> String {
    let target = format!("{size}x{size}bb");
    for pattern in ["100x100bb", "60x60bb", "30x30bb"] {
        if url.contains(pattern) {
            return url.replace(pattern, &target);
        }
    }
    url.to_string()
}

fn normalize_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_was_space = true;

    for ch in input.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            last_was_space = false;
        } else if !last_was_space {
            out.push(' ');
            last_was_space = true;
        }
    }

    if out.ends_with(' ') {
        out.pop();
    }

    out
}

fn contains_non_empty(haystack: &str, needle: &str) -> bool {
    !haystack.is_empty()
        && !needle.is_empty()
        && (haystack.contains(needle) || needle.contains(haystack))
}

fn select_best_match<'a>(
    results: &'a [ItunesTrackResult],
    title: &str,
    artist: &str,
    album: &str,
) -> Option<&'a ItunesTrackResult> {
    let target_title = normalize_text(title);
    let target_artist = normalize_text(artist);
    let target_album = normalize_text(album);
    let target_has_karaoke = target_title.contains("karaoke") || target_artist.contains("karaoke");
    let target_has_tribute = target_title.contains("tribute") || target_artist.contains("tribute");

    results
        .iter()
        .filter_map(|candidate| {
            let cand_title = normalize_text(candidate.track_name.as_deref().unwrap_or_default());
            let cand_artist = normalize_text(candidate.artist_name.as_deref().unwrap_or_default());
            let cand_album =
                normalize_text(candidate.collection_name.as_deref().unwrap_or_default());

            let mut score = 0_i32;

            if !target_title.is_empty() {
                if cand_title == target_title {
                    score += 100;
                } else if contains_non_empty(&cand_title, &target_title) {
                    score += 50;
                }
            }

            if !target_has_karaoke
                && (cand_title.contains("karaoke") || cand_artist.contains("karaoke"))
            {
                score -= 60;
            }
            if !target_has_tribute
                && (cand_title.contains("tribute") || cand_artist.contains("tribute"))
            {
                score -= 60;
            }

            if !target_artist.is_empty() {
                if cand_artist == target_artist {
                    score += 80;
                } else if contains_non_empty(&cand_artist, &target_artist) {
                    score += 45;
                }
            }

            if !target_album.is_empty() {
                if cand_album == target_album {
                    score += 40;
                } else if contains_non_empty(&cand_album, &target_album) {
                    score += 20;
                }
            }

            if candidate.artwork_url100.is_some() || candidate.artwork_url60.is_some() {
                score += 10;
            }
            if candidate.track_view_url.is_some() || candidate.collection_view_url.is_some() {
                score += 5;
            }

            (score >= MIN_MATCH_SCORE).then_some((score, candidate))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, candidate)| candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_result(
        track: &str,
        artist: &str,
        album: &str,
        artwork: Option<&str>,
        url: Option<&str>,
    ) -> ItunesTrackResult {
        ItunesTrackResult {
            track_name: Some(track.to_string()),
            artist_name: Some(artist.to_string()),
            collection_name: Some(album.to_string()),
            artwork_url100: artwork.map(str::to_string),
            artwork_url60: None,
            track_view_url: url.map(str::to_string),
            collection_view_url: None,
            track_time_millis: Some(240_000),
        }
    }

    #[test]
    fn upgrades_itunes_artwork_url_to_600px() {
        let raw = "https://is1-ssl.mzstatic.com/image/thumb/Music115/v4/aa/bb/cc/source/100x100bb.jpg";
        assert_eq!(
            upgrade_artwork_url(raw, 600),
            "https://is1-ssl.mzstatic.com/image/thumb/Music115/v4/aa/bb/cc/source/600x600bb.jpg"
        );
    }

    #[test]
    fn prefers_exact_artist_and_album_over_karaoke_cover() {
        let results = vec![
            make_result(
                "Get Lucky (Karaoke Version)",
                "Karaoke Hits",
                "Party Karaoke",
                Some("https://example.com/100x100bb.jpg"),
                Some("https://music.apple.com/karaoke"),
            ),
            make_result(
                "Get Lucky (feat. Pharrell Williams & Nile Rodgers)",
                "Daft Punk",
                "Random Access Memories",
                Some("https://example.com/100x100bb.jpg"),
                Some("https://music.apple.com/original"),
            ),
        ];

        let best =
            select_best_match(&results, "Get Lucky", "Daft Punk", "Random Access Memories")
                .unwrap();
        assert_eq!(best.artist_name.as_deref(), Some("Daft Punk"));
        assert_eq!(
            best.track_view_url.as_deref(),
            Some("https://music.apple.com/original")
        );
    }

    #[test]
    fn rejects_unrelated_results_below_threshold() {
        let results = vec![make_result(
            "Completely Different Track",
            "Unknown Band",
            "Random Album",
            Some("https://example.com/100x100bb.jpg"),
            Some("https://music.apple.com/other"),
        )];

        assert!(
            select_best_match(&results, "Get Lucky", "Daft Punk", "Random Access Memories")
                .is_none()
        );
    }

    #[test]
    fn deserializes_itunes_search_json_response() {
        let json = r#"{
            "resultCount": 1,
            "results": [{
                "trackName": "Instant Crush",
                "artistName": "Daft Punk",
                "collectionName": "Random Access Memories",
                "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/100x100bb.jpg",
                "artworkUrl60": "https://is1-ssl.mzstatic.com/image/thumb/60x60bb.jpg",
                "trackViewUrl": "https://music.apple.com/us/album/instant-crush/1",
                "trackTimeMillis": 337560
            }]
        }"#;

        let parsed: ItunesSearchResponse = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.results.len(), 1);
        let meta = to_track_metadata(&parsed.results[0]);
        assert_eq!(meta.matched_title, "Instant Crush");
        assert_eq!(
            meta.artwork_url.as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/600x600bb.jpg")
        );
        assert_eq!(
            meta.track_url.as_deref(),
            Some("https://music.apple.com/us/album/instant-crush/1")
        );
        assert_eq!(meta.duration_ms, Some(337_560));
    }
}
