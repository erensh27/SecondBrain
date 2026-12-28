//! Platform application data directory resolution and derived paths.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::error::{Result, SecondBrainError};

/// Default directory name used inside platform data directories.
pub const APP_DIR_NAME: &str = "secondbrain";

/// Environment variable that overrides the default application data directory.
pub const DATA_DIR_ENV: &str = "SECONDBRAIN_DATA_DIR";

/// Resolved filesystem paths rooted at the application data directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    data_dir: PathBuf,
}

impl AppPaths {
    /// Creates an [`AppPaths`] rooted at `data_dir`.
    ///
    /// Returns [`SecondBrainError::InvalidPath`] if `data_dir` is empty.
    /// Relative paths are accepted.
    pub fn new(data_dir: PathBuf) -> Result<Self> {
        if data_dir.as_os_str().is_empty() {
            return Err(SecondBrainError::InvalidPath(
                "data directory must not be empty".to_string(),
            ));
        }
        Ok(Self { data_dir })
    }

    /// Resolves application paths using precedence:
    ///
    /// 1. `override_dir` (if `Some`)
    /// 2. `SECONDBRAIN_DATA_DIR` environment variable (if set and non-empty/non-whitespace)
    /// 3. Platform default directory (`XDG_DATA_HOME` or `HOME/.local/share` on Unix,
    ///    `HOME/Library/Application Support` on macOS, `LOCALAPPDATA` on Windows)
    pub fn resolve(override_dir: Option<&Path>) -> Result<Self> {
        Self::resolve_from_env(override_dir, |key| std::env::var_os(key))
    }

    /// Pure resolution helper accepting an environment lookup closure for deterministic tests.
    pub(crate) fn resolve_from_env(
        override_dir: Option<&Path>,
        env_get: impl Fn(&str) -> Option<OsString>,
    ) -> Result<Self> {
        if let Some(path) = override_dir {
            return Self::new(path.to_path_buf());
        }

        if let Some(env_dir) = non_empty_env(&env_get, DATA_DIR_ENV) {
            return Self::new(PathBuf::from(env_dir));
        }

        if let Some(default_dir) = platform_default_data_dir(&env_get) {
            return Self::new(default_dir);
        }

        Err(SecondBrainError::DataDirUnavailable)
    }

    /// Returns the root application data directory.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Returns the path to the SQLite database file.
    pub fn database_path(&self) -> PathBuf {
        self.data_dir.join("secondbrain.db")
    }

    /// Returns the path to the content-addressed attachments directory.
    pub fn attachments_dir(&self) -> PathBuf {
        self.data_dir.join("attachments")
    }

    /// Returns the path to the configuration file.
    pub fn config_path(&self) -> PathBuf {
        self.data_dir.join("config.yaml")
    }

    /// Returns the path to the generated PNG thumbnails directory.
    pub fn thumbnails_dir(&self) -> PathBuf {
        self.data_dir.join("thumbnails")
    }

    /// Creates the data directory, attachments subdirectory, and thumbnails subdirectory
    /// if they do not exist.
    pub fn ensure_dirs(&self) -> Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(self.attachments_dir())?;
        std::fs::create_dir_all(self.thumbnails_dir())?;
        Ok(())
    }
}

fn non_empty_env(env_get: &impl Fn(&str) -> Option<OsString>, key: &str) -> Option<OsString> {
    let val = env_get(key)?;
    if val.is_empty() {
        return None;
    }
    if let Some(s) = val.to_str() {
        if s.trim().is_empty() {
            return None;
        }
    }
    Some(val)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_default_data_dir(env_get: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if let Some(xdg) = non_empty_env(env_get, "XDG_DATA_HOME") {
        return Some(PathBuf::from(xdg).join(APP_DIR_NAME));
    }
    non_empty_env(env_get, "HOME").map(|home| PathBuf::from(home).join(".local/share").join(APP_DIR_NAME))
}

#[cfg(target_os = "macos")]
fn platform_default_data_dir(env_get: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    non_empty_env(env_get, "HOME")
        .map(|home| PathBuf::from(home).join("Library/Application Support").join(APP_DIR_NAME))
}

#[cfg(target_os = "windows")]
fn platform_default_data_dir(env_get: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    non_empty_env(env_get, "LOCALAPPDATA").map(|local| PathBuf::from(local).join(APP_DIR_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), OsString::from(v)))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn app_paths_override_takes_precedence() {
        let env = make_env(&[
            (DATA_DIR_ENV, "/from-env"),
            ("XDG_DATA_HOME", "/from-xdg"),
            ("HOME", "/from-home"),
        ]);
        let override_path = Path::new("relative/custom-data");
        let paths = AppPaths::resolve_from_env(Some(override_path), env).unwrap();
        assert_eq!(paths.data_dir(), override_path);
    }

    #[test]
    fn app_paths_empty_override_rejected() {
        let env = make_env(&[(DATA_DIR_ENV, "/from-env")]);
        let err = AppPaths::resolve_from_env(Some(Path::new("")), env).unwrap_err();
        assert!(matches!(err, SecondBrainError::InvalidPath(_)));
    }

    #[test]
    fn app_paths_env_override_and_empty_env_ignored() {
        let env_set = make_env(&[
            (DATA_DIR_ENV, "/custom-env-dir"),
            ("XDG_DATA_HOME", "/from-xdg"),
            ("HOME", "/from-home"),
        ]);
        let paths = AppPaths::resolve_from_env(None, env_set).unwrap();
        assert_eq!(paths.data_dir(), Path::new("/custom-env-dir"));

        let env_empty = make_env(&[
            (DATA_DIR_ENV, ""),
            ("XDG_DATA_HOME", "/from-xdg"),
            ("HOME", "/from-home"),
        ]);
        let paths = AppPaths::resolve_from_env(None, env_empty).unwrap();
        assert_eq!(paths.data_dir(), Path::new("/from-xdg").join(APP_DIR_NAME));

        let env_whitespace = make_env(&[
            (DATA_DIR_ENV, "   \t  "),
            ("XDG_DATA_HOME", ""),
            ("HOME", "/from-home"),
        ]);
        let paths = AppPaths::resolve_from_env(None, env_whitespace).unwrap();
        assert_eq!(
            paths.data_dir(),
            Path::new("/from-home")
                .join(".local/share")
                .join(APP_DIR_NAME)
        );
    }

    #[test]
    fn app_paths_xdg_and_home_fallback() {
        let env_xdg = make_env(&[("XDG_DATA_HOME", "/xdg-data"), ("HOME", "/home/user")]);
        let paths = AppPaths::resolve_from_env(None, env_xdg).unwrap();
        assert_eq!(paths.data_dir(), Path::new("/xdg-data").join(APP_DIR_NAME));

        let env_xdg_empty = make_env(&[("XDG_DATA_HOME", ""), ("HOME", "/home/user")]);
        let paths = AppPaths::resolve_from_env(None, env_xdg_empty).unwrap();
        assert_eq!(
            paths.data_dir(),
            Path::new("/home/user")
                .join(".local/share")
                .join(APP_DIR_NAME)
        );

        let env_home_only = make_env(&[("HOME", "/home/user")]);
        let paths = AppPaths::resolve_from_env(None, env_home_only).unwrap();
        assert_eq!(
            paths.data_dir(),
            Path::new("/home/user")
                .join(".local/share")
                .join(APP_DIR_NAME)
        );
    }

    #[test]
    fn app_paths_missing_env_returns_error() {
        let env = make_env(&[]);
        let err = AppPaths::resolve_from_env(None, env).unwrap_err();
        assert!(matches!(err, SecondBrainError::DataDirUnavailable));
    }

    #[test]
    fn app_paths_derived_paths() {
        let base = PathBuf::from("/tmp/sb-test-data");
        let paths = AppPaths::new(base.clone()).unwrap();
        assert_eq!(paths.data_dir(), base.as_path());
        assert_eq!(paths.database_path(), base.join("secondbrain.db"));
        assert_eq!(paths.attachments_dir(), base.join("attachments"));
        assert_eq!(paths.config_path(), base.join("config.yaml"));
    }

    #[test]
    fn app_paths_ensure_dirs_creates_and_is_idempotent() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_root =
            std::env::temp_dir().join(format!("secondbrain-test-{}-{unique}", std::process::id()));

        let paths = AppPaths::new(temp_root.clone()).unwrap();
        paths.ensure_dirs().unwrap();
        assert!(paths.data_dir().is_dir());
        assert!(paths.attachments_dir().is_dir());

        // Calling a second time must succeed idempotently.
        paths.ensure_dirs().unwrap();
        assert!(paths.data_dir().is_dir());
        assert!(paths.attachments_dir().is_dir());

        std::fs::remove_dir_all(&temp_root).unwrap();
    }
}
