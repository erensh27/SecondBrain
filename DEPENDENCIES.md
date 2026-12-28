# Dependencies

## License Policy

SecondBrain uses **permissive licenses only** (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `MPL-2.0`). No GPL or AGPL code is permitted. Every crate added to the workspace must be recorded below with its exact resolved version, SPDX license identifier, and purpose.

## Workspace Rust Dependencies

| Crate | Version | License | Purpose |
| --- | --- | --- | --- |
| `thiserror` | `2.0.27` | `MIT OR Apache-2.0` | Derive macro for `SecondBrainError` display and error trait implementations |
| `rusqlite` | `0.44.0` | `MIT` | Embedded SQLite (`bundled` feature) for WAL storage, migrations, and CRUD |
| `sha2` | `0.11.3` | `MIT OR Apache-2.0` | SHA-256 content hashing for content-addressed attachment storage |
| `uuid` | `1.30.0` | `MIT OR Apache-2.0` | UUID v4 identifier generation (`v4` feature) for store records |
| `chrono` | `0.4.46` | `MIT OR Apache-2.0` | RFC 3339 timestamps (`clock`, `std` features) for store records, reminders, and the window |
| `serde` | `1.0.230` | `MIT OR Apache-2.0` | Serialization/deserialization framework (`derive` feature) for config and API payloads |
| `serde_json` | `1.0.157` | `MIT OR Apache-2.0` | JSON parsing and serialization for `settings.json`, `examples_json`, and model API |
| `serde_yaml_ng` | `0.10.0` | `MIT` | YAML parsing for user-editable `categories.yaml` |
| `reqwest` | `0.13.5` | `MIT OR Apache-2.0` | Blocking HTTP client (`blocking`, `json`, `rustls` features) for local model endpoints |
| `lopdf` | `0.48.0` | `MIT` | Pure-Rust PDF text extraction and PDF fixture generation in tests |
| `image` | `0.25.10` | `MIT OR Apache-2.0` | Image decoding and PNG thumbnail generation (`png`, `jpeg`, `gif`, `bmp`, `tiff`, `webp`) |
| `eframe` | `0.28.1` | `MIT OR Apache-2.0` | Native window and event loop for the desktop shell |
| `egui` | `0.28.1` | `MIT OR Apache-2.0` | Immediate-mode drawing, layout, input and text for the desktop shell |

No webview runtime, no Node toolchain and no frontend build step are required.
