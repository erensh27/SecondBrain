//! Application and local model endpoint settings stored in `settings.json`.

use std::fmt;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::app_paths::AppPaths;
use crate::error::{Result, SecondBrainError};

const DEFAULT_BASE_URL: &str = "http://127.0.0.1:11434";
const DEFAULT_TIMEOUT_MS: u64 = 15_000;

/// User configuration for local model access.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    pub base_url: String,
    pub chat_model: Option<String>,
    pub embedding_model: Option<String>,
    pub api_key: Option<String>,
    pub timeout_ms: u64,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_string(),
            chat_model: None,
            embedding_model: None,
            api_key: None,
            timeout_ms: DEFAULT_TIMEOUT_MS,
        }
    }
}

impl fmt::Debug for AppSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppSettings")
            .field("base_url", &self.base_url)
            .field("chat_model", &self.chat_model)
            .field("embedding_model", &self.embedding_model)
            .field(
                "api_key",
                &self.api_key.as_ref().map(|_| "[REDACTED]"),
            )
            .field("timeout_ms", &self.timeout_ms)
            .finish()
    }
}

/// Returns the path to `settings.json` inside `paths.data_dir()`.
pub fn settings_path(paths: &AppPaths) -> PathBuf {
    paths.data_dir().join("settings.json")
}

impl AppSettings {
    /// Loads settings from `settings.json`, or returns [`Self::default()`] if absent.
    pub fn load(paths: &AppPaths) -> Result<Self> {
        let path = settings_path(paths);
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(&path)?;
        let settings: Self = serde_json::from_str(&raw)
            .map_err(|err| SecondBrainError::Config(format!("invalid settings JSON: {err}")))?;
        settings.validate()?;
        Ok(settings)
    }

    /// Validates and atomically persists settings as pretty-printed JSON.
    pub fn save(&self, paths: &AppPaths) -> Result<()> {
        self.validate()?;
        paths.ensure_dirs()?;
        let path = settings_path(paths);
        let tmp_path = paths
            .data_dir()
            .join(format!(".settings.tmp-{}", Uuid::new_v4()));
        let json = serde_json::to_string_pretty(self)
            .map_err(|err| SecondBrainError::Config(format!("failed to serialize settings: {err}")))?;

        if let Err(err) = fs::write(&tmp_path, json) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err.into());
        }
        if let Err(err) = fs::rename(&tmp_path, &path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err.into());
        }
        Ok(())
    }

    /// Validates that `base_url` is non-empty and `timeout_ms` is positive.
    pub fn validate(&self) -> Result<()> {
        if self.base_url.trim().is_empty() {
            return Err(SecondBrainError::Config(
                "base_url must not be empty".to_string(),
            ));
        }
        if self.timeout_ms == 0 {
            return Err(SecondBrainError::Config(
                "timeout_ms must be greater than zero".to_string(),
            ));
        }
        Ok(())
    }
}
