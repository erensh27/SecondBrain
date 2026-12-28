# SecondBrain Performance Report (v0.0.1)

Measured directly on this host using:

```bash
cargo run --release -p secondbrain-core --example perf_budget
```

## Environment

- **Date:** 2026-12-28
- **OS:** Linux `6.18.65`
- **CPU cores:** 4
- **Toolchain:** `rustc 1.100.0 (0ef1bc386 2026-11-09)`
- **Profile:** `--release` (optimized)

## Dataset Shape

- **Items:** `10,000`
- **Structured `booking_fields` rows:** `250`
- **Chunks:** `10,000`
- **Embeddings:** `10,000` vectors (`64`-dim `f32`, stored as little-endian BLOBs)
- **Seed time:** `619.4 ms`
- **Iterations:** `5` warmup, `20` timed iterations per query mode

## Measured Results

| Metric | Budget | Measured | Status |
| --- | --- | --- | --- |
| Cold start (`AppPaths::resolve` + `Store::open`) | `< 400 ms` | `0.56 ms` | PASS |
| `keyword_search` (p50 / p95 / max) | `p95 < 50 ms` | `1.17 / 1.28 / 1.51 ms` | PASS |
| `hybrid_search` (p50 / p95 / max) | `p95 < 50 ms` | `22.81 / 24.79 / 26.36 ms` | PASS |
| `smart_search` (p50 / p95 / max) | `p95 < 50 ms` | `18.72 / 20.51 / 21.12 ms` | PASS |
| Idle RSS (`VmRSS`) | `< 150 MB` | `14.03 MB` | PASS |

## Pending GUI Metric

- **Capture window open (`< 100 ms`):** Core backend cold-start readiness is `0.56 ms`. Actual native GUI window-show latency depends on the desktop shell and display server and will be measured/tracked honestly in CARD-10/CARD-11.
