# Proposal: task hierarchy

## Why

fleet's unit of work is one worktree with exactly one agent in one two-pane tmux session on
one machine. One registry row (`registry::Task`, `crates/fleet-core/src/registry.rs:10-36`)
carries the branch, the worktree path, the tmux session, the agent and the machine at once,
and its slug is at the same time the task name, the tmux session name, the worktree folder
and (with `-` turned into `/`) the branch. That makes five things the user wants impossible:

- a second agent on the same task, for example one that builds and one that tests;
- a second terminal next to an agent, to verify what it changed;
- continuing an agent's conversation after a crash or on another model (the agent row is the
  process, `AgentRow.pid`, `model.rs:95`);
- working on a task that started on a cloud sandbox from the laptop as well;
- one way to address, stop and close things that works the same for every kind of thing.

Three words also mean several things each: "session" (a tmux session, a harness
conversation, a task), "task" (a config preset and a run of it), and "agent" (a config
profile, a harness, a process).

## What Changes

- **Task** is the unit you work on: project + branch (or the review it is about), a title,
  the first prompt, shared context, the preset it came from. It has an id that never changes;
  its name is unique among open tasks on every machine. Config recipes `tasks.<name>` are
  renamed `presets.<name>`.
- **Workspace**: one checkout of the task's branch on one machine, holding one agent (or none:
  yours, `me`) and its terminals. One workspace per agent. A second workspace of a task on the
  same machine gets its own local branch (`fix/a+claude`) that pushes to and pulls from the
  task branch, so git never holds one branch in two worktrees and same-machine workspaces share
  commits without the forge. In every workspace plain `git push`/`git pull` mean the task
  branch; a fleet pre-push hook refuses force pushes and pushes of `+` branches.
- **Agent** is a conversation on one harness, not a process. It records the harness, model,
  mode and the harness's conversation id; it survives crashes and pauses (`stopped`, then
  `restart`). `fleet model <agent> <m>` resumes the same conversation on another model. The
  harness never changes; another harness is another agent.
- **Terminal**: a shell in a workspace, next to its agent.
- **Addresses** are paths, the same in every client: `fix-a`, `fix-a/opencode`,
  `fix-a/opencode/term-2`.
- **One CLI grammar**: `fleet new [preset] "prompt"`; `fleet agent add`, `fleet term add`;
  `fleet ls`, `show`, `attach`, `send`, `model`, `stop`, `restart`, `close`, `diff`, `pull`,
  `push` on an address; `fleet task edit|rename|reopen|gc|adopt`. Old commands keep working
  one release with a hint.
- **stop** keeps everything, **close** removes, on every noun. Close refuses to lose
  unpushed work. Closing the last workspace parks the task (no machine, branch and MR kept).
- **Task brief**: each agent starts with its task's goal, context, branch, review and its
  coworkers, and hears when one joins, leaves or pushes. Nothing from other tasks.
- **Zero configuration**: `fleet new "…"` works with no `init.lua` agent set: default preset,
  the laptop, and the first harness found on `PATH`.
- **Status rolls up** from agents to the task; MR verdicts apply at task level as today.
- **One open task per review**; starting it again re-reviews every workspace.
- **Per-task sandboxes** are shared by the task's workspaces and destroyed with the last one.
- **Nothing disappears**: untracked worktrees and agents show as untracked tasks
  (`fleet task adopt`); the user's own tmux sessions stay in the Machines view.
- **ProcessHost** interface in fleet-core, tmux its only implementation: one session per
  workspace, one window per agent and terminal, a grouped session per viewer so views never
  fight, no status bar. Shaped for a later per-machine node that streams processes to any
  client, including a phone.
- **BREAKING (config):** `tasks` → `presets`, `defaults.left_pane` → `defaults.terminal`
  (aliases for one release).
- **BREAKING (CLI):** the grammar above; addresses instead of slugs.
- **BREAKING (server API):** `tasks` items change shape and key, new `workspaces` and
  `terminals` lists, `agents` items gain fields and fleet-started agents are keyed by id.
  Version 0.4.0.
- **TUI and desktop:** Tasks becomes the first tab and replaces Worktrees. Detail panel:
  Overview, Plan, Agents (agent beside its terminals), Terminals, Changes, Review.
- **Registry migration** with a backup (`fleet.db.bak-0.3`); old two-pane sessions keep
  working until closed.

## Capabilities

### New Capabilities
- `tasks`: the task record, workspaces and their branches, sharing work, addresses, the CLI
  grammar, stop and close, operations across machines, rename, status roll-up, review tasks,
  per-task sandboxes, untracked tasks, presets, migration.
- `agents`: the agent as a conversation on one harness: record, add, brief, runs, model
  change, restart, send and attach, untracked agents.
- `process-host`: the `ProcessHost` interface and its tmux implementation.
- `task-ui`: how the TUI and the desktop show and drive tasks.

### Modified Capabilities
- `server`: the `tasks`, `workspaces` and `terminals` lists, id keys, agent fields.

The `desktop`, `views`, `tui-machines` and `machines` capabilities exist only in the open
changes `desktop-app` and `add-remote-machines`, not yet in `openspec/specs/`, so this change
cannot carry deltas against them. `tasks.md` lists the requirements of those changes this one
supersedes, to be reconciled when they are archived, which must happen first.

## Impact

- `crates/fleet-core`: registry tables `tasks`, `workspaces`, `agents`, `terminals`,
  `pending` with a migration (`user_version` 4, backup, old table set aside); a pre-push hook; a `hosts` module (`ProcessHost`, tmux adapter) replacing `tmux.rs` and the
  tmux half of `machines/remote.rs`; `cmd/*` act on addresses; `LaunchSpec.resume`; `join`
  and `lists` carry the new rows;   `config` reads `presets`, `defaults.terminal`,
  `defaults.brief`, `defaults.preset`.
- `crates/fleet`: the CLI grammar and aliases, the Tasks tab and its keys.
- `apps/desktop`: Tasks view, detail tabs, new-task box, model control, viewer PTYs from the
  host's attach command.
- `README.md`, `config/default/*`: the new words and verbs.
- Not in scope (follow-ups in `design.md`): the per-machine node and streaming, the write API,
  the hosted hub and phone app, the native conversation view, `fleet new --from`.
