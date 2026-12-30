use std::collections::HashMap;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const CACHE_VERSION: u32 = 2;
const FOUND_TTL_SECS: u64 = 30 * 24 * 60 * 60;
const NOT_FOUND_TTL_SECS: u64 = 6 * 60 * 60;

/// Summary of metadata cache entries and disk footprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheStats {
    pub entry_count: usize,
    pub file_size_bytes: u64,
    pub path: String,
}

/// Metadata fetched from the iTunes Search API for a track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackMetadata {
    pub artwork_url: Option<String>,
    pub track_url: Option<String>,
    #[serde(default)]
    pub artist_url: Option<String>,
    #[serde(default)]
    pub album_url: Option<String>,
    pub matched_title: String,
    pub matched_artist: String,
    pub matched_album: Option<String>,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheEntry {
    metadata: Option<TrackMetadata>,
    cached_at_unix_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheFile {
    version: u32,
    entries: HashMap<String, CacheEntry>,
}

/// Persistent JSON-backed cache for iTunes track metadata lookups.
pub struct MetadataCache {
    path: PathBuf,
    entries: HashMap<String, CacheEntry>,
}

impl MetadataCache {
    /// Returns the default cache file path under `%LOCALAPPDATA%` (or `.cache/` as fallback).
    pub fn default_path() -> PathBuf {
        if let Some(local_app_data) = env::var_os("LOCALAPPDATA") {
            PathBuf::from(local_app_data)
                .join("apple-music-rich-presence")
                .join("itunes_cache.json")
        } else {
            PathBuf::from(".cache").join("itunes_cache.json")
        }
    }

    /// Loads an existing cache file from disk, or starts empty if missing/unreadable.
    pub fn load(path: PathBuf) -> Self {
        let entries = match fs::read_to_string(&path) {
            Ok(raw) => match serde_json::from_str::<CacheFile>(&raw) {
                Ok(file) if file.version == CACHE_VERSION => file.entries,
                Ok(_) => {
                    eprintln!(
                        "Warning: ignoring incompatible metadata cache version at `{}`",
                        path.display()
                    );
                    HashMap::new()
                }
                Err(err) => {
                    eprintln!(
                        "Warning: failed to parse metadata cache `{}`: {err}",
                        path.display()
                    );
                    HashMap::new()
                }
            },
            Err(err) if err.kind() == io::ErrorKind::NotFound => HashMap::new(),
            Err(err) => {
                eprintln!(
                    "Warning: failed to read metadata cache `{}`: {err}",
                    path.display()
                );
                HashMap::new()
            }
        };

        Self { path, entries }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn stats(&self) -> CacheStats {
        let file_size_bytes = fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        CacheStats {
            entry_count: self.entries.len(),
            file_size_bytes,
            path: self.path.display().to_string(),
        }
    }

    /// Looks up a cached entry if it exists and has not expired.
    ///
    /// Returns:
    /// - `None` on cache miss or expired entry
    /// - `Some(Some(metadata))` on cache hit with found metadata
    /// - `Some(None)` on cache hit remembering that no track matched
    pub fn get(&self, title: &str, artist: &str, album: &str) -> Option<Option<TrackMetadata>> {
        let key = build_cache_key(title, artist, album);
        let entry = self.entries.get(&key)?;
        let ttl = if entry.metadata.is_some() {
            FOUND_TTL_SECS
        } else {
            NOT_FOUND_TTL_SECS
        };

        let age = now_unix_secs().saturating_sub(entry.cached_at_unix_secs);
        if age < ttl {
            Some(entry.metadata.clone())
        } else {
            None
        }
    }

    /// Inserts an entry into memory and persists the cache file to disk.
    pub fn insert(
        &mut self,
        title: &str,
        artist: &str,
        album: &str,
        metadata: Option<TrackMetadata>,
    ) -> io::Result<()> {
        let key = build_cache_key(title, artist, album);
        self.entries.insert(
            key,
            CacheEntry {
                metadata,
                cached_at_unix_secs: now_unix_secs(),
            },
        );
        self.save()
    }

    /// Clears all cached entries in memory and removes the cache file on disk.
    pub fn clear(&mut self) -> io::Result<()> {
        self.entries.clear();
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    }

    fn save(&self) -> io::Result<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let file = CacheFile {
            version: CACHE_VERSION,
            entries: self.entries.clone(),
        };
        let json = serde_json::to_string_pretty(&file)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;

        let tmp_path = self.path.with_extension("json.tmp");
        fs::write(&tmp_path, json)?;

        if self.path.exists() {
            let _ = fs::remove_file(&self.path);
        }
        fs::rename(&tmp_path, &self.path)
    }
}

pub fn build_cache_key(title: &str, artist: &str, album: &str) -> String {
    format!(
        "{}||{}||{}",
        normalize_part(title),
        normalize_part(artist),
        normalize_part(album)
    )
}

fn normalize_part(input: &str) -> String {
    input
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_cache_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        env::temp_dir().join(format!(
            "amrp_cache_test_{name}_{}_{nanos}.json",
            std::process::id()
        ))
    }

    fn sample_metadata() -> TrackMetadata {
        TrackMetadata {
            artwork_url: Some("https://is1-ssl.mzstatic.com/image/thumb/600x600bb.jpg".to_string()),
            track_url: Some("https://music.apple.com/us/album/get-lucky/123".to_string()),
            artist_url: Some("https://music.apple.com/us/artist/daft-punk/5468295".to_string()),
            album_url: Some("https://music.apple.com/us/album/random-access-memories/123".to_string()),
            matched_title: "Get Lucky".to_string(),
            matched_artist: "Daft Punk".to_string(),
            matched_album: Some("Random Access Memories".to_string()),
            duration_ms: Some(369_626),
        }
    }

    #[test]
    fn normalizes_cache_key_case_and_whitespace() {
        let key_a = build_cache_key("  Get   Lucky ", "DAFT  PUNK", "Random\tAccess Memories");
        let key_b = build_cache_key("get lucky", "daft punk", "random access memories");
        assert_eq!(key_a, key_b);
        assert_eq!(key_a, "get lucky||daft punk||random access memories");
    }

    #[test]
    fn persists_and_reloads_found_entry_from_disk() {
        let path = unique_temp_cache_path("persist");
        let expected = sample_metadata();

        let mut cache = MetadataCache::load(path.clone());
        cache
            .insert(
                "Get Lucky",
                "Daft Punk",
                "Random Access Memories",
                Some(expected.clone()),
            )
            .unwrap();

        let reloaded = MetadataCache::load(path.clone());
        let hit = reloaded.get("get lucky", "DAFT PUNK", "Random Access Memories");
        assert_eq!(hit, Some(Some(expected)));

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn caches_not_found_entry_within_ttl() {
        let path = unique_temp_cache_path("not_found");

        let mut cache = MetadataCache::load(path.clone());
        cache.insert("Obscure Demo", "Nobody", "", None).unwrap();

        let reloaded = MetadataCache::load(path.clone());
        assert_eq!(reloaded.get("obscure demo", "nobody", ""), Some(None));

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn treats_expired_entries_as_cache_miss() {
        let path = unique_temp_cache_path("expired");
        let mut cache = MetadataCache::load(path.clone());

        let found_key = build_cache_key("Old Song", "Artist", "Album");
        cache.entries.insert(
            found_key,
            CacheEntry {
                metadata: Some(sample_metadata()),
                cached_at_unix_secs: now_unix_secs().saturating_sub(FOUND_TTL_SECS + 10),
            },
        );

        let missing_key = build_cache_key("Missing Song", "Artist", "");
        cache.entries.insert(
            missing_key,
            CacheEntry {
                metadata: None,
                cached_at_unix_secs: now_unix_secs().saturating_sub(NOT_FOUND_TTL_SECS + 10),
            },
        );

        assert_eq!(cache.get("Old Song", "Artist", "Album"), None);
        assert_eq!(cache.get("Missing Song", "Artist", ""), None);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn clears_entries_and_removes_cache_file() {
        let path = unique_temp_cache_path("clear");
        let mut cache = MetadataCache::load(path.clone());
        cache
            .insert(
                "Get Lucky",
                "Daft Punk",
                "Random Access Memories",
                Some(sample_metadata()),
            )
            .unwrap();
        assert!(path.exists());

        cache.clear().unwrap();
        assert!(!path.exists());
        assert_eq!(
            cache.get("Get Lucky", "Daft Punk", "Random Access Memories"),
            None
        );
    }
}
