# Proposal: client-owned views, a write API, and reliable agent starts

## Why

- **One client's filter changes every client.** Group, sort, status filter and folded
  sections live in one shared file, `<data dir>/views.json`, that the TUI and the desktop app
  both write (`crates/fleet-core/src/views.rs:1-4`, `openspec/specs/views/spec.md` "Shared
  view settings"). Filtering by status in the app re-filters the TUI. A view is the client's
  own business, like the query string in a browser; it is not fleet's state.
- **The server is read-only.** Every write from the desktop app runs fleet-core in the app's
  own process (`apps/desktop/src-tauri/src/actions.rs`), and the TypeScript types are copied by
  hand from Rust (`apps/desktop/src/api/types.ts:1`). A web or phone client, or fleet as a
  hosted service, would have to re-implement every action. The lists cannot be filtered by
  the server either, so every client downloads and filters everything itself.
- **The TUI cannot scope by task or cycle the status filter.** `]p` and `]m` cycle the
  project and machine; status is only in the `Space v` submenu, and there is no task scope or
  a picker.
- **opencode sometimes never starts.** `fleet restart` reuses the agent's recorded `--port`
  (`crates/fleet-core/src/cmd/task.rs:729`) with no check. When a stale opencode still holds
  the port, the new opencode 1.18 hangs without drawing its TUI. Restart also relaunches
  without waiting for the old process to exit, and `free_port` binds port 0 and lets it go,
  so the port can be taken before opencode binds it.
- **Renaming a task can send it into another task's checkout.** Rename never checks the
  target folder (`crates/fleet-core/src/cmd/rename.rs:136-163`). When the target is an old
  symlink, `git worktree move` follows it, so the workspace moves into the other task's
  worktree and the registry records the symlink. A failed move leaves the branch renamed
  but not the task. Renaming twice leaves symlink chains. Pending renames
  (`apply_pending`) are never applied.

## What Changes

- **Views belong to the client.** Group, sort, status filter, folds, scopes and the text
  filter are kept by each client and never written to fleet's data. A client may remember
  them locally: the TUI in `<state dir>/tui.json`, the desktop app in its web storage.
  `views.json` is read once to seed both, then never written again.
- **Project pins and order are fleet state.** They describe the user's projects, not one
  screen, so they move into the registry and are served as `GET /v1/projects` and changed
  only with `PATCH /v1/projects/{name}`. Every client sees them.
- **The server filters lists.** `GET /v1/{tasks,agents,…}` accept `project`, `status`,
  `machine`, `task` and `q` query parameters, each with its own ETag. The server stays
  stateless per request.
- **Writes over HTTP.** The server gains write routes for every action the desktop app does
  in-process today: create, edit and rename tasks, add agents and terminals, send, stop,
  restart, change model, push, pull, close and gc (as a plan, then apply), and machine
  actions. Errors are `application/problem+json`. A create with an `Idempotency-Key` is done
  at most once. The TUI and the handlers call the same fleet-core functions.
- **One contract.** An OpenAPI 3.1 document is generated from the Rust types and served at
  `GET /v1/openapi.json`; the desktop app's TypeScript types are generated from it, and a test
  fails when the committed copy is stale.
- **The desktop app uses the server for writes** and keeps only the terminal (PTY) and
  windowing in its own process.
- **TUI filtering.** `]s`/`[s` cycle the status filter, `]t`/`[t` scope to one task, `Space f`
  (outside Reviews) opens a filter picker for project, task, machine and status, and the
  header always shows every active scope.
- **Agent ports.** On start and restart fleet checks the agent's port. A stale process of
  that agent on it is stopped; a port held by anything else is replaced by a fresh one, which
  is recorded. Restart waits for the old run to exit first.
- **Safe rename.** Rename refuses a target that exists, except an old symlink of the same
  task; records canonical paths; points every old symlink straight at the real folder; rolls
  the branch back when a move fails; and applies pending renames when the machine is
  reachable again.

## Capabilities

- Modified: `views` (client-owned settings, project order in fleet state, TUI keys), `server`
  (filters, write routes, OpenAPI), `desktop` (writes through the server).
- Added to: `agents` (ports), `tasks` (safe rename).

## Impact

- `crates/fleet-core`: `views.rs`, `registry.rs` (projects table), `server/*` (write routes,
  filters, OpenAPI), `cmd/task.rs`, `cmd/rename.rs`, `cmd/mod.rs`.
- `crates/fleet`: TUI view state, keys, picker, header.
- `apps/desktop`: generated types, writes through HTTP, local view storage.
- No change to the registry for existing tasks; `views.json` is left in place for older
  binaries.
