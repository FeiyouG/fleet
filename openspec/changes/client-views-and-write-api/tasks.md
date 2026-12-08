## 1. Agent ports

- [ ] 1.1 `port_holder(port)` and `owned_by_agent` (cwd = workspace, harness in command line), local and through a machine
- [ ] 1.2 Start and restart check the recorded port: free → use; owned → stop it; other → fresh port, `set_agent_port`
- [ ] 1.3 Restart waits for the previous run to exit (5 s) before launching
- [ ] 1.4 Tests: port free, held by own process, held by another process

## 2. Safe rename

- [ ] 2.1 Check targets before any change; accept and remove only the task's own old symlinks
- [ ] 2.2 Canonical paths; re-point every old symlink at the new folder
- [ ] 2.3 Undo done steps when a later one fails
- [ ] 2.4 Call `apply_pending` when a machine is reached; a second rename replaces a pending target
- [ ] 2.5 Tests: rename twice, rename back, target is another task's old symlink, failure rollback; e2e rename twice

## 3. Client-owned views

- [ ] 3.1 Registry `projects` table, import from `views.json`, `projects` list and ETag
- [ ] 3.2 TUI: per-process view state saved in `<state dir>/tui.json`, seeded from `views.json`; no writes to `views.json`
- [ ] 3.3 Desktop: view prefs in localStorage, seeded once; pins and order through the projects resource
- [ ] 3.4 README "Organising views" updated

## 4. TUI filtering

- [ ] 4.1 `]s`/`[s` status cycle, `]t`/`[t` task scope (tasks, agents, terminals, machines tabs)
- [ ] 4.2 Filter picker on `Space f` (outside Reviews)
- [ ] 4.3 Header shows every active filter and scope with its key
- [ ] 4.4 README key table updated

## 5. Server API

- [ ] 5.1 List filters with per-query ETags and 400 on bad values
- [ ] 5.2 Write routes, problem+json errors, plans with ids, idempotency keys
- [ ] 5.3 OpenAPI document (`utoipa`), served and committed, staleness test
- [ ] 5.4 Desktop: generated types; writes through the server; Tauri write commands removed
- [ ] 5.5 README API section; server spec archived with this change
