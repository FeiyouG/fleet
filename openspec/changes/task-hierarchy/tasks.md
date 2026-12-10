## 0. Before implementing

- [x] 0.1 Archive `desktop-app` and `add-remote-machines` (both implemented), and reconcile
  `openspec/specs/server` (it still documents `GET /v1/fleet`).
- [x] 0.2 Add MODIFIED or REMOVED deltas to this change for the archived requirements it
  supersedes: `tui-machines` "Tabs" and "Tree levels per tab" (Tasks first, Worktrees gone),
  "Columns"; `desktop` "Views like the TUI" and "Task detail with plan, MR and terminal";
  `machines` "tmux on every machine" (now `process-host`), "Unique agent names across
  machines" (now `tasks` "Task record") and "Machine lifecycle per profile" (per-task
  sandboxes shared by a task's workspaces); `views` "Organise a view" (Tasks instead of
  Worktrees).

Each phase is one PR that leaves `main` working: `cargo fmt && cargo test`, no new
`cargo clippy --all-targets` warnings, `scripts/e2e-close.sh` passes, and the README matches
what ships.

## 1. Model and process host (same commands, new records underneath)

- [x] 1.1 Registry tables `tasks`, `workspaces`, `agents`, `terminals`, `pending` with ids;
  `user_version` 4; stop a running 0.3 server, `VACUUM INTO fleet.db.bak-0.3`, one-transaction
  migration, old table renamed `task_v03`; tests: empty registry, open and closed rows, a
  remote row, a harness with no matching profile, running twice, name reuse after close.
- [x] 1.2 Old `fleet task`/`start`/`review start` write the new tables (one task, workspace,
  agent, terminal).
- [x] 1.3 `hosts` module: `ProcessHost` and the tmux adapter (local and through a machine):
  session per workspace with its stored name, windows `agent` and `term-N`, `status off`,
  `remain-on-exit` on `agent`, grouped viewer sessions, `capture`, `list` with exit status;
  `respawn` of exited processes, viewer sessions hidden and sized `latest`; legacy two-pane
  sessions read as `term-1` and `agent` (view zooms the pane, restart respawns it); every tmux call in `cmd/*`,
  `machines/remote.rs` and the TUI moved behind it; a CI check that `tmux` appears only in the
  adapter; `fleet machine doctor` unchanged.
- [x] 1.4 Config: `presets` with the `tasks` alias, reserved preset names (`edit`, `rename`,
  `reopen`, `gc`, `adopt`), `defaults.terminal` with the `left_pane` alias, `defaults.brief` and
  its review variant, `defaults.preset`; harness detection when `defaults.agent` is unset;
  `config/default/*` updated.
- [x] 1.4b Check that libgit2-based tools still open a clone with
  `extensions.worktreeConfig`; if not, switch D4 to a per-workspace push remote.
  (libgit2 1.8.1 through pygit2 opens the main clone and a `+` workspace, reads the
  workspace's `--worktree` config and its status: D4 stays. Older libgit2 was not tried.)
- [x] 1.5 Join runs to agent rows (host process tree, then path and harness, then
  conversation id or port); untracked tasks; status roll-up (D12); strip host fields from runs.

## 2. Verbs

- [x] 2.1 Addresses: parse and resolve with the per-verb rules; errors list candidates.
- [x] 2.2 `fleet new` (exact-preset rule, `-p`, `--context`), `fleet ls` (`--agents`,
  `--workspaces`, `--host`), `fleet show`, `-j`; `fleet attach` without an address stays the
  TUI; aliases with hints for every old command in the design's table.
- [x] 2.3 `fleet agent add` and `fleet term add` (`--mine`): `--no-track` worktrees with the
  same push/pull config in every workspace (first included), `+` branches for further ones,
  the pre-push hook chaining to the project's own; push-first (asked) for a workspace on
  another machine, refused when workspaces diverged; ahead/behind against the forge branch or
  "not pushed"; the brief and coworker notes (join, leave, push).
- [x] 2.4 `fleet stop`, `fleet restart`, `fleet model` with `LaunchSpec.resume` (opencode
  `--session`, claude `--resume`; codex once installable), "conversation gone" error,
  confirmation for a working agent. (codex `resume <id>` is untested: codex was not
  installed.)
- [x] 2.5 `fleet close` on every address: plan, the safe-commit rule that ignores workspaces
  in the same close, parked tasks, `fleet task reopen`; `fleet task rename` (branch only before
  push) and `pending` steps; `fleet task edit`, `gc`, `adopt`.
- [x] 2.6 `fleet diff`, `fleet pull [--from]` (asks before pushing the other workspace and
  when the target's agent works), `fleet push`.
- [x] 2.7 Review tasks: one open per MR; `reviewed_sha` per workspace; re-review moves every
  clean workspace and messages each agent from its own last reviewed commit; stopped agents
  get it on restart.
- [x] 2.8 Cloud: one sandbox per task tagged and found by task id, shared by its workspaces,
  destroyed with the last; names fixed and cut with a hash; publish `fleet.w.<workspace id>`
  (process states, last screen line, requested rename) via `FLEET_WORKSPACE`, still read
  `fleet.t.<slug>`; no command on a sandbox during refresh.
- [x] 2.9 Extend `scripts/e2e-close.sh`: two agents on one task on one machine (second on
  `+` branch), plain `git push`/`git pull` in both, force push refused, pull between them, a
  terminal surviving `fleet stop` of its agent, restart after a crash, model change, close
  refused for shared unpushed work then forced, squash-merged close, parked task, reopen.

## 3. Server and clients

- [x] 3.1 Lists `tasks`, `workspaces`, `terminals`, agent fields, id keys; `split`/`assemble`
  round-trip tests; version 0.4.0.
- [x] 3.2 TUI: Tasks tab first, rows per workspace, parked and untracked marks, leader keys
  (`A`, `R`, `M`, `S` new terminal, existing letters kept), `g t`, number keys in the new
  order, keys in `config/default/keys`.
- [x] 3.3 Desktop: Tasks view; Overview with screen lines; Plan per agent; Agents with the
  terminal split; Terminals; Changes; Review; `⌘N`, `⌘⇧A`, `⌘T`, `⌘W` (close view), `⌘⌫`
  (close terminal), `⌘M`, `⌘K`; open in editor; paused sandboxes woken only on click;
  notifications by address, crashes included; TS join tests.

## 4. Docs and archive

- [x] 4.1 README: the model in one minute, addresses, the grammar and old-command table,
  migration and downgrade (`fleet.db.bak-0.3`, and what a downgrade leaves behind); release
  notes for the number keys.
- [ ] 4.2 `openspec validate --all --strict`; archive this change. (Validation passes; the
  archive happens once the PR merges.)
