use std::error::Error;
use std::fmt;
use std::path::Path;
use std::time::Duration;

use reqwest::blocking::Client;
use serde::Deserialize;

use crate::cache::{CacheStats, MetadataCache, TrackMetadata};

const ITUNES_SEARCH_URL: &str = "https://itunes.apple.com/search";
const ITUNES_LOOKUP_URL: &str = "https://itunes.apple.com/lookup";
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
    wrapper_type: Option<String>,
    artist_id: Option<u64>,
    track_name: Option<String>,
    artist_name: Option<String>,
    collection_name: Option<String>,
    #[serde(rename = "artworkUrl100")]
    artwork_url100: Option<String>,
    #[serde(rename = "artworkUrl60")]
    artwork_url60: Option<String>,
    track_view_url: Option<String>,
    collection_view_url: Option<String>,
    artist_view_url: Option<String>,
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

    pub fn clear_cache(&mut self) -> std::io::Result<()> {
        self.cache.clear()
    }

    pub fn cache_stats(&self) -> CacheStats {
        self.cache.stats()
    }

    /// Looks up high-resolution artwork and an Apple Music link for a track.
    pub fn lookup(
        &mut self,
        title: &str,
        artist: &str,
        album: &str,
    ) -> Result<LookupOutcome, ItunesError> {
        let title_trimmed = title.trim();
        let artist_trimmed = artist.trim();
        if title_trimmed.is_empty() || artist_trimmed.is_empty() {
            return Ok(LookupOutcome {
                metadata: None,
                from_cache: false,
            });
        }

        if let Some(cached) = self.cache.get(title_trimmed, artist_trimmed, album) {
            return Ok(LookupOutcome {
                metadata: cached,
                from_cache: true,
            });
        }

        let artist_candidates = extract_artist_candidates(artist_trimmed);
        let primary_artist = artist_candidates
            .first()
            .map(String::as_str)
            .unwrap_or(artist_trimmed);

        // Stage 1: Direct full-text song search using title + primary artist.
        let primary_term = format!("{title_trimmed} {primary_artist}");
        let primary_results = self.search(&primary_term, "song", 25)?;
        let mut best_match = select_best_match(&primary_results, title_trimmed, artist_trimmed, album)
            .map(to_track_metadata);

        // Stage 2: Relational artist ID lookup fallback (handles iTunes search index gaps).
        if best_match.is_none() {
            for candidate_artist in artist_candidates.iter().take(2) {
                let artist_ids = self.search_artist_ids(candidate_artist)?;
                for artist_id in artist_ids {
                    let songs = self.lookup_artist_entities(artist_id, "song", 200)?;
                    if let Some(matched) =
                        select_best_match(&songs, title_trimmed, artist_trimmed, album)
                    {
                        best_match = Some(to_track_metadata(matched));
                        break;
                    }

                    if !album.trim().is_empty() {
                        let albums = self.lookup_artist_entities(artist_id, "album", 50)?;
                        if let Some(matched_album) = select_best_album(&albums, album) {
                            best_match = Some(collection_to_track_metadata(
                                matched_album,
                                title_trimmed,
                                artist_trimmed,
                            ));
                            break;
                        }
                    }
                }

                if best_match.is_some() {
                    break;
                }
            }
        }

        if let Err(err) =
            self.cache
                .insert(title_trimmed, artist_trimmed, album, best_match.clone())
        {
            eprintln!("Warning: failed to persist metadata cache: {err}");
        }

        Ok(LookupOutcome {
            metadata: best_match,
            from_cache: false,
        })
    }

    fn search(
        &self,
        term: &str,
        entity: &str,
        limit: u32,
    ) -> Result<Vec<ItunesTrackResult>, ItunesError> {
        let limit_str = limit.to_string();
        let response: ItunesSearchResponse = self
            .http
            .get(ITUNES_SEARCH_URL)
            .query(&[
                ("term", term),
                ("media", "music"),
                ("entity", entity),
                ("limit", limit_str.as_str()),
            ])
            .send()?
            .error_for_status()?
            .json()?;

        Ok(response.results)
    }

    fn search_artist_ids(&self, artist_name: &str) -> Result<Vec<u64>, ItunesError> {
        let target = normalize_text(artist_name);
        if target.is_empty() {
            return Ok(Vec::new());
        }

        let results = self.search(artist_name, "musicArtist", 10)?;
        let mut ids = Vec::new();

        for item in results {
            if item.wrapper_type.as_deref() != Some("artist") {
                continue;
            }
            let cand_name = normalize_text(item.artist_name.as_deref().unwrap_or_default());
            if cand_name != target {
                continue;
            }
            if let Some(id) = item.artist_id
                && !ids.contains(&id)
            {
                ids.push(id);
                if ids.len() >= 2 {
                    break;
                }
            }
        }

        Ok(ids)
    }

    fn lookup_artist_entities(
        &self,
        artist_id: u64,
        entity: &str,
        limit: u32,
    ) -> Result<Vec<ItunesTrackResult>, ItunesError> {
        let id_str = artist_id.to_string();
        let limit_str = limit.to_string();
        let response: ItunesSearchResponse = self
            .http
            .get(ITUNES_LOOKUP_URL)
            .query(&[
                ("id", id_str.as_str()),
                ("entity", entity),
                ("limit", limit_str.as_str()),
            ])
            .send()?
            .error_for_status()?
            .json()?;

        Ok(response.results)
    }
}

fn collection_to_track_metadata(
    result: &ItunesTrackResult,
    fallback_title: &str,
    fallback_artist: &str,
) -> TrackMetadata {
    let artwork_url = result
        .artwork_url100
        .as_deref()
        .or(result.artwork_url60.as_deref())
        .map(|url| upgrade_artwork_url(url, ARTWORK_SIZE_PX));

    let album_url = result
        .collection_view_url
        .as_deref()
        .and_then(crate::ui_bridge::derive_album_url)
        .or_else(|| result.collection_view_url.clone());

    TrackMetadata {
        artwork_url,
        track_url: result
            .collection_view_url
            .clone()
            .or_else(|| result.track_view_url.clone()),
        artist_url: result.artist_view_url.clone(),
        album_url,
        matched_title: fallback_title.to_string(),
        matched_artist: result
            .artist_name
            .clone()
            .unwrap_or_else(|| fallback_artist.to_string()),
        matched_album: result.collection_name.clone(),
        duration_ms: None,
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

    let album_url = result
        .collection_view_url
        .as_deref()
        .and_then(crate::ui_bridge::derive_album_url)
        .or_else(|| result.collection_view_url.clone());

    TrackMetadata {
        artwork_url,
        track_url,
        artist_url: result.artist_view_url.clone(),
        album_url,
        matched_title: result.track_name.clone().unwrap_or_default(),
        matched_artist: result.artist_name.clone().unwrap_or_default(),
        matched_album: result.collection_name.clone(),
        duration_ms: result.track_time_millis,
    }
}

pub(crate) fn upgrade_artwork_url(url: &str, size: u32) -> String {
    let target = format!("{size}x{size}bb");
    for pattern in ["600x600bb", "100x100bb", "60x60bb", "30x30bb"] {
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

fn extract_artist_candidates(artist: &str) -> Vec<String> {
    let mut normalized_input = artist.to_string();
    for marker in [" feat. ", " ft. ", " featuring ", " FEAT. ", " FT. ", " FEATURING "] {
        normalized_input = normalized_input.replace(marker, ",");
    }

    let mut result = Vec::new();
    for part in normalized_input.split([',', '&', '/']) {
        let cleaned = part.trim();
        if !cleaned.is_empty()
            && !result
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(cleaned))
        {
            result.push(cleaned.to_string());
        }
    }

    if result.is_empty() {
        let fallback = artist.trim();
        if !fallback.is_empty() {
            result.push(fallback.to_string());
        }
    }

    result
}

fn strip_album_suffix(normalized_album: &str) -> &str {
    normalized_album
        .strip_suffix(" single")
        .or_else(|| normalized_album.strip_suffix(" ep"))
        .map(str::trim)
        .unwrap_or(normalized_album)
}

fn select_best_album<'a>(
    results: &'a [ItunesTrackResult],
    album: &str,
) -> Option<&'a ItunesTrackResult> {
    let target_album = strip_album_suffix(&normalize_text(album)).to_string();
    if target_album.is_empty() {
        return None;
    }

    results.iter().find(|candidate| {
        if candidate.wrapper_type.as_deref() != Some("collection") {
            return false;
        }
        let cand_album_raw = normalize_text(candidate.collection_name.as_deref().unwrap_or_default());
        let cand_album = strip_album_suffix(&cand_album_raw);
        cand_album == target_album
    })
}

fn select_best_match<'a>(
    results: &'a [ItunesTrackResult],
    title: &str,
    artist: &str,
    album: &str,
) -> Option<&'a ItunesTrackResult> {
    let target_title = normalize_text(title);
    let target_artist = normalize_text(artist);
    let target_artist_parts: Vec<String> = extract_artist_candidates(artist)
        .into_iter()
        .map(|part| normalize_text(&part))
        .filter(|part| !part.is_empty())
        .collect();
    let target_album_raw = normalize_text(album);
    let target_album = strip_album_suffix(&target_album_raw);
    let target_has_karaoke = target_title.contains("karaoke") || target_artist.contains("karaoke");
    let target_has_tribute = target_title.contains("tribute") || target_artist.contains("tribute");

    results
        .iter()
        .filter_map(|candidate| {
            if matches!(
                candidate.wrapper_type.as_deref(),
                Some("artist") | Some("collection")
            ) {
                return None;
            }

            let cand_title = normalize_text(candidate.track_name.as_deref().unwrap_or_default());
            let cand_artist = normalize_text(candidate.artist_name.as_deref().unwrap_or_default());
            let cand_album_raw =
                normalize_text(candidate.collection_name.as_deref().unwrap_or_default());
            let cand_album = strip_album_suffix(&cand_album_raw);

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
                } else if contains_non_empty(&cand_artist, &target_artist)
                    || target_artist_parts
                        .iter()
                        .any(|part| contains_non_empty(&cand_artist, part))
                {
                    score += 45;
                } else {
                    return None;
                }
            }

            if !target_album.is_empty() {
                if cand_album == target_album {
                    score += 40;
                } else if contains_non_empty(cand_album, target_album) {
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
            wrapper_type: Some("track".to_string()),
            artist_id: Some(12345),
            track_name: Some(track.to_string()),
            artist_name: Some(artist.to_string()),
            collection_name: Some(album.to_string()),
            artwork_url100: artwork.map(str::to_string),
            artwork_url60: None,
            track_view_url: url.map(str::to_string),
            collection_view_url: None,
            artist_view_url: None,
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
    fn rejects_wrong_artist_even_when_title_and_album_match() {
        let results = vec![make_result(
            "SoundCloud rap",
            "Party Escort Bot",
            "SoundCloud rap - Single",
            Some("https://example.com/100x100bb.jpg"),
            Some("https://music.apple.com/wrong"),
        )];

        assert!(
            select_best_match(
                &results,
                "SOUNDCLOUD",
                "Raspyy, Flaco G & Maska",
                "SOUNDCLOUD - Single"
            )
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

    #[test]
    fn extracts_individual_artists_from_collaborations() {
        assert_eq!(
            extract_artist_candidates("Raspyy, Flaco G & Maska"),
            vec!["Raspyy", "Flaco G", "Maska"]
        );
        assert_eq!(
            extract_artist_candidates("Artist A feat. Artist B & Artist C"),
            vec!["Artist A", "Artist B", "Artist C"]
        );
        assert_eq!(extract_artist_candidates("Visino Bianco"), vec!["Visino Bianco"]);
    }

    #[test]
    fn strips_single_and_ep_album_suffixes() {
        assert_eq!(strip_album_suffix("giovane k single"), "giovane k");
        assert_eq!(strip_album_suffix("visino bianco ep"), "visino bianco");
        assert_eq!(
            strip_album_suffix("random access memories"),
            "random access memories"
        );
    }

    #[test]
    fn matches_multi_artist_and_ignores_artist_wrapper_from_lookup() {
        let json = r#"{
            "resultCount": 2,
            "results": [
                {
                    "wrapperType": "artist",
                    "artistId": 1568504705,
                    "artistName": "Raspyy"
                },
                {
                    "wrapperType": "track",
                    "artistId": 1568504705,
                    "trackName": "SOUNDCLOUD",
                    "artistName": "Raspyy, Flaco G & Maska",
                    "collectionName": "SOUNDCLOUD - Single",
                    "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/100x100bb.jpg",
                    "trackViewUrl": "https://music.apple.com/us/album/soundcloud/1745407477?i=1745407480&uo=4"
                }
            ]
        }"#;

        let parsed: ItunesSearchResponse = serde_json::from_str(json).unwrap();
        let best = select_best_match(
            &parsed.results,
            "SOUNDCLOUD",
            "Raspyy, Flaco G & Maska",
            "SOUNDCLOUD - Single",
        )
        .unwrap();
        assert_eq!(best.track_name.as_deref(), Some("SOUNDCLOUD"));
    }

    #[test]
    fn matches_giovane_k_from_artist_lookup_payload() {
        let json = r#"{
            "resultCount": 2,
            "results": [
                {
                    "wrapperType": "artist",
                    "artistId": 1794424339,
                    "artistName": "Visino Bianco"
                },
                {
                    "wrapperType": "track",
                    "artistId": 1794424339,
                    "trackName": "GIOVANE K",
                    "artistName": "Visino Bianco",
                    "collectionName": "GIOVANE K - Single",
                    "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/Music221/v4/4b/47/c0/4b47c0da-4aa3-4a17-720c-c7c1f826d415/26UMGIM32712.rgb.jpg/100x100bb.jpg",
                    "trackViewUrl": "https://music.apple.com/us/album/giovane-k/1886101191?i=1886101194&uo=4"
                }
            ]
        }"#;

        let parsed: ItunesSearchResponse = serde_json::from_str(json).unwrap();
        let best = select_best_match(
            &parsed.results,
            "GIOVANE K",
            "Visino Bianco",
            "GIOVANE K - Single",
        )
        .unwrap();
        let meta = to_track_metadata(best);
        assert_eq!(
            meta.artwork_url.as_deref(),
            Some(
                "https://is1-ssl.mzstatic.com/image/thumb/Music221/v4/4b/47/c0/4b47c0da-4aa3-4a17-720c-c7c1f826d415/26UMGIM32712.rgb.jpg/600x600bb.jpg"
            )
        );
    }
}
