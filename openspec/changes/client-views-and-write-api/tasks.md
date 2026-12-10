## 1. Agent ports

- [x] 1.1 `port_holder(port)` and `owned_by_agent` (cwd = workspace, harness in command line), local and through a machine
- [x] 1.2 Start and restart check the recorded port: free → use; owned → stop it; other → fresh port, `set_agent_port`
- [x] 1.3 Restart waits for the previous run to exit (5 s) before launching
- [x] 1.4 Tests: port free, held by own process, held by another process

## 2. Safe rename

- [x] 2.1 Check targets before any change; accept and remove only the task's own old symlinks
- [x] 2.2 Canonical paths; re-point every old symlink at the new folder
- [x] 2.3 Undo done steps when a later one fails
- [x] 2.4 Call `apply_pending` when a machine is reached; a second rename replaces a pending target
- [x] 2.5 Tests: rename twice, rename back, target is another task's old symlink, failure rollback; e2e rename twice

## 3. Client-owned views

- [x] 3.1 Registry `projects` table, import from `views.json`, `projects` list and ETag
- [x] 3.2 TUI: per-process view state saved in `<state dir>/tui.json`, seeded from `views.json`; no writes to `views.json`
- [x] 3.3 Desktop: view prefs in localStorage, seeded once; pins and order through the projects resource
- [x] 3.4 README "Organising views" updated

## 4. TUI filtering

- [x] 4.1 `]s`/`[s` status cycle, `]t`/`[t` task scope (tasks, agents, terminals, machines tabs)
- [x] 4.2 Filter picker on `Space v f`
- [x] 4.3 Header shows every active filter and scope with its key
- [x] 4.4 README key table updated

## 5. Server API

- [x] 5.1 List filters with per-query ETags and 400 on bad values
- [x] 5.2 Write routes, problem+json errors, plans with ids, idempotency keys
- [x] 5.3 OpenAPI document (`utoipa`), served and committed, staleness test
- [x] 5.4 Desktop: generated types; writes through the server; Tauri write commands removed
- [x] 5.5 README API section

## 5b. Follow-ups after merge

- [x] 5b.1 A pending step that failed 3 times stops retrying and shows its error until a new rename

## 6. After merge

- [ ] 6.1 Archive this change into `openspec/specs/` (views, server, desktop; agents and tasks with `task-hierarchy`)
