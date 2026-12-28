//! Core domain library for SecondBrain.
//!
//! All application logic lives in this crate with no webview or desktop
//! windowing dependencies.
//!
//! # Planned Module Layout
//!
//! Modules are added incrementally as each feature card is implemented:
//!
//! - `error` — shared error type (`SecondBrainError`) and `Result<T>` alias
//! - `app_paths` — platform data directory resolution and derived paths
//! - `store` — SQLite WAL persistence, migrations, and attachment storage
//! - `config` — configuration and category definitions loading/validation
//! - `model` — local model HTTP client, classification, and corrections
//! - `extract` — file ingestion, PDF extraction, OCR, chunking, and thumbnails
//! - `search` — FTS5 full-text search, vector similarity, RRF fusion, and snippets
//! - `booking` — structured booking/receipt extraction and queries
//! - `reminders` — due date/time scheduling, snooze, and firing state
//! - `transfer` — JSON and attachments export/import round-trip

pub mod app_paths;
pub mod bookings;
pub mod config;
pub mod error;
pub mod extract;
pub mod model;
pub mod reminders;
pub mod search;
pub mod store;
pub mod transfer;

/// Crate version matching `Cargo.toml`.
pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::CRATE_VERSION;

    #[test]
    fn crate_version_matches_cargo_pkg_version() {
        assert!(!CRATE_VERSION.is_empty());
        assert_eq!(CRATE_VERSION, env!("CARGO_PKG_VERSION"));
    }
}
