# SecondBrain

A local-first place to put a thought and find it again. Notes, links and files
stay in one SQLite database on your machine. Nothing leaves the computer unless
you point the app at a model server you run yourself, and the app works without
one.

v0.0.1 ships as a native desktop window. The window is a thin shell over
`crates/secondbrain-core`, which owns the store, the full-text index, the
classifier client, the reminder rows and the backup format.

## What it looks like

| | |
|---|---|
| ![Main window](docs/screenshots/main-window.png) | ![Capture overlay](docs/screenshots/capture.png) |
| The library, with the detail pane and an inline attachment preview | Capture: Enter saves, Shift+Enter makes a new line, Esc closes |
| ![Search](docs/screenshots/search.png) | ![Item detail](docs/screenshots/item-detail.png) |
| Full-text search with a matching snippet | An item with its category, reminder and stored file |

These are screenshots of the v0.0.1 build running on a clean database with the
model endpoint left empty, so every item in them was filed by the rules
classifier. That is the offline path, and the app says so on each item.

## What it does

- **Capture in one keystroke.** `Ctrl+N` (or the Capture button) opens the capture
  overlay. Write, drop a file path in, set a due time, save. `Ctrl+Enter` saves,
  `Esc` cancels.
- **File it automatically.** Each note gets a category, a confidence and a plain
  line saying what decided it. A configured OpenAI-compatible endpoint is asked
  first; if there is none, or it does not answer, a deterministic keyword and
  bigram scorer over `categories.yaml` decides instead, and the UI says
  `rules + keywords (no model endpoint)` rather than pretending a model was
  involved. Picking a category by hand overrides both and teaches the scorer.
- **Find it again.** FTS5 full-text search with snippets, plus the hybrid
  keyword + embedding search the core exposes.
- **Keep the file.** Any file type is accepted and copied into the store under
  its SHA-256. Images are drawn inline, text is shown, PDFs show their text layer
  or say they have none.
- **Remember it.** A due time on a note puts it in the due bar; snooze and
  dismiss from there.
- **Back up.** The core's JSON + attachments export and import round-trip.
- **One window per library.** A second launch says the app is already running
  and exits instead of opening a second window on the same database.

## What v0.0.1 does not do

- No OCR in the window. The core can call `tesseract`; the shell does not wire it
  up, and a scanned PDF therefore shows "no text layer" rather than pretending.
- No semantic search UI. The core has embeddings and RRF fusion; the window uses
  keyword search only.
- No structured booking fields in the window. Extraction and `smart_search`
  exist in the core and are exercised by its tests, not by the shell.
- No global capture hotkey and no tray icon. Those were part of an earlier
  webview shell and are gone with it; the window has to be focused to capture.
- No import/export buttons. The core API is there and tested; the window does not
  expose it yet.

## Build and run

```sh
cargo build --release
./target/release/secondbrain
```

Data lives under the platform data directory (`~/.local/share/secondbrain` on
Linux, `~/Library/Application Support/secondbrain` on macOS). Set
`SECONDBRAIN_DATA_DIR` to use a different directory.

If the library cannot be opened the app prints why and exits with status 2. It
never runs with a placeholder library, because a window that accepts notes it
cannot save is worse than no window.

## Classification, honestly

Two paths, in this order:

1. `model` - an OpenAI-compatible endpoint from settings. The client asks it for
   a category and a confidence.
2. `rules` - the deterministic fallback: weighted keyword and bigram scoring over
   the category names, descriptions and examples in `categories.yaml`, plus
   whatever hand corrections have taught it. Same input, same answer, no network.

The item records the confidence. The core does not store which path decided it,
so the per-item line is derived: a confidence of exactly 1.0 is a hand
correction ("you"), otherwise the label follows whether an endpoint is
configured now. Settings shows which path is live.

## Layout

```
crates/core   store, migrations, search, model client, extract, reminders, transfer
crates/app    the window: app state, drawing, and the adapter over the core
docs/         cards, decisions, performance report, release notes
```

`crates/app/src/library.rs` is the only place that joins the core's shapes into
what the window draws: it maps a category id to a name, attaches the reminder
that belongs to an item, and lists the attachments. Every write goes through the
core's own API. No SQL is written in the shell.

## Tests

```sh
cargo test --workspace
```

## Licence

MIT OR Apache-2.0.
