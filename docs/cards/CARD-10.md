# CARD-10: Tauri 2 Desktop Shell, Capture Window & UI

## Goal

Add the Tauri 2 desktop host crate (`src-tauri/`) and a lightweight TypeScript + Vite rendering surface (`ui/`) implementing both the `main` window and the always-on-top `capture` window, global capture shortcut, `Cmd/Ctrl-K` command palette, system tray, reminder notifications, window geometry persistence, inline attachment preview, booking field editing, category correction, and settings — with all domain logic strictly in Rust (`secondbrain-core`).

## Checklist Mapping

- `ROADMAP.md` row **1, 5, 6, 7, 8**: Tauri 2 desktop shell & UI (`CARD-10`).

## Concrete Behavior & API/Schema Contract

### 1. Workspace & Package Structure

- Add `"src-tauri"` to root `Cargo.toml` `[workspace] members`.
- `src-tauri/`:
  - `Cargo.toml`: `tauri` (`2`, features `["tray-icon"]`), `tauri-plugin-global-shortcut` (`2`), `tauri-plugin-notification` (`2`), `secondbrain-core` (path), `serde`, `serde_json`, `chrono`, `base64` (only if needed for inline preview data URIs; otherwise serve bytes cleanly). Build dep: `tauri-build` (`2`).
  - `tauri.conf.json`:
    - `productName`: `"SecondBrain"`, `version`: `"0.0.1"`, identifier: `"app.secondbrain.desktop"`.
    - `build`: `frontendDist: "../ui/dist"`, `beforeBuildCommand: "npm --prefix ../ui run build"` (or clean equivalent).
    - Two windows:
      - `main` (`title: "SecondBrain"`, default `1120x740`, `visible: false` initially or shown cleanly via tray/shortcut/app launch — prefer `visible: true` on launch so opening the app works directly, while `capture` is also independently toggleable).
      - `capture` (`title: "Capture"`, `560x160`, `alwaysOnTop: true`, `decorations: false`, `resizable: false`, `visible: false`, `center: true`).
  - `src/main.rs` and `src/lib.rs`:
    - `AppState` holding `Mutex<Store>`, `AppPaths`, and `Mutex<AppSettings>`.
    - Window geometry persistence helper (`window_geometry.json` inside `AppPaths::data_dir()`).
    - Lightweight in-process reminder timer thread polling `Store::list_due_to_fire(Utc::now())` every 30s and emitting `tauri-plugin-notification` notifications + marking fired (and supporting snooze via IPC command).
    - Global shortcut (`CmdOrCtrl+Shift+Space`) toggling `capture` window focus/visibility.
    - System tray menu: `Capture`, `Quick Search` (shows `main` + emits event to open `Cmd/Ctrl-K` palette), `Show Main Window`, `Quit`.
  - Thin Tauri IPC commands delegating directly to `secondbrain-core` (zero fake stubs, zero dead buttons):
    - `get_app_info` -> version, data_dir, theme preference
    - `list_items` / `get_item_detail` (item + booking_fields + attachments + reminders + chunks)
    - `create_item_capture` (creates item, extracts booking fields if matched, optional attachment paths ingested via `extract::ingest_attachment`, optional category guess)
    - `update_item` / `delete_item`
    - `attach_file` (runs `extract::ingest_attachment`)
    - `get_attachment_preview` (returns plain text for text/*, or base64/data URI for images & PDFs)
    - `open_attachment_in_os` (uses `extract::open_in_os_command`, spawns detached)
    - `delete_attachment` (calls `store.delete_attachment_record(id, confirm)`)
    - `list_categories` / `correct_item_category`
    - `update_booking_fields`
    - `search_items` (calls `bookings::smart_search` with `Utc::now().date_naive()`)
    - `command_palette_search` (items + categories + built-in actions)
    - `list_due_soon_reminders` / `create_reminder` / `snooze_reminder` / `dismiss_reminder`
    - `get_settings` / `save_settings` / `test_model_connection` / `reclassify_all_items`
    - `export_backup_cmd` / `import_backup_cmd`
    - `hide_capture_window` / `open_main_window`
    - `save_window_geometry` / `load_window_geometry`
- `ui/`:
  - `package.json` with minimal dev deps only: `typescript`, `vite`, `@tauri-apps/api` (or clean `window.__TAURI__.core.invoke` / `@tauri-apps/api/core` — permissive MIT/Apache-2.0, recorded in `DEPENDENCIES.md`).
  - `tsconfig.json` with `strict: true`.
  - `vite.config.ts` outputting to `dist/` with multi-entry HTML (`index.html` for `main`, `capture.html` for `capture`).
  - `src/styles.css`: dark-first neutral palette + 1 accent color, `[data-theme="light"]` toggle, 8pt spacing grid, 3 type sizes, monospace metadata, zero gradients, zero glassmorphism, zero card shadows, `120ms` state / `180ms` panel transitions, `prefers-reduced-motion`.
  - `src/main.ts` (`main` window):
    - Sidebar: `Inbox`, `Categories`, `Reminders`, `All` + `Settings` trigger + theme toggle.
    - Dense calm list: title, 1-line context/snippet, category dot, monospace date, no card shadows.
    - Detail pane: title/body/URL, match snippet banner when searching, inline attachment preview (images, PDFs, plain text) + `Open in OS` button + delete confirmation, visible & editable booking fields (`type`, `origin`, `destination`, `travel_date`), one-click category correction picker, reminder date/time creator + snooze + dismiss.
    - `Cmd/Ctrl-K` command palette overlay with full keyboard navigation (`Up`/`Down`/`Enter`/`Escape`) searching items, categories, and actions (`New Capture`, `Due Soon`, `Settings`, `Toggle Theme`, `Reclassify All`, `Export Backup`).
    - Settings view: endpoint URL, chat model, embedding model, API key input (never displayed back in plaintext after save or logged), timeout, `Test Connection` button with plain-English result, offline indicator banner, `Reclassify All`, `Export Backup`, `Import Backup`.
    - Empty states teaching the one shortcut that matters (`Cmd/Ctrl+Shift+Space` to capture, `Cmd/Ctrl-K` to search) with zero illustrations.
  - `src/capture.ts` (`capture` window):
    - Single text input with live-updating category chip as you type (local heuristic preview + configured categories).
    - File pick button + drag-and-drop zone attaching any file.
    - `Enter` saves via `create_item_capture` and clears/hides; `Escape` hides.
- Update `DEPENDENCIES.md` with exact resolved versions, SPDX licenses, and purposes for every new Rust crate and npm package.

## Edge Cases

1. `capture` window works cleanly before `main` window has ever been focused/rendered.
2. Offline model server shows a calm offline banner in Settings/capture without blocking saves, search, or reminders.
3. Invalid/missing `window_geometry.json` falls back cleanly to default window dimensions without panicking.
4. No emoji characters used as UI icons anywhere in `ui/`.
5. Zero dead buttons, zero "coming soon", zero placeholder screens — every button calls a real IPC command wired to `secondbrain-core`.
6. Pure Rust unit tests in `src-tauri` verify geometry persistence round-trip/fallback and `command_palette` / state helpers headlessly without needing a display server.

## Non-Goals

- No external daemon process.
- No Node/Python/JVM runtime bundled in the final binary.
- No automated visual screenshot tests in this headless VM (honestly noted in `CHANGELOG.md`/release notes).

## Exact Automated Tests & Verification Commands

- `npm --prefix ui run build` (must run `tsc --noEmit && vite build` with zero errors)
- `cargo test --workspace` (all 67 core tests + `src-tauri` geometry/adapter unit tests)
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo build --workspace` (compiles `secondbrain-core` and `src-tauri` cleanly against `webkit2gtk-4.1`, `gtk+-3.0`, `libayatana-appindicator3`)

## Definition of Done

- [ ] `src-tauri/` is a workspace member and compiles cleanly against system Tauri 2 deps.
- [ ] `ui/` builds cleanly with strict TypeScript and Vite (`tsc --noEmit && vite build`).
- [ ] All IPC commands delegate cleanly to `secondbrain-core` with zero fake stubs or dead buttons.
- [ ] Two windows (`main`, `capture`), global shortcut, in-process reminder notification timer, system tray, `Cmd/Ctrl-K` palette, window geometry persistence, theme toggle, booking editor, inline preview, and settings are all implemented.
- [ ] Design system strictly followed (dark-first neutral + 1 accent, light mode toggle, zero gradients, zero glassmorphism, zero emoji icons, 8pt grid, 3 type sizes, monospace metadata, 120ms/180ms motion).
- [ ] `DEPENDENCIES.md` updated with exact resolved versions and permissive licenses for every new crate and npm package.
- [ ] `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and `npm --prefix ui run build` all pass.
- [ ] Zero forbidden app names, zero placeholders, English only.
- [ ] Single conventional commit on `main`.
