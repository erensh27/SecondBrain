# SecondBrain v0.0.2

SecondBrain `v0.0.2` delivers a major desktop UI/UX polish and ships **direct-download Linux (x64) packages** (Windows and macOS builds are deferred for now).

## Downloads

| Platform | Package | Notes |
| --- | --- | --- |
| **Linux (x64)** | `SecondBrain_0.0.2_amd64.deb` | Debian / Ubuntu 24.04+ package (`10.5 MiB`) |
| **Linux (x64)** | `SecondBrain_0.0.2_amd64.AppImage` | Portable single-file app (`84.7 MiB`; `chmod +x` and run) |
| **Checksums** | `SHA256SUMS.txt` | Verify integrity with `sha256sum -c SHA256SUMS.txt` |

> **Linux notes**
> - Install the `.deb` with `sudo apt install ./SecondBrain_0.0.2_amd64.deb`.
> - For the `.AppImage`, run `chmod +x SecondBrain_0.0.2_amd64.AppImage && ./SecondBrain_0.0.2_amd64.AppImage` (or pass `--appimage-extract-and-run` if FUSE is unavailable).
> - Optional OCR for scanned images uses local `tesseract-ocr` and `tesseract-ocr-eng` on `PATH`.
> - Windows and macOS builds are not included in `v0.0.2`.

## What's New in v0.0.2

### Smooth UI/UX Overhaul
- **Zero-flicker persistent shell** — Search, Command Palette, Capture, and Detail edits no longer re-mount the DOM or lose focus/cursor state.
- **Instant search-as-you-type** — Debounced search with styled `<mark>` highlights and source badges (`booking`, `hybrid`, `closest`).
- **In-app Capture modal (`Ctrl+N`) & standalone global Capture (`Ctrl+Shift+Space`)** — Live zero-network category prediction chip as you type, quick reminder presets (`+30m`, `+2h`, `Tomorrow 9am`), and drag-and-drop file pills.
- **Grouped Command Palette (`Ctrl+K`)** — Actions, Categories, and Items with keyboard navigation (`↑`/`↓`, `Enter`, `Esc`).
- **Sticky "due now" reminder bar** — One-click `Snooze 10m` and `Done` right at the top when reminders fire.
- **Booking ticket strip** — Displays extracted `Origin → Destination`, booking type, travel date, and verification state with a collapsible editor.
- **Auto-previewed attachments & inline confirmations** — First image/text attachment opens immediately; humanized file sizes; 2-step inline delete confirmations replace modal browser dialogs.
- **Refined dark & light themes** — Calibrated contrast, custom theme-matched scrollbars, crisp 1.6px-stroke SVG icons, `120ms`/`180ms` transitions, and `prefers-reduced-motion` support.
- **Multi-resolution brand icon** — New PNG set (`32x32` through `512x512`).

### Packaging & IPC
- Deterministic zero-network local category scorer (`predict_category_local`) honoring saved `classification_preferences`, exposed via `preview_category` and applied automatically on capture when offline.
- `list_active_reminders` IPC command and optional `due_at` on `create_item_capture`.
- Live `"items-changed"` broadcasts across `update_item` and `delete_item`.
- Automated Linux-only GitHub Actions release workflow (`.github/workflows/release.yml`).
- OSS-ready `README.md` with UI/UX screenshot tour (`docs/screenshots/`).

## Core Performance Budget (10,000 items, release)

From [`docs/performance-report.md`](performance-report.md):

| Metric | Budget | Measured | Status |
| --- | :---: | :---: | :---: |
| Cold start (`AppPaths` + `Store::open`) | `< 400 ms` | `0.56 ms` | PASS |
| Keyword search (p50 / p95 / max) | `p95 < 50 ms` | `1.17 / 1.28 / 1.51 ms` | PASS |
| Hybrid search (FTS5 + vector + RRF) | `p95 < 50 ms` | `22.81 / 24.79 / 26.36 ms` | PASS |
| Smart search (booking + hybrid) | `p95 < 50 ms` | `18.72 / 20.51 / 21.12 ms` | PASS |
| Idle memory (`VmRSS`, Linux) | `< 150 MB` | `14.03 MB` | PASS |
| Capture window show latency | `< 100 ms` | Not measured in headless CI | Pending GUI session |

## Verification
- `npm --prefix ui run build` passed (`tsc --noEmit && vite build`).
- `cargo test --workspace` passed (`71 passed; 0 failed; 0 ignored`).
- `cargo clippy --workspace --all-targets -- -D warnings` passed with zero warnings.
- Linux `.deb` and `.AppImage` bundles built and checksummed cleanly.
