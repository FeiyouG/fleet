## 1. Forge text

- [x] 1.1 `Markdown` component: `rehype-raw` + `rehype-sanitize` (GitHub schema plus picture/source, image sizing); links open in the browser
- [x] 1.2 Tests with a trimmed real CodeRabbit comment and script/handler/`javascript:` cases (`Markdown.test.tsx`)
- [x] 1.3 Content security policy in `tauri.conf.json`
- [x] 1.4 `desktop-demo.sh`: one review-bot HTML comment

## 2. Window

- [x] 2.1 Header drag region (`deep`) and `core:window:allow-start-dragging`
- [x] 2.2 ⌘+ / ⌘− / ⌘0 zoom, remembered (`lib/zoom.ts`, `core:webview:allow-set-webview-zoom`)

## 3. Design

- [x] 3.1 Tokens (light and dark) and fonts in `index.css`; tones map to them (`lib/status.ts`)
- [x] 3.2 Every screen restyled; telemetry status bar; New task dialog leads with the prompt
- [x] 3.3 Mark, empty states, app icon from `icons/icon.svg`
- [x] 3.4 `apps/desktop/BRAND.md`, README, screenshots
