<div align="center">

# SecondBrain

**A private, local-first desktop app to capture a thought in under a second, file it into your own categories, and find it months later by describing it.**

[![Version](https://img.shields.io/badge/version-0.0.2-5b9aff?style=flat-square)](https://github.com/erensh27/SecondBrain/releases/tag/v0.0.2)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-3ea875?style=flat-square)](DEPENDENCIES.md)
[![Core](https://img.shields.io/badge/core-Rust-e6e8eb?style=flat-square)](crates/secondbrain-core)
[![Shell](https://img.shields.io/badge/desktop-Tauri%202-24c8db?style=flat-square)](src-tauri)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux-6e7787?style=flat-square)](https://github.com/erensh27/SecondBrain/releases/latest)

<br />

![SecondBrain main desktop workspace in dark mode](docs/screenshots/main-dark.png)

<sub>Rendered from the app's design system and interactive UI preview on a seeded library (no external server connected).</sub>

</div>

---

SecondBrain keeps notes, links, files, and reminders in a single SQLite database on your own machine. Forward a randomly named train ticket PDF, and searching **"train ticket delhi january"** or **"flight to delhi next month"** still surfaces it — with extracted booking fields, inline preview, and matching snippet. No account, no cloud, no telemetry, and no background server to babysit.

## Download

Grab ready-to-run installers from the [latest GitHub Release (`v0.0.2`)](https://github.com/erensh27/SecondBrain/releases/tag/v0.0.2):

- **Windows (x64):** `SecondBrain_0.0.2_x64-setup.exe` (NSIS) or `SecondBrain_0.0.2_x64_en-US.msi`
- **Linux (x64):** `SecondBrain_0.0.2_amd64.deb` (Debian/Ubuntu 22.04+) or `SecondBrain_0.0.2_amd64.AppImage` (portable)
- **Verify:** `SHA256SUMS.txt` is attached to every release. *(macOS builds are not included yet.)*

## Interface Tour

| Live search & highlights | Quick capture with live category |
| :---: | :---: |
| ![Live search highlighting Delhi and booking badge](docs/screenshots/search.png) | ![Capture modal predicting Bookings & Receipts while typing](docs/screenshots/capture.png) |
| Instant filtering with `<mark>` highlights, match-source badges (`booking`, `hybrid`, `closest`), and why-it-matched context. | Single-field capture (`Ctrl+N` / `Ctrl+Shift+Space`) with real-time zero-network category prediction and reminder presets. |

| Command palette (`Ctrl+K`) | Light mode |
| :---: | :---: |
| ![Command palette grouped into Actions, Categories, and Items](docs/screenshots/command-palette.png) | ![SecondBrain main desktop workspace in light mode](docs/screenshots/main-light.png) |
| Keyboard-first navigation across actions, categories, and library items — mouse optional everywhere. | Dark-first neutral surfaces with one accent color, paired with a calibrated light theme on an 8-point grid. |

---

## Features

- **Capture in under a second** — Global hotkey (`Cmd/Ctrl+Shift+Space`) opens a lightweight always-on-top capture window before the main window is even opened. Paste text, drop files, pick a reminder preset, press `Enter` to save, `Esc` to close.
- **Categories you own** — Edit `categories.yaml` (name, description, optional example phrases, color). Sync preserves existing IDs so item links stay intact. One-click category corrections record preferences that teach the classifier, and **Reclassify All** runs over your whole library.
- **Local-first classification (honest offline fallback)** — Calls any OpenAI-compatible local server you configure (default `http://127.0.0.1:11434`). When no endpoint is set or reachable, a deterministic local keyword and preference scorer takes over instantly — zero silent failures, zero network calls on the write path.
- **Find it by describing it** — SQLite FTS5 keyword search (titles, bodies, URLs, *and* extracted attachment chunks) fused with pure-Rust cosine vector similarity via Reciprocal Rank Fusion (`k = 60.0`), showing the exact matched snippet or chunk.
- **Structured booking & receipt fields** — Detects `flight`, `train`, `bus`, `hotel`, and `receipt` documents and extracts `origin`, `destination`, `travel_date`, and `type`. Free-form queries like `"delhi march"` or `"flight to delhi next month"` resolve against structured fields first with relative dates anchored to today. Every field is visible and editable, and user-verified edits survive re-extraction.
- **Any attachment, safely stored** — Files are copied (never moved or renamed) into a SHA-256 content-addressed store. PDFs get pure-Rust text extraction (`lopdf`), images run OCR through local `tesseract` when installed (degrading gracefully when absent), and thumbnails are generated at `256px`. Preview images, text, and PDFs inline, or open the original in your OS viewer.
- **Built-in reminders** — Attach due dates and times with natural input (`+30m`, `+2h`, `+3d`, `tomorrow 9am`, `2027-01-14 09:30`, or RFC 3339). An in-process poll timer fires native OS notifications with a top **"due now"** bar, snooze, and dismiss — no separate daemon required.
- **Export & import that round-trip** — Full JSON manifest + copied attachment blobs, with SHA-256 verification before SQLite writes inside a single idempotent transaction. Deleting a record never deletes the underlying blob unless explicitly confirmed.

## Performance Budget

Measured in release mode on a real 10,000-item SQLite library (250 booking records, 10,000 chunks with 64-dim `f32` embeddings). See [`docs/performance-report.md`](docs/performance-report.md) for hardware details and reproduction steps.

| Metric | Budget | Measured (10k items) | Status |
| --- | :---: | :---: | :---: |
| Cold start (`AppPaths` + `Store::open`) | `< 400 ms` | **`0.56 ms`** | PASS |
| Keyword search (p50 / p95 / max) | `p95 < 50 ms` | **`1.17 / 1.28 / 1.51 ms`** | PASS |
| Hybrid search — FTS5 + vector + RRF | `p95 < 50 ms` | **`22.81 / 24.79 / 26.36 ms`** | PASS |
| Smart search — booking + hybrid | `p95 < 50 ms` | **`18.72 / 20.51 / 21.12 ms`** | PASS |
| Idle memory (`VmRSS`, Linux) | `< 150 MB` | **`14.03 MB`** | PASS |
| Capture window show latency | `< 100 ms` | Pending GUI display session | Not measured in headless CI |

## Architecture

All storage, extraction, classification, search, booking parsing, reminders, and backup logic lives in Rust. The webview UI is strictly a rendering surface — **no Node, Python, or JVM runtime is shipped in the binary**.

```text
SecondBrain/
├── crates/secondbrain-core/   # Pure Rust library (zero windowing deps)
│   ├── src/app_paths.rs       # XDG/platform paths + SECONDBRAIN_DATA_DIR override
│   ├── src/store/             # Bundled SQLite WAL, atomic migrations, content-addressed blobs
│   ├── src/config/            # categories.yaml loader/validator + settings.json (redacted Debug)
│   ├── src/model/             # Blocking OpenAI-compatible client (rustls) + reclassify_all
│   ├── src/extract/           # MIME sniff, lopdf text, tesseract OCR, chunking, 256px thumbnails
│   ├── src/search/            # FTS5 triggers, pure-Rust cosine similarity, RRF fusion, snippets
│   ├── src/bookings/          # Deterministic field extraction + relative-date smart_search
│   ├── src/reminders/         # Due-soon, due-to-fire, snooze, dismiss, DueNotification
│   ├── src/transfer/          # SHA-256-verified transactional JSON + blob export/import
│   ├── examples/perf_budget.rs
│   └── tests/                 # 68 unit + integration + clean-DB E2E tests
├── src-tauri/                 # Thin Tauri 2 desktop shell (global hotkey, tray, notifications)
├── ui/                        # Build-time TypeScript + Vite rendering surface (index + capture)
└── docs/
    ├── cards/                 # Acceptance cards for every v0.0.1 milestone
    ├── decisions/             # Architecture decision records (ADRs)
    ├── screenshots/           # UI/UX screenshots
    ├── performance-report.md
    └── release-notes-v0.0.1.md
```

## Quick Start

### Prerequisites

- **Rust** (stable, edition 2021) and **Node.js 20+** (build-time only for `ui/`)
- **Optional for OCR:** `tesseract-ocr` + `tesseract-ocr-eng` on `PATH`
- **Linux desktop build deps:**
  ```bash
  sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev \
    libayatana-appindicator3-dev librsvg2-dev patchelf libxdo-dev
  ```

### Build, Test, and Run

```bash
# Install UI build dependencies and build static assets
npm --prefix ui install
npm --prefix ui run build

# Run full workspace tests and lint checks
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# Build the desktop binary
cargo build --workspace --release

# Reproduce the 10k-item performance budget report
cargo run --release -p secondbrain-core --example perf_budget
```

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+Space` / `Cmd+Shift+Space` | Toggle global always-on-top Capture window |
| `Ctrl+N` / `Cmd+N` | Open in-app Capture modal |
| `Ctrl+K` / `Cmd+K` | Open Command Palette (actions, categories, items) |
| `/` or `Ctrl+F` | Focus instant library search |
| `j` / `k` or `↑` / `↓` | Move through results |
| `Ctrl+,` / `Cmd+,` | Open Settings (model endpoint, connection test, backups) |
| `Esc` | Close modal, cancel confirmation, or clear search |

## Data Safety & Backups

All data stays under your platform application data directory (`SECONDBRAIN_DATA_DIR` overrides it for testing or portable setups):

```text
<data_dir>/
├── secondbrain.db        # SQLite WAL database (items, FTS5, embeddings, bookings, reminders)
├── categories.yaml       # User-editable categories, descriptions, and example phrases
├── settings.json         # Local model endpoint URL, model names, timeout
├── attachments/<xx>/<sha256>  # Immutable content-addressed file copies
└── thumbnails/<sha256>.png    # Generated image previews
```

- **Export / Import** from **Settings** writes `export.json` plus a copied `attachments/` tree. Import verifies every blob's SHA-256 hash *before* committing inside a single SQLite transaction.
- **No silent deletion** — removing an attachment deletes its metadata row only after confirmation; underlying blobs stay untouched on disk unless explicitly purged with confirmation.

## Design Principles

- One accent color, calm neutral surfaces, dark-first with a calibrated light theme.
- No gradients, no glassmorphism, no card shadows, no emoji as icons.
- 8-point spacing grid, three type sizes (`16px` / `13px` / `11px`), monospace metadata.
- Motion only to explain a change (`120ms` state, `180ms` panels, full `prefers-reduced-motion` support).
- Permissive licenses only (`MIT`, `Apache-2.0`, `BSD`, `ISC`, `Zlib`, `MPL-2.0`) — every dependency is audited in [`DEPENDENCIES.md`](DEPENDENCIES.md).

## Documentation & License

- [Roadmap (`ROADMAP.md`)](ROADMAP.md) · [Changelog (`CHANGELOG.md`)](CHANGELOG.md) · [Release Notes (`v0.0.2`)](docs/release-notes-v0.0.2.md)
- [Performance Report](docs/performance-report.md) · [Dependencies Ledger](DEPENDENCIES.md) · [ADRs (`docs/decisions/`)](docs/decisions/)

Licensed under **MIT OR Apache-2.0**.
