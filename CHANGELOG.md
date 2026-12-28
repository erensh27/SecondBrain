# Changelog

All notable changes to this project will be documented in this file.

The format is based on Keep a Changelog, and this project adheres to Semantic Versioning.

## [Unreleased]

### Added
- Initial project ledger and two-agent loop setup (`ROADMAP.md`, `CHANGELOG.md`).
- Cargo workspace with `crates/secondbrain-core`, `AppPaths`, `SecondBrainError`, `DEPENDENCIES.md`, and `README.md` (CARD-01, `43d8679`).
- Bundled SQLite WAL store, atomic `0001_initial_schema` migrations (8 tables + indexes), content-addressed copy-only attachment storage, and item/attachment CRUD APIs (CARD-02, `8d1e614`).
