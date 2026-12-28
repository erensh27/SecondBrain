# Dependencies

## License Policy

SecondBrain uses **permissive licenses only** (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `MPL-2.0`). No GPL or AGPL code is permitted. Every crate added to the workspace must be recorded below with its exact resolved version, SPDX license identifier, and purpose.

## Workspace Dependencies

| Crate | Version | License | Purpose |
| --- | --- | --- | --- |
| `thiserror` | `2.0.27` | `MIT OR Apache-2.0` | Derive macro for `SecondBrainError` display and error trait implementations |
| `rusqlite` | `0.44.0` | `MIT` | Embedded SQLite (`bundled` feature) for WAL storage, migrations, and CRUD |
| `sha2` | `0.11.3` | `MIT OR Apache-2.0` | SHA-256 content hashing for content-addressed attachment storage |
| `uuid` | `1.30.0` | `MIT OR Apache-2.0` | UUID v4 identifier generation (`v4` feature) for store records |
| `chrono` | `0.4.46` | `MIT OR Apache-2.0` | UTC RFC 3339 timestamps (`clock`, `std` features) for store records and migrations |
