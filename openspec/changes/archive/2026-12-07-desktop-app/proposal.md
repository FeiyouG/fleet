# Proposal

## Why

The TUI is the only way to see and drive fleet, and it cannot show an agent's plan or an MR
without sending you to a browser. A desktop app lets you click through tasks, read and approve
plans, read MRs and type into an agent in one window, on macOS first and portable later. The
same work also makes the server cheaper to read: today every client downloads the whole
snapshot (365 KB measured, every agent copied up to four times) on every change.

## What Changes

- **BREAKING (server API):** the server serves the snapshot as REST lists, one per kind of
  thing (`meta`, `agents`, `panes`, `worktrees`, `reviews`, `machines`, `tasks`), each row once
  with keys pointing at the others, each with an ETag (`304` when unchanged) and gzip.
  `GET /v1/fleet` and the `snapshot` event are removed; `/v1/events` sends `changed` with the
  lists whose ETag changed. The TUI and the read commands read the lists and join them back,
  so what they show is unchanged. The workspace version becomes 0.3.0, so an older client and
  a newer server never meet silently.
- New `GET /v1/reviews/{key}`: one MR/PR in detail (description, CI jobs, threads with their
  comments, changed files with capped diffs), from the forge through the same `glab`/`gh`
  login fleet already uses, cached in memory (`server.review_detail_cache`, 50).
- Tasks carry `created_at`.
- The TUI and the app organise every view the same way: group by project, status, machine or
  nothing; sort by status, updated, created or name; filter to one status; pin and reorder
  projects; folded sections are remembered. The settings live in `<data dir>/views.json`,
  shared by both. TUI keys: `S` sort, `Space v` view menu.
- New desktop app (`apps/desktop`, Tauri 2 + React): the TUI's four views, a detail panel with
  Overview, the agent's live plan, the MR drawn natively, and a terminal attached to the
  agent's tmux pane; the TUI's actions; a command palette; macOS notifications. Changes run in
  the app through the same functions the TUI calls; the server stays the only backend and gets
  no write API.

## Capabilities

### New Capabilities
- `desktop`: the desktop app: connecting, views, detail panel, plan, MR, terminal, actions,
  notifications.
- `views`: organising views (group, sort, status filter, project order and pins, folds),
  shared by every frontend through `views.json`.

### Modified Capabilities
- `server`: the HTTP API serves lists with ETags, gzip and `changed` events instead of one
  snapshot, plus MR details; clients read the lists.

## Impact

- `crates/fleet-core`: new `lists` and `views` modules, `server` routes and client,
  `ReviewAdapter::detail` for GitLab and GitHub, `TaskBrief.created_at`, config
  `server.review_detail_cache`. New dependency `tower-http` (gzip); `reqwest` gains `gzip`.
- `crates/fleet` (TUI): reads lists, group/sort/status/pins, `Space v` menu.
- `apps/desktop`: new (Node 22+, pnpm, Rust). Not in the workspace's `default-members`, so
  `cargo test` and `cargo clippy` for the CLI do not build it.
- Scripts that called `GET /v1/fleet` must call the lists (or `fleet status --json`).
