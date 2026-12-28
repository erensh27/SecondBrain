//! User-editable `categories.yaml` template, parser, and validator.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::app_paths::AppPaths;
use crate::error::{Result, SecondBrainError};

/// Single user-defined category entry in `categories.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategorySpec {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub examples: Vec<String>,
    pub color: Option<String>,
}

/// Top-level document structure of `categories.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoriesFile {
    pub categories: Vec<CategorySpec>,
}

/// Returns the default starter `categories.yaml` template.
pub fn default_categories_yaml() -> &'static str {
    r##"categories:
  - name: Notes
    description: Personal thoughts, meeting notes, and freeform ideas.
    examples:
      - Weekly project planning notes
      - Quick idea for a weekend project
    color: "#3B82F6"
  - name: Bookings & Receipts
    description: Travel itineraries, reservations, invoices, and payment confirmations.
    examples:
      - Flight booking confirmation email
      - Hardware store receipt
    color: "#10B981"
  - name: Reading
    description: Articles, essays, books, and links saved to read later.
    examples:
      - Long-form engineering essay
      - Book recommendation list
    color: "#8B5CF6"
  - name: Tasks
    description: Actionable to-dos, follow-ups, and reminders.
    examples:
      - Renew vehicle registration before Friday
      - Schedule annual checkup
    color: "#F59E0B"
  - name: Reference
    description: Manuals, guides, checklists, and evergreen lookup material.
    examples:
      - Home appliance warranty sheet
      - Keyboard shortcut cheat sheet
    color: "#6B7280"
"##
}

/// Returns the path to `categories.yaml` inside `paths.data_dir()`.
pub fn categories_path(paths: &AppPaths) -> PathBuf {
    paths.data_dir().join("categories.yaml")
}

/// Writes the default `categories.yaml` only if it does not already exist.
///
/// Never overwrites an existing user-modified file.
pub fn ensure_default_categories_file(paths: &AppPaths) -> Result<PathBuf> {
    paths.ensure_dirs()?;
    let path = categories_path(paths);
    if !path.exists() {
        fs::write(&path, default_categories_yaml())?;
    }
    Ok(path)
}

/// Parses and validates a `categories.yaml` string.
pub fn parse_categories_yaml(raw: &str) -> Result<Vec<CategorySpec>> {
    let parsed: CategoriesFile = serde_yaml_ng::from_str(raw)
        .map_err(|err| SecondBrainError::Config(format!("invalid categories YAML: {err}")))?;

    let mut seen_names = HashSet::new();
    for spec in &parsed.categories {
        let name = spec.name.trim();
        if name.is_empty() {
            return Err(SecondBrainError::Config(
                "category name must not be empty".to_string(),
            ));
        }
        if spec.description.trim().is_empty() {
            return Err(SecondBrainError::Config(format!(
                "category '{name}' description must not be empty"
            )));
        }

        let normalized = name.to_ascii_lowercase();
        if !seen_names.insert(normalized) {
            return Err(SecondBrainError::Config(format!(
                "duplicate category name '{name}'"
            )));
        }

        if let Some(color) = &spec.color {
            validate_hex_color(name, color)?;
        }
    }

    Ok(parsed.categories)
}

/// Loads, parses, and validates `categories.yaml` from `path`.
pub fn load_categories_file(path: &Path) -> Result<Vec<CategorySpec>> {
    let raw = fs::read_to_string(path)?;
    parse_categories_yaml(&raw)
}

fn validate_hex_color(category_name: &str, color: &str) -> Result<()> {
    let bytes = color.as_bytes();
    let valid = bytes.len() == 7
        && bytes[0] == b'#'
        && bytes[1..].iter().all(|b| b.is_ascii_hexdigit());
    if !valid {
        return Err(SecondBrainError::Config(format!(
            "category '{category_name}' has invalid hex color '{color}' (expected #RRGGBB)"
        )));
    }
    Ok(())
}
