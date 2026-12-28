//! The model endpoint and the last window geometry.
//!
//! The core keeps its own `AppSettings` for talking to an OpenAI-compatible
//! server. The window keeps this slightly wider record next to it because it
//! also remembers where the window was, and because an empty endpoint is a
//! meaningful state here: it means "rules only", not "broken".

use std::path::{Path, PathBuf};

use secondbrain_core::config::settings::AppSettings;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub base: String,
    pub model: String,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    /// Base URL of an OpenAI-compatible server, e.g. `http://127.0.0.1:11434/v1`.
    /// Empty means "no model": the rules classifier decides everything.
    pub endpoint: String,
    pub model: String,
    pub timeout_ms: u64,
    /// Last window geometry: x, y, width, height. Restored at startup.
    #[serde(default)]
    pub window: Option<[f32; 4]>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            endpoint: "http://127.0.0.1:11434/v1".to_string(),
            model: "llama3.2".to_string(),
            timeout_ms: 1500,
            window: None,
        }
    }
}

impl Settings {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("settings.json")
    }

    /// Missing or unreadable settings are not an error: the defaults are a
    /// working configuration, and the app says so in the status bar.
    pub fn load(data_dir: &Path) -> Settings {
        match std::fs::read_to_string(Settings::path(data_dir)) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => Settings::default(),
        }
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
        let raw = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(Settings::path(data_dir), raw).map_err(|e| e.to_string())
    }

    /// `None` when the user has cleared the endpoint, which switches the app to
    /// rules-only classification.
    pub fn endpoint(&self) -> Option<Endpoint> {
        let base = self.endpoint.trim();
        if base.is_empty() {
            return None;
        }
        Some(Endpoint {
            base: base.trim_end_matches('/').to_string(),
            model: self.model.trim().to_string(),
            timeout_ms: self.timeout_ms.clamp(200, 30_000),
        })
    }

    /// Window geometry to restore, if it was recorded and is sane.
    pub fn window_rect(&self) -> Option<[f32; 4]> {
        let r = self.window?;
        if r[2] < 640.0 || r[3] < 400.0 {
            return None;
        }
        Some(r)
    }

    /// The core's view of the same settings, for the model client.
    pub fn app_settings(&self) -> AppSettings {
        match self.endpoint() {
            Some(ep) => AppSettings {
                base_url: ep.base,
                chat_model: Some(ep.model),
                embedding_model: None,
                api_key: None,
                timeout_ms: ep.timeout_ms,
            },
            None => AppSettings {
                base_url: String::new(),
                chat_model: None,
                embedding_model: None,
                api_key: None,
                timeout_ms: self.timeout_ms.clamp(200, 30_000),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cleared_endpoint_means_rules_only() {
        let mut s = Settings::default();
        s.endpoint = "   ".to_string();
        assert!(s.endpoint().is_none());
        assert!(s.app_settings().base_url.is_empty());
    }

    #[test]
    fn a_trailing_slash_is_not_part_of_the_base_url() {
        let mut s = Settings::default();
        s.endpoint = "http://127.0.0.1:11434/v1/".to_string();
        assert_eq!(s.endpoint().unwrap().base, "http://127.0.0.1:11434/v1");
    }

    #[test]
    fn a_window_too_small_to_be_real_is_ignored() {
        let mut s = Settings::default();
        s.window = Some([0.0, 0.0, 10.0, 10.0]);
        assert!(s.window_rect().is_none());
        s.window = Some([0.0, 0.0, 1360.0, 860.0]);
        assert!(s.window_rect().is_some());
    }
}
