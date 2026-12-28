# Dependencies

## License Policy

SecondBrain uses **permissive licenses only** (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `MPL-2.0`). No GPL or AGPL code is permitted. Every crate and frontend build package added to the workspace must be recorded below with its exact resolved version, SPDX license identifier, and purpose.

## Workspace Rust Dependencies

| Crate | Version | License | Purpose |
| --- | --- | --- | --- |
| `thiserror` | `2.0.27` | `MIT OR Apache-2.0` | Derive macro for `SecondBrainError` display and error trait implementations |
| `rusqlite` | `0.44.0` | `MIT` | Embedded SQLite (`bundled` feature) for WAL storage, migrations, and CRUD |
| `sha2` | `0.11.3` | `MIT OR Apache-2.0` | SHA-256 content hashing for content-addressed attachment storage |
| `uuid` | `1.30.0` | `MIT OR Apache-2.0` | UUID v4 identifier generation (`v4` feature) for store records |
| `chrono` | `0.4.46` | `MIT OR Apache-2.0` | UTC RFC 3339 timestamps (`clock`, `std` features) for store records and migrations |
| `serde` | `1.0.230` | `MIT OR Apache-2.0` | Serialization/deserialization framework (`derive` feature) for config and API payloads |
| `serde_json` | `1.0.157` | `MIT OR Apache-2.0` | JSON parsing and serialization for `settings.json`, `examples_json`, and model API |
| `serde_yaml_ng` | `0.10.0` | `MIT` | YAML parsing for user-editable `categories.yaml` |
| `reqwest` | `0.13.5` | `MIT OR Apache-2.0` | Blocking HTTP client (`blocking`, `json`, `rustls` features) for local model endpoints |
| `lopdf` | `0.48.0` | `MIT` | Pure-Rust PDF text extraction and PDF fixture generation in tests |
| `image` | `0.25.10` | `MIT OR Apache-2.0` | Image decoding and PNG thumbnail generation (`png`, `jpeg`, `gif`, `bmp`, `tiff`, `webp`) |
| `tauri` | `2.13.1` | `MIT OR Apache-2.0` | Native desktop shell host and system tray (`tray-icon` feature) |
| `tauri-build` | `2.8.1` | `MIT OR Apache-2.0` | Build-time resource embedding and configuration codegen for `src-tauri` |
| `tauri-plugin-global-shortcut` | `2.4.1` | `MIT OR Apache-2.0` | Global capture shortcut registration (`CmdOrCtrl+Shift+Space`) |
| `tauri-plugin-notification` | `2.8.1` | `MIT OR Apache-2.0` | Native desktop notification dispatch for due reminders |
| `base64` | `0.22.1` | `MIT OR Apache-2.0` | Data URI encoding for inline image and PDF attachment previews |

## Frontend Build-Time Packages (`ui/`)

Node and Vite are used strictly at build time to compile static assets embedded into the binary. No Node runtime is shipped with SecondBrain.

| Package | Version | License | Purpose |
| --- | --- | --- | --- |
| `@tauri-apps/api` | `2.13.0` | `Apache-2.0 OR MIT` | Typed IPC `invoke` and event `listen` bindings to `src-tauri` |
| `typescript` | `5.9.3` | `Apache-2.0` | Strict static type checking for the rendering surface |
| `vite` | `7.3.8` | `MIT` | Multi-entry production bundler for `index.html` and `capture.html` |
