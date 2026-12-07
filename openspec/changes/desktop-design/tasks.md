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

## 4. Review fixes

- [x] 4.1 Status bar on Machines filters Agents (`updatePrefs` takes the target view)
- [x] 4.2 Task header: the task's state when it says more than the agent's, CI glyph and target branch on the MR chip
- [x] 4.3 Review aside: each worktree shows its own agents; agents without a worktree still show
- [x] 4.4 Section titles: statuses in sentence case, machine and project names untouched
- [x] 4.5 Palette: "Clean up finished work" still found by "gc"
- [x] 4.6 Amber only for "needs you"; nothing under 12 px
