# Design

## Context

See proposal.md (Why). Before this change the server served one `Fleet` document; the TUI was
a client for reads and did every write in its own process through `fleet-core`
(`server/mod.rs`: "Writes stay in the clients").

## Goals / Non-Goals

Goals: one app that does what the TUI does, in a window, with plans and MRs inside it and no
second login; one way to organise views for every frontend; cheaper reads for every client.

Non-goals: writes over HTTP (a browser or phone making changes), a signed and notarised
release, a Windows check, a diff viewer for local changes, merge/approve buttons on MRs.

## Decisions

### D1. Tauri 2 + React, not Electron or SwiftUI
The app's native side is Rust, so it links `fleet-core` and calls the same functions as the
TUI. Electron would need a Node copy of that logic or to shell out to the CLI; SwiftUI is not
portable. The screens are React (Vite, TypeScript, Tailwind, Radix primitives, cmdk, xterm.js,
TanStack Query), so they also run in a browser. Trade-off: the system webview (WebKit on
macOS) can render slightly differently per OS; this UI uses plain layout.

### D2. No new backend, no write API
The server stays the only backend and serves only reads. The app shell does what the TUI
process does: it calls `fleet-core` for start, send, stop, rename, close, gc, push, pull and
machine verbs, on a fresh in-process snapshot, then asks the server to refresh. A write API
(`POST /v1/actions`) would let a browser make changes; it is left for later and the TUI would
use it too.

### D3. REST lists with ETags instead of one snapshot (measured)
Measured on a real fleet: `/v1/fleet` was 365 KB raw / 54 KB gzipped (263 reviews: 178 KB;
overview 79 KB; worktrees 70 KB; panes 61 KB), with every agent in up to four places. Lists
hold each row once and point by key: `agent:<machine>:<pid>`, `pane:<machine>:<target>`,
`wt:<machine>:<path>`, `<source>!<id>`, `<profile>:<id>`, the task slug (`machine` is `local`
for this computer). The field is `key` because review and machine rows already have an `id`.
A merged review found only to decide a worktree's gc travels inside that worktree
(`merged_reviews`) instead of the open-review list. One `split(Fleet)` builds the lists and
one `assemble(Lists)` joins them back, tested to be exact inverses, so the TUI keeps its
`Fleet`-based tabs. The server serialises and hashes each list once per tick and keeps only
the newest copy; the `changed` event names what moved, so a client refetches only that.
Protobuf was rejected: code generation in two languages for little gain on a local
connection. gzip comes from `tower-http`, which skips `text/event-stream`.

### D4. MR details through the adapter interface
`ReviewAdapter::detail(id)` returns a forge-neutral `ReviewDetail`, implemented with `glab api`
(MR, discussions, diffs, pipeline jobs) and `gh` (GraphQL body, threads, checks; REST files).
Each file's diff is cut at 2,000 lines (`truncated`); the forge page is a click away. Cached
per key for `defaults.review_ttl_secs`, at most `server.review_detail_cache` entries.
Embedding the forge page instead was rejected: GitHub and GitLab refuse iframes, and a
separate webview would ask for a login again.

### D5. Plans in an iframe, terminal on a PTY
A Plannotator page is served by the agent on localhost and sends no frame-blocking header, so
the app shows it live in an iframe (annotate and approve in place). A cloud plan
(`remote:<port>`) is resolved to its private link first. The Terminal tab runs
`tmux attach -t =<session>: ; select-window -t <target> ; select-pane -t <target>` in a PTY;
closing it detaches. A cloud task attaches through `fleet agent attach <name>`.

### D6. One file for view settings
`<data dir>/views.json` holds group, sort, status filter and folded sections per view plus
project order and pins, read and written by the TUI and the app (atomic rename; last write
wins). Defaults equal the TUI before this change. `S` keeps cycling sort; organising moves to
a `Space v` submenu (`Space o` was taken by "open review" on worktree rows).

### D7. Connecting from a different binary
The CLI trusts only a server of its exact build. The app is a different binary, so it checks
the version, as an explicit `--server` does, and offers to restart the server on a mismatch.
Started from Finder, it takes the login shell's PATH so `fleet`, `tmux`, `git`, `gh` and
`glab` are found, and starts `fleet server start` when none runs.

## Risks / Trade-offs

- [Two joins: Rust and TypeScript] → both are covered by tests on the same shapes; the Rust
  one is exact by a round-trip test.
- [A browser can read but not change] → accepted (D2); the preview proxy is dev-only.
- [The app is not signed] → run it from `pnpm tauri dev` or a local build; signing needs the
  owner's Apple Developer ID.

## Migration Plan

Server and clients ship in one binary; a client only trusts a server of the same build, and
the version bump to 0.3.0 makes a remote `--server` of another version fail with a clear
message. Rollback is reinstalling the previous fleet and restarting its server.
