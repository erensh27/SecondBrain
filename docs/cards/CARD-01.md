# CARD-01: Workspace Scaffold & Core Architecture

## Goal

Establish the initial Cargo workspace, core library crate (`secondbrain-core`), dependency tracking ledger, project README, `.gitignore`, and foundational utilities (`error`, `app_paths`, crate version constant) with passing unit tests and a clean initial commit on `main`.

## Checklist Mapping

- `ROADMAP.md` row **0**: Workspace scaffold & architecture (`CARD-01`).

## Concrete Behavior & API/Schema Contract

### 1. Repository Files

- `Cargo.toml` (workspace root)
  - `[workspace]` with `resolver = "2"` and `members = ["crates/secondbrain-core"]`.
  - `[workspace.package]` defining `version = "0.0.1"`, `edition = "2021"` (or `2024` if compatible with `rustc 1.100.0`; record exact choice in `Cargo.toml`), `license = "MIT OR Apache-2.0"` (or permissive license matching project intent).
- `.gitignore`
  - Must ignore:
    - Rust build artifacts: `/target/`, `target/`
    - Node/frontend artifacts: `node_modules/`, `dist/`, `.svelte-kit/`
    - Local SQLite/data files: `*.db`, `*.db-wal`, `*.db-shm`, `*.sqlite`, `*.sqlite3`, `*.sqlite-wal`, `*.sqlite-shm`
    - OS/editor junk: `.DS_Store`, `Thumbs.db`, `*.swp`, `*.swo`, `*~`
- `crates/secondbrain-core/Cargo.toml`
  - Package name: `secondbrain-core`
  - Inherits workspace version/edition where appropriate.
  - Minimal dependencies only: `thiserror` (permissive license: `MIT OR Apache-2.0`). No unused crates added prematurely.
- `DEPENDENCIES.md`
  - Markdown table listing every crate added to the workspace (at minimum `thiserror`), with columns: `Crate`, `Version`, `License`, `Purpose`.
  - Note the policy: permissive licenses only (MIT/Apache-2.0/BSD/ISC/Zlib/MPL-2.0); no GPL/AGPL code.
- `README.md`
  - Concise English overview of SecondBrain v0.0.1 (local-first personal knowledge capture, search, and reminders).
  - Architecture summary referencing `crates/secondbrain-core` (all logic in Rust) and the future `src-tauri` desktop shell (added in CARD-10).
  - Exact build and test commands (`cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets`).
  - Zero mentions of any other note, bookmark, or second-brain app/product.

### 2. `crates/secondbrain-core/src/lib.rs`

Public exports:

- `pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");`
- `pub mod error;`
- `pub mod app_paths;`
- Crate-level rustdoc summarizing the planned module layout (`store`, `config`, `model`, `extract`, `search`, `booking`, `reminders`, `transfer`) as architecture documentation only.
- **No fake modules, no `todo!()`, no `unimplemented!()`, no dummy feature functions.**

### 3. `crates/secondbrain-core/src/error.rs`

- `pub type Result<T> = std::result::Result<T, SecondBrainError>;`
- `#[derive(Debug, thiserror::Error)] pub enum SecondBrainError` with minimal, real variants needed by the crate today:
  - `Io(#[from] std::io::Error)` — formatted with `#[error("I/O error: {0}")]`
  - `InvalidPath(String)` — formatted with `#[error("Invalid path: {0}")]`
  - `DataDirUnavailable` — formatted with `#[error("Unable to determine application data directory")]`
- Do not add speculative variants for unimplemented features (SQLite, HTTP, OCR, etc.); each future card adds its own variants when it introduces real callers.

### 4. `crates/secondbrain-core/src/app_paths.rs`

- Constant: `pub const APP_DIR_NAME: &str = "secondbrain";`
- Constant: `pub const DATA_DIR_ENV: &str = "SECONDBRAIN_DATA_DIR";`
- Struct:
  ```rust
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct AppPaths {
      data_dir: PathBuf,
  }
  ```
- Methods on `AppPaths`:
  - `pub fn new(data_dir: PathBuf) -> Result<Self>`
    - Rejects empty paths (`data_dir.as_os_str().is_empty()`) with `Err(SecondBrainError::InvalidPath(...))`.
    - Returns `Ok(Self { data_dir })`.
  - `pub fn resolve(override_dir: Option<&Path>) -> Result<Self>`
    - Precedence order:
      1. If `override_dir` is `Some(path)`, use `path.to_path_buf()` (calls `Self::new`).
      2. Else if env var `SECONDBRAIN_DATA_DIR` is set and non-empty, use its value as `PathBuf`.
      3. Else resolve platform default:
         - On Linux/Unix: if `XDG_DATA_HOME` is set and non-empty, `<XDG_DATA_HOME>/secondbrain`; otherwise if `HOME` is set and non-empty, `<HOME>/.local/share/secondbrain`.
         - On macOS: if `HOME` is set and non-empty, `<HOME>/Library/Application Support/secondbrain`.
         - On Windows: if `LOCALAPPDATA` is set and non-empty, `<LOCALAPPDATA>/secondbrain`.
         - If none of the above are available, return `Err(SecondBrainError::DataDirUnavailable)`.
  - `pub fn data_dir(&self) -> &Path` — returns `&self.data_dir`.
  - `pub fn database_path(&self) -> PathBuf` — returns `self.data_dir.join("secondbrain.db")`.
  - `pub fn attachments_dir(&self) -> PathBuf` — returns `self.data_dir.join("attachments")`.
  - `pub fn config_path(&self) -> PathBuf` — returns `self.data_dir.join("config.yaml")`.
  - `pub fn ensure_dirs(&self) -> Result<()>` — creates `self.data_dir` and `self.attachments_dir()` via `std::fs::create_dir_all`.
- Provide a pure helper function (e.g., `pub(crate) fn resolve_from_env(...)` or private helper taking closures/env values) so unit tests can verify XDG fallback, `SECONDBRAIN_DATA_DIR` precedence, and missing-env error behavior **without** mutating global process environment variables in parallel tests.

### 5. Initial Commit on `main`

- Commit all CARD-01 deliverables along with the existing `ROADMAP.md`, `CHANGELOG.md`, `docs/cards/CARD-01.md`, and `docs/decisions/0001-stack-and-architecture.md`.
- Conventional commit message, e.g.: `chore: scaffold cargo workspace and secondbrain-core`.

## Edge Cases

1. Empty `override_dir` (`Some(Path::new(""))`) must return `Err(SecondBrainError::InvalidPath(_))`.
2. Empty or whitespace-only `SECONDBRAIN_DATA_DIR` must be ignored (treated as unset) rather than resolving to the current working directory.
3. Empty `XDG_DATA_HOME` must fall back to `$HOME/.local/share/secondbrain` on Linux.
4. Neither `XDG_DATA_HOME` nor `HOME` set (and no override / `SECONDBRAIN_DATA_DIR`) must return `Err(SecondBrainError::DataDirUnavailable)`.
5. Relative paths passed in `override_dir` are accepted by `AppPaths::new` (do not reject valid relative test paths).
6. Calling `ensure_dirs()` on an already-existing directory must succeed idempotently.

## Non-Goals

- No SQLite dependency, schema, or migrations (CARD-02).
- No config parsing or `categories.yaml` (CARD-03).
- No HTTP client or model integration (CARD-03).
- No Tauri crate or frontend files (CARD-10).
- No placeholder functions, empty feature files, or `todo!()` macros.

## Exact Automated Tests That Prove It

Unit tests in `crates/secondbrain-core` (`cargo test --workspace`):

1. `crate_version_matches_cargo_pkg_version` — asserts `CRATE_VERSION == env!("CARGO_PKG_VERSION")` and is non-empty.
2. `error_display_formatting` — verifies `Display` output for `SecondBrainError::Io`, `SecondBrainError::InvalidPath`, and `SecondBrainError::DataDirUnavailable` is non-empty, English, and includes the inner context.
3. `app_paths_override_takes_precedence` — passes `Some(override_path)` alongside non-empty env values and verifies `data_dir()` equals `override_path`.
4. `app_paths_empty_override_rejected` — passes `Some(Path::new(""))` and asserts `Err(SecondBrainError::InvalidPath(_))`.
5. `app_paths_env_override_and_empty_env_ignored` — verifies non-empty `SECONDBRAIN_DATA_DIR` is used, while `""` or whitespace falls through to XDG/HOME.
6. `app_paths_xdg_and_home_fallback` — verifies `XDG_DATA_HOME` produces `<XDG_DATA_HOME>/secondbrain`, and missing/empty `XDG_DATA_HOME` falls back to `<HOME>/.local/share/secondbrain`.
7. `app_paths_missing_env_returns_error` — verifies missing override and missing env vars return `Err(SecondBrainError::DataDirUnavailable)`.
8. `app_paths_derived_paths` — verifies `database_path()`, `attachments_dir()`, and `config_path()` join cleanly under `data_dir()`.
9. `app_paths_ensure_dirs_creates_and_is_idempotent` — creates a unique temp directory under `std::env::temp_dir()` (cleaned up after the test), calls `ensure_dirs()` twice, asserts both `data_dir()` and `attachments_dir()` exist as directories.

Verification commands expected to pass with zero errors:

- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings` (or clean clippy with no warnings)
- `git status` clean after commit on `main`.

## Definition of Done

- [ ] Root `Cargo.toml` (`resolver = "2"`, member `crates/secondbrain-core`) exists and builds cleanly.
- [ ] `.gitignore` covers Rust, Node, OS junk, and local SQLite/data files.
- [ ] `crates/secondbrain-core` exports `CRATE_VERSION`, `error::{Result, SecondBrainError}`, and `app_paths::{APP_DIR_NAME, DATA_DIR_ENV, AppPaths}`.
- [ ] No fake feature implementations, `todo!()`, `unimplemented!()`, or placeholder strings exist.
- [ ] `DEPENDENCIES.md` documents every added crate with exact version, permissive SPDX license, and purpose.
- [ ] `README.md` is concise, English-only, has accurate build/test commands, and names zero other note/bookmark/second-brain apps.
- [ ] All 9 unit tests pass under `cargo test --workspace`.
- [ ] `cargo clippy --workspace --all-targets` passes cleanly.
- [ ] Initial conventional commit is on `main` and includes `ROADMAP.md`, `CHANGELOG.md`, `docs/cards/CARD-01.md`, and `docs/decisions/0001-stack-and-architecture.md`.
