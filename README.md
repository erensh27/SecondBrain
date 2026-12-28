# SecondBrain

SecondBrain (v0.0.1) is a local-first personal knowledge capture, search, and reminder application.

## Architecture

- `crates/secondbrain-core`: Pure Rust library crate containing all domain logic, with no webview or windowing dependencies.
- `src-tauri`: Desktop shell crate (planned in CARD-10) using Tauri 2 to connect a lightweight rendering surface directly to `secondbrain-core`.

All storage, extraction, classification, search, scheduling, and import/export logic lives in Rust. No Node, Python, or JVM runtime is shipped in the application binary.

## Build and Test

```bash
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets
```

## Dependencies and Licensing

All dependencies use permissive licenses only. See [DEPENDENCIES.md](DEPENDENCIES.md) for the tracked crate ledger.
