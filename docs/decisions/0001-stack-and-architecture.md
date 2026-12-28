# ADR 0001: Stack and Core Architecture

- **Status:** Accepted
- **Date:** 2026-12-28
- **Scope:** SecondBrain v0.0.1

## Context

SecondBrain is a local-first personal knowledge capture, search, and reminder application. It needs to:

1. Ship as a single, self-contained native desktop binary with no bundled Node, Python, or JVM runtime.
2. Perform all storage, text extraction, OCR orchestration, classification, hybrid search, structured field parsing, reminder scheduling, and import/export logic in Rust.
3. Keep startup fast, memory footprint low, and data fully local and portable (SQLite + content-addressed attachment files).
4. Allow all core behavior to be developed and verified headlessly with `cargo test` before wiring up the desktop UI.

## Decision

### 1. Workspace Layout

Use a Cargo workspace (`resolver = "2"`) at the repository root:

- `crates/secondbrain-core`: Pure Rust library crate containing all domain logic. Has no dependency on webview or desktop windowing libraries.
  - Planned internal module boundaries (added strictly when implemented in their respective cards; no fake stubs):
    - `error` — shared error type (`SecondBrainError`) and `Result<T>` alias (CARD-01)
    - `app_paths` — platform data directory resolution with deterministic test override (CARD-01)
    - `store` — SQLite WAL persistence, schema migrations, content-addressed attachment storage (CARD-02)
    - `config` — configuration and `categories.yaml` loading/validation (CARD-03)
    - `model` — OpenAI-compatible local model HTTP client, classification, corrections, reclassification (CARD-03)
    - `extract` — file ingestion, PDF text extraction, OCR, chunking, thumbnail generation (CARD-04)
    - `search` — FTS5 full-text search, vector similarity, reciprocal rank fusion (RRF), match snippets (CARD-05)
    - `booking` — structured booking and receipt field extraction and structured-first queries (CARD-06)
    - `reminders` — due date/time scheduling, snooze, due-soon queries, firing state (CARD-07)
    - `transfer` — JSON + attachments export/import round-trip and delete guards (CARD-08)
- `src-tauri`: Desktop shell crate added in CARD-10 using Tauri 2. It bridges IPC commands directly into `secondbrain-core`.

### 2. Desktop Shell and UI Surface

- **Framework:** Tauri 2 (Rust host process, system WebView). On Linux, uses `libwebkit2gtk-4.1-dev` and `libgtk-3-dev`.
- **Frontend:** Lightweight TypeScript + Svelte 5 rendering surface bundled statically at build time into the binary.
- **Boundary Rule:** The frontend holds no domain logic, no persistence logic, no search/ranking logic, and no scheduling logic. It renders state returned by Rust commands and dispatches user actions back to Rust. No Node runtime is shipped with the application.

### 3. Persistence Strategy

- **Structured Data & Search Index:** Embedded SQLite in WAL mode (introduced in CARD-02), using FTS5 for lexical search and stored embedding vectors for semantic search.
- **Binary Attachments:** Content-addressed files stored under the app data directory (`attachments/`), referenced by SHA-256 digest from SQLite.
- **Portability:** Full export/import uses a documented JSON manifest plus the attachments folder (CARD-08).

### 4. Licensing and Dependency Policy

- All Rust crates and frontend build-time packages must use permissive licenses (MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, or MPL-2.0).
- No GPL/AGPL code may be copied or translated line-by-line.
- Every added crate is recorded in `DEPENDENCIES.md` with its exact version, SPDX license identifier, and purpose.

### 5. Build and Verification Toolchain

- Target build environment: Ubuntu 24.04 Linux, `rustc 1.100.0`, `cargo 1.100.0`, `sqlite3` dev headers.
- Frontend build tooling (used at compile time only in CARD-10): `node 22.23.5`, `npm 12.2.2`.
- Optional system tools invoked for later cards: `tesseract-ocr` (CARD-04), `libwebkit2gtk-4.1-dev` and `libgtk-3-dev` (CARD-10).

## Consequences

### Positive

- Core logic is fast to compile, headless-testable, and isolated from UI/platform churn.
- Native binary with minimal runtime overhead and zero embedded scripting runtimes.
- Clear incremental delivery across CARD-01 through CARD-11 with every card verifiable by automated tests.

### Trade-offs

- Linux builds for the desktop shell require WebKitGTK and GTK3 development packages.
- Strict separation between Rust core and webview UI requires explicit IPC command contracts in CARD-10.
