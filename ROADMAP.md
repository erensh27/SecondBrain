# SecondBrain v0.0.1 Roadmap

Orchestrator ledger for the build loop. One card in flight at a time.

## Checklist Status

| # | Checklist Item | Card | State | Commit | Notes |
|---|---|---|---|---|---|
| 0 | Workspace scaffold & architecture | CARD-01 | ACCEPTED | `43d8679` | Cargo workspace + `secondbrain-core` + `DEPENDENCIES.md` |
| 2 | Local store & schema migrations | CARD-02 | ACCEPTED | `8d1e614` | SQLite WAL, migrations, content-addressed attachments |
| 3, 8 | Categories, config & local model client | CARD-03 | ACCEPTED | `e6b6e81` | `categories.yaml`, OpenAI-compatible client, corrections, reclassify |
| 4 (extract), 5 | Attachments, text extraction & OCR | CARD-04 | ACCEPTED | `14aa00e` | Any file accepted, PDF text, OCR, chunking, thumbnails |
| 4 (search) | Hybrid search (FTS5 + vector + RRF) | CARD-05 | ACCEPTED | `e11a210` | FTS5 + embeddings + RRF + why-matched snippets |
| 4b | Structured booking & receipt fields | CARD-06 | ACCEPTED | `3629c1d` | Extract fields, structured-first query, relative dates, fallback |
| 6 | Reminders & scheduling engine | CARD-07 | ACCEPTED | `363e294` | Due date/time, snooze, due-soon, firing state |
| 10 | Data safety: export & import round-trip | CARD-08 | ACCEPTED | `f1eab49` | JSON + attachments folder export/import, delete guard |
| 9 | Performance budget benchmarks | CARD-09 | ACCEPTED | `6abb892` | 10k items, cold start, search latency, memory report |
| 1, 5, 6, 7, 8 | Native desktop shell & UI | CARD-10 | ACCEPTED | this branch | Capture overlay, main window, `Ctrl+K`, list, detail pane, inline attachment previews, category corrections, reminders, settings, single-instance lock |
| Done | E2E verification, release notes & tag | CARD-11 | ACCEPTED | `755cf74` | Clean-DB full flow, CHANGELOG/release notes |

## Non-Negotiable Rules

1. Rust only for product code.
2. Never name any other note, bookmark, or second-brain app/product.
3. Permissively licensed crates only, tracked in `DEPENDENCIES.md`.
4. English only.
5. Nothing fake — no placeholders, dead buttons, or "coming soon".
6. Conventional commits, green build and tests before every commit, no WIP on `main`.
