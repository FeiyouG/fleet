# Proposal

## Why

The first desktop app worked but was hard to use and hard to read. The window could not be
dragged by its header, most text was 11 to 12.5 px, it had no visual identity of its own, and
the MR screen printed review-bot comments as raw HTML, so almost every real thread looked
broken (CodeRabbit writes `<details>`, `<img>` and `<!-- -->` notes).

## What Changes

- MR descriptions and comments render their HTML, through an allow-list (`rehype-raw` +
  `rehype-sanitize`, GitHub's schema plus `<picture>`/`<source>`). Scripts, event handlers,
  `javascript:` links, iframes and inline styles are removed. A content security policy is
  turned on as a second lock.
- The header drags the window (`data-tauri-drag-region="deep"` and the
  `core:window:allow-start-dragging` permission); a double-click zooms it.
- ⌘+ / ⌘− / ⌘0 scale the whole window and the level is remembered.
- A design system of its own ("Flight deck"), dark and light following macOS: graphite
  surfaces, cool off-white text, one filled button per screen, amber reserved for "needs you",
  Geist and Geist Mono bundled with the app, sentence-case labels, a 15 px base and nothing
  under 12 px. A telemetry strip along the bottom shows counts per state and the server link.
  New mark and app icon. Every screen restyled; no behaviour change to views, actions or keys.
  `apps/desktop/BRAND.md` is the guide.
- The New task dialog leads with the prompt; name, mode and model fold away.
- `scripts/desktop-demo.sh` adds a review-bot HTML comment, so previews show this case.

## Impact

`apps/desktop` only (React, Tauri config and capability, icons) and the demo script. No server,
CLI or TUI change.
