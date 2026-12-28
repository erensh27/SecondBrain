# ADR 0007: Tauri 2 Desktop Shell and Calm Design System

- **Status:** Accepted
- **Date:** 2026-12-28
- **Scope:** SecondBrain v0.0.1 (`CARD-10` and `CARD-11`)

## Context

`secondbrain-core` now provides the complete local persistence, extraction, OCR, hybrid search, booking extraction, reminders, and backup engine in pure Rust. CARD-10 attaches the native desktop shell and rendering surface without moving any domain logic out of Rust.

## Decision

### 1. Repository Layout

- `src-tauri/`: Tauri 2 Rust host crate (member of the root Cargo workspace). Thin IPC command adapter wrapping `Arc<Mutex<Store>>`, `AppPaths`, and `AppSettings`.
- `ui/`: Lightweight **TypeScript + Vite** rendering surface compiled statically to `ui/dist/` and embedded into the native binary by Tauri 2. No Node runtime is shipped.

### 2. Window Architecture

- **`main` window:** Starts hidden only when launched straight into capture or tray-first flow; otherwise opens with persisted geometry from `<data_dir>/window_geometry.json`. Houses sidebar (`Inbox`, `Categories`, `Reminders`, `All`), dense calm item list, detail pane (inline attachment preview, OS open button, editable booking fields, category correction, reminder controls, match snippet), and Settings view (endpoint, model names, connection test, offline banner, backup export/import, reclassify all).
- **`capture` window:** Small, always-on-top, clean frameless/minimal window usable before `main` has ever been opened. Single text input with live category chip preview (derived from local keyword/preference match while offline or model when explicitly requested), file attach/drag-and-drop, `Enter` to save, `Escape` to hide.

### 3. Native Integrations

- **Global shortcut:** `tauri-plugin-global-shortcut` (default `CmdOrCtrl+Shift+Space`) toggles the `capture` window.
- **Notifications:** `tauri-plugin-notification` driven by a lightweight in-process reminder timer thread inside `src-tauri` polling `Store::list_due_to_fire(Utc::now())` (no external daemon).
- **System tray:** Built-in Tauri 2 tray icon (`tray-icon` feature) with menu items: `Capture`, `Quick Search`, `Show Main Window`, `Quit`.
- **Window geometry:** Persisted in `<data_dir>/window_geometry.json` (`x`, `y`, `width`, `height`, `maximized`) on move/resize/close.

### 4. Visual Design System

- **Palette:** Dark-first neutral surfaces with a single accent color (`#4F8CFF` or crisp neutral-blue), plus a working light-mode toggle persisted in `localStorage`/settings.
- **Strictly forbidden:** Gradients, glassmorphism/blur cards, drop-shadow cards, emojis used as UI icons (use clean inline SVG monochrome strokes).
- **Layout & Type:** 8pt spacing grid, 3 type sizes (`13px` body, `11px` metadata, `16px` title/heading), monospace font stack for dates/hashes/paths/scores.
- **Motion:** `120ms` state transitions, `180ms` panel transitions, respecting `prefers-reduced-motion`.
- **Keyboard-first:** Full navigation via `Cmd/Ctrl-K` command palette (`Up`/`Down`/`Enter`/`Escape`), list arrow navigation, and `Enter`/`Escape` in capture.
- **Empty states:** Concise text teaching the one shortcut that matters (`Cmd/Ctrl+Shift+Space` to capture, `Cmd/Ctrl-K` to search) — no illustrations, no placeholders, no "coming soon".

### 5. Verification Strategy on Headless Linux

- Frontend: `npm --prefix ui run build` (strict TypeScript typecheck via `tsc --noEmit` + Vite production bundle).
- Rust: `cargo check --workspace`, `cargo test --workspace`, and `cargo clippy --workspace --all-targets -- -D warnings`.
- Every IPC command delegates directly to `secondbrain-core` (zero stubs, zero dead buttons).
- Actual GUI window-open latency (`< 100 ms`) is documented honestly as requiring a display server when run in a headless CI/VM environment.

## Consequences

### Positive

- Native binary with zero bundled scripting runtime.
- Minimal npm dependency surface and sub-second frontend builds.
- Consistent, calm, keyboard-driven visual language.

### Trade-offs

- Linux builds require `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, and `libayatana-appindicator3-dev`.
- End-to-end visual inspection requires a display server (e.g., X11/Wayland/Xvfb).
