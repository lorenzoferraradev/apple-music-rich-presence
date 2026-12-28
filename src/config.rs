use std::env;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

const DISCORD_APP_ID_KEY: &str = "DISCORD_APP_ID";
const ENV_FILE_PATH: &str = ".env";

/// Application configuration loaded from the environment or a local `.env` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub discord_app_id: String,
}

#[derive(Debug)]
pub enum ConfigError {
    MissingDiscordAppId,
    InvalidDiscordAppId(String),
    Io { path: String, source: io::Error },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::MissingDiscordAppId => {
                write!(
                    f,
                    "missing `{DISCORD_APP_ID_KEY}` in environment variables or `{ENV_FILE_PATH}`"
                )
            }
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
            ConfigError::MissingDiscordAppId | ConfigError::InvalidDiscordAppId(_) => None,
        }
    }
}

impl AppConfig {
    /// Loads configuration from `DISCORD_APP_ID` env var first, falling back to `.env`.
    pub fn load() -> Result<Self, ConfigError> {
        if let Ok(raw) = env::var(DISCORD_APP_ID_KEY) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Ok(Self {
                    discord_app_id: validate_app_id(trimmed)?,
                });
            }
        }

        let env_path = Path::new(ENV_FILE_PATH);
        if env_path.exists() {
            let content = fs::read_to_string(env_path).map_err(|source| ConfigError::Io {
                path: ENV_FILE_PATH.to_string(),
                source,
            })?;
            if let Some(raw) = parse_env_value(&content, DISCORD_APP_ID_KEY) {
                return Ok(Self {
                    discord_app_id: validate_app_id(&raw)?,
                });
            }
        }

        Err(ConfigError::MissingDiscordAppId)
    }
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
}
