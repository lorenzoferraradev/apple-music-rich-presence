use std::env;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const DISCORD_APP_ID_KEY: &str = "DISCORD_APP_ID";
const ENV_FILE_NAME: &str = ".env";

/// Default public Discord Application ID (can be overridden via env var or `.env`).
pub const DEFAULT_DISCORD_APP_ID: &str = "1587235439662866577";

/// Application configuration loaded from environment variables, `.env`, or built-in default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub discord_app_id: String,
}

#[derive(Debug)]
pub enum ConfigError {
    InvalidDiscordAppId(String),
    Io { path: String, source: io::Error },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::InvalidDiscordAppId(value) => {
                write!(
                    f,
                    "invalid `{DISCORD_APP_ID_KEY}` value `{value}`: expected a non-empty numeric Discord snowflake ID"
                )
            }
            ConfigError::Io { path, source } => {
                write!(f, "failed to read `{path}`: {source}")
            }
        }
    }
}

impl Error for ConfigError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            ConfigError::Io { source, .. } => Some(source),
            ConfigError::InvalidDiscordAppId(_) => None,
        }
    }
}

/// Returns candidate `.env` file paths in priority order:
/// 1. Current working directory (`.env`)
/// 2. Executable directory (`<exe_dir>\.env`)
/// 3. Per-user app data (`%APPDATA%\apple-music-rich-presence\.env`)
pub fn candidate_env_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let cwd_env = PathBuf::from(ENV_FILE_NAME);
    paths.push(cwd_env);

    if let Ok(exe_path) = env::current_exe()
        && let Some(exe_dir) = exe_path.parent()
    {
        let exe_env = exe_dir.join(ENV_FILE_NAME);
        if !paths.contains(&exe_env) {
            paths.push(exe_env);
        }
    }

    if let Some(app_data) = env::var_os("APPDATA") {
        let app_data_env = PathBuf::from(app_data)
            .join("apple-music-rich-presence")
            .join(ENV_FILE_NAME);
        if !paths.contains(&app_data_env) {
            paths.push(app_data_env);
        }
    }

    paths
}

impl AppConfig {
    /// Loads configuration from `DISCORD_APP_ID` env var, then `.env` files, then default ID.
    pub fn load() -> Result<Self, ConfigError> {
        if let Ok(raw) = env::var(DISCORD_APP_ID_KEY) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Ok(Self {
                    discord_app_id: validate_app_id(trimmed)?,
                });
            }
        }

        let paths = candidate_env_paths();
        Self::load_from_paths(&paths)
    }

    fn load_from_paths(paths: &[PathBuf]) -> Result<Self, ConfigError> {
        for path in paths {
            if !path.exists() {
                continue;
            }
            let content = fs::read_to_string(path).map_err(|source| ConfigError::Io {
                path: path.display().to_string(),
                source,
            })?;
            if let Some(raw) = parse_env_value(&content, DISCORD_APP_ID_KEY) {
                return Ok(Self {
                    discord_app_id: validate_app_id(&raw)?,
                });
            }
        }

        Ok(Self {
            discord_app_id: DEFAULT_DISCORD_APP_ID.to_string(),
        })
    }
}

/// Returns the parent directory of the metadata cache file (creating no files).
pub fn cache_directory(cache_file_path: &Path) -> PathBuf {
    cache_file_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(".cache"))
}

fn parse_env_value(content: &str, key: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        if k.trim() != key {
            continue;
        }

        let value = v.trim();
        let unquoted = if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            &value[1..value.len() - 1]
        } else {
            value
        };

        return Some(unquoted.trim().to_string());
    }

    None
}

fn validate_app_id(raw: &str) -> Result<String, ConfigError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.chars().all(|c| c.is_ascii_digit()) {
        return Err(ConfigError::InvalidDiscordAppId(trimmed.to_string()));
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        env::temp_dir().join(format!(
            "amrp_cfg_test_{name}_{}_{nanos}.env",
            std::process::id()
        ))
    }

    #[test]
    fn parses_plain_numeric_app_id() {
        let content = "DISCORD_APP_ID=1587235439662866577\n";
        let value = parse_env_value(content, DISCORD_APP_ID_KEY).unwrap();
        assert_eq!(validate_app_id(&value).unwrap(), "1587235439662866577");
    }

    #[test]
    fn parses_quoted_value_and_skips_comments() {
        let content = "\n# Comment line\nOTHER_KEY=foo\nDISCORD_APP_ID = \"1587235439662866577\"\n";
        let value = parse_env_value(content, DISCORD_APP_ID_KEY).unwrap();
        assert_eq!(validate_app_id(&value).unwrap(), "1587235439662866577");
    }

    #[test]
    fn returns_none_when_key_is_missing() {
        let content = "# Only comments\nOTHER_KEY=123\n";
        assert_eq!(parse_env_value(content, DISCORD_APP_ID_KEY), None);
    }

    #[test]
    fn rejects_non_numeric_app_id() {
        let err = validate_app_id("not-a-number").unwrap_err();
        assert!(matches!(err, ConfigError::InvalidDiscordAppId(ref v) if v == "not-a-number"));
    }

    #[test]
    fn falls_back_to_default_app_id_when_no_env_files_exist() {
        let missing = unique_temp_path("missing");
        let cfg = AppConfig::load_from_paths(&[missing]).unwrap();
        assert_eq!(cfg.discord_app_id, DEFAULT_DISCORD_APP_ID);
    }

    #[test]
    fn loads_app_id_from_first_matching_env_path() {
        let missing = unique_temp_path("first_missing");
        let second = unique_temp_path("second");
        let third = unique_temp_path("third");

        fs::write(&second, "DISCORD_APP_ID=111222333444555666\n").unwrap();
        fs::write(&third, "DISCORD_APP_ID=999888777666555444\n").unwrap();

        let cfg = AppConfig::load_from_paths(&[missing, second.clone(), third.clone()]).unwrap();
        assert_eq!(cfg.discord_app_id, "111222333444555666");

        let _ = fs::remove_file(second);
        let _ = fs::remove_file(third);
    }
}
