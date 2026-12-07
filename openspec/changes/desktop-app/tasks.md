## 1. Server lists and review detail

- [x] 1.1 `lists` module: `split` and `assemble`, keys, `merged_reviews`; round-trip tests in `join.rs` (`cargo test -p fleet-core lists_roundtrip`, `merged_reviews_with_the_same_number_stay_per_worktree`)
- [x] 1.2 Server: list routes with ETag and 304, gzip (`tower-http`), `changed` event, `/v1/fleet` removed; route test in `tests/server.rs`
- [x] 1.3 `ReviewAdapter::detail` for GitLab and GitHub with fixtures (`parses_detail` tests), `GET /v1/reviews/{key}`, `DetailCache` (bounded, expiring; unit test), config `server.review_detail_cache`
- [x] 1.4 `TaskBrief.created_at`; workspace version 0.3.0

## 2. Clients on the lists

- [x] 2.1 `Client::fleet` / `fleet_with` fetch lists with ETags and assemble; TUI follows `changed`; `scripts/e2e-server.sh` passes
- [x] 2.2 SSE parser reads `changed` (unit test)

## 3. Organising views

- [x] 3.1 `views` module (`views.json`, atomic save, defaults, tolerant load; unit tests)
- [x] 3.2 TUI: sort modes, group modes, status filter, pins and order, remembered folds, header line; `group_items` unit test
- [x] 3.3 TUI keys: `Space v` submenu and actions in `config/default/keys`; keymap test

## 4. Desktop app

- [x] 4.1 Tauri shell: connect (discovery, version check, start server, PATH), list and review fetches, events to the window
- [x] 4.2 Actions through `fleet-core` (start, review, send, stop, rename, close plan and apply, gc, push, pull, focus, machine verbs, plan URL, views)
- [x] 4.3 Terminal on a PTY (`tmux attach` argv test)
- [x] 4.4 React screens: views, organise controls (`organise.test.ts`), task detail with plan, MR and terminal, dialogs, palette, notifications (`notify.test.ts`)
- [x] 4.5 `scripts/desktop-demo.sh` and a browser preview through the dev proxy; screenshots in `apps/desktop/docs`

## 5. Docs and checks

- [x] 5.1 README: Desktop app section, server routes, TUI organise keys
- [x] 5.2 `cargo fmt && cargo test`, clippy with no new warnings, `pnpm typecheck test build`, `openspec validate --all --strict`
