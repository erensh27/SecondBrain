//! Window geometry persistence helper (`window_geometry.json`).

use std::fs;
use std::path::PathBuf;

use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::error::Result;
use serde::{Deserialize, Serialize};

/// Persisted position and dimensions for the main desktop window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGeometry {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            width: 1120,
            height: 740,
            maximized: false,
        }
    }
}

/// Returns the path to `window_geometry.json` inside `paths.data_dir()`.
pub fn geometry_path(paths: &AppPaths) -> PathBuf {
    paths.data_dir().join("window_geometry.json")
}

/// Loads persisted window geometry, falling back cleanly to [`WindowGeometry::default()`]
/// if the file is missing, unreadable, malformed, or contains non-positive dimensions.
pub fn load_window_geometry(paths: &AppPaths) -> WindowGeometry {
    let path = geometry_path(paths);
    let Ok(raw) = fs::read_to_string(path) else {
        return WindowGeometry::default();
    };
    let Ok(geom) = serde_json::from_str::<WindowGeometry>(&raw) else {
        return WindowGeometry::default();
    };
    if geom.width == 0 || geom.height == 0 {
        return WindowGeometry::default();
    }
    geom
}

/// Persists window geometry as pretty-printed JSON.
pub fn save_window_geometry(paths: &AppPaths, geometry: &WindowGeometry) -> Result<()> {
    paths.ensure_dirs()?;
    let path = geometry_path(paths);
    let sanitized = if geometry.width == 0 || geometry.height == 0 {
        WindowGeometry::default()
    } else {
        geometry.clone()
    };
    let json = serde_json::to_string_pretty(&sanitized)
        .map_err(|err| secondbrain_core::error::SecondBrainError::Config(err.to_string()))?;
    fs::write(path, json)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_paths(label: &str) -> (PathBuf, AppPaths) {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "secondbrain-geom-{label}-{}-{unique}",
            std::process::id()
        ));
        let paths = AppPaths::new(root.clone()).unwrap();
        (root, paths)
    }

    #[test]
    fn window_geometry_round_trip_and_invalid_fallback() {
        let (root, paths) = temp_paths("rt");
        assert_eq!(load_window_geometry(&paths), WindowGeometry::default());

        let custom = WindowGeometry {
            x: Some(120),
            y: Some(80),
            width: 1280,
            height: 820,
            maximized: true,
        };
        save_window_geometry(&paths, &custom).unwrap();
        assert_eq!(load_window_geometry(&paths), custom);

        fs::write(geometry_path(&paths), "{not-json").unwrap();
        assert_eq!(load_window_geometry(&paths), WindowGeometry::default());

        fs::write(
            geometry_path(&paths),
            r#"{"x":0,"y":0,"width":0,"height":400,"maximized":false}"#,
        )
        .unwrap();
        assert_eq!(load_window_geometry(&paths), WindowGeometry::default());

        let _ = fs::remove_dir_all(root);
    }
}
