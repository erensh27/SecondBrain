# CARD-09: Performance Benchmarks & Budget Verification

## Goal

Provide a reproducible, zero-new-crate performance benchmark example (`perf_budget`) measuring SecondBrain's core cold-start, search latency (keyword, hybrid, smart), and RSS memory against the v0.0.1 budgets on a 10,000-item SQLite database, record exact measured numbers in `docs/performance-report.md`, and add a fast 1,000-item smoke integration test.

## Checklist Mapping

- `ROADMAP.md` row **9**: Performance budget benchmarks (`CARD-09`).

## Performance Budgets

| Metric | Budget | Scope Measured in CARD-09 |
| --- | --- | --- |
| Cold start | `< 400 ms` | `AppPaths::resolve` + `Store::open` on a populated 10,000-item SQLite DB |
| Search latency (10k items) | `< 50 ms` | `keyword_search`, `hybrid_search` (FTS5 + 64-dim cosine + RRF), and `smart_search` (structured-first + relative date) — p50 / p95 / max |
| Idle memory (RSS) | `< 150 MB` | Linux `VmRSS` from `/proc/self/status` after opening the 10k-item store and running queries (reports `N/A` on non-Linux) |
| Capture window open | `< 100 ms` | Core backend readiness measured here; GUI window-show latency documented honestly as pending/measured in CARD-10/CARD-11 (depends on display server) |

## Concrete Behavior & API/Schema Contract

### 1. Benchmark Example (`crates/secondbrain-core/examples/perf_budget.rs`)

- Runs with `cargo run --release -p secondbrain-core --example perf_budget`.
- Zero new crates (uses only `std`, `chrono`, and `secondbrain-core`).
- Steps:
  1. Create a unique temporary directory under `std::env::temp_dir()` (cleaned up before exit).
  2. Open a fresh `Store` and seed **10,000 realistic items** inside a single SQLite transaction for fast setup:
     - 5 synced categories.
     - 10,000 items with varied titles, bodies, and optional URLs.
     - At least 200 structured `booking_fields` rows across routes/dates (including Delhi March bookings).
     - Extracted/item chunks and 64-dim `f32` embedding vectors stored in `embeddings` (e.g., 1,000 or 10,000 vectors — clearly print exact vector count in the report!).
  3. Drop the `Store` handle.
  4. Time cold start: `AppPaths::resolve(Some(&temp_dir))` + `Store::open(&paths)` on the populated 10,000-item DB.
  5. Run 5 warmup iterations, then **20 timed iterations** each for:
     - `keyword_search` (e.g., `"train ticket delhi january"`)
     - `hybrid_search` (FTS5 + 64-dim query vector + RRF)
     - `smart_search` (e.g., `"delhi march"` with injected `today: NaiveDate`)
  6. Compute `p50`, `p95`, and `max` latencies in milliseconds.
  7. Read `VmRSS` (in kB -> MB) from `/proc/self/status` on Linux (`N/A` on non-Linux).
  8. Print a clean markdown table comparing each metric against its budget with `PASS` / `FAIL` status, and clean up the temp directory.

### 2. Measured Report (`docs/performance-report.md`)

- Generated/updated by running `cargo run --release -p secondbrain-core --example perf_budget`.
- Records:
  - Hardware/OS/toolchain metadata (`rustc --version`, CPU core count, OS).
  - Dataset shape (10,000 items, exact booking count, exact chunk/embedding count and dimension).
  - Exact measured cold start, `p50`/`p95`/`max` for all three search modes, and RSS.
  - Honest note that GUI capture-window show latency is measured/tracked in CARD-10/CARD-11 depending on display server availability.

### 3. Smoke Integration Test (`crates/secondbrain-core/tests/perf_smoke_integration.rs`)

- Runs cleanly in normal `cargo test --workspace` with **1,000 items** (fast CI execution, temp dir cleaned up):
  - Populates 1,000 items + bookings + chunks + 64-dim embeddings in one transaction.
  - Re-opens DB and asserts `keyword_search`, `hybrid_search`, and `smart_search` return expected non-empty hits with reasonable generous bounds (so debug builds on busy VMs never flake).

## Edge Cases

1. If any release benchmark exceeds its budget, report the exact failing number honestly in `docs/performance-report.md` and optimize only if genuinely needed (no faked numbers or weakened budgets).
2. Always clean up the temporary 10,000-item DB directory on exit.
3. Non-Linux hosts must compile cleanly and print `N/A` for `VmRSS`.
4. Smoke test uses generous debug-mode bounds so CI never flakes while still verifying correctness at 1,000 items.

## Non-Goals

- No new crates added to `Cargo.toml` or `DEPENDENCIES.md` (no `criterion` needed).
- No native vector extension or speculative premature optimization unless a real budget fails.
- No GUI display-server automation in CARD-09 (handled honestly in CARD-10/CARD-11).

## Exact Automated Tests & Verification Commands

- `cargo run --release -p secondbrain-core --example perf_budget`
- `cargo test --workspace` (includes `perf_smoke_integration.rs` + all 66 existing tests)
- `cargo clippy --workspace --all-targets -- -D warnings`

## Definition of Done

- [ ] `crates/secondbrain-core/examples/perf_budget.rs` builds and runs cleanly in `--release` mode against 10,000 real items.
- [ ] `docs/performance-report.md` contains the exact measured output from this VM and honest note on GUI window-open latency.
- [ ] `crates/secondbrain-core/tests/perf_smoke_integration.rs` passes in `cargo test --workspace`.
- [ ] Zero new crates added.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes cleanly.
- [ ] Zero forbidden app names, zero placeholders/`todo!()`/`unimplemented!()`, English only.
- [ ] Single conventional commit on `main`.
