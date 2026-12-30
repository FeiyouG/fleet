## Why

Three things made opencode agents started by fleet hard to use:

- A new task's agent renames it first (`fleet task rename wip-xxxx <name>`), and the rename
  moved the worktree folder while opencode ran inside it. From then on opencode's TUI showed
  its next permission dialog but Enter did nothing; only a restart in the new folder helped.
  Reproduced with opencode 1.18.35: the same prompt answers normally when the folder was not
  moved, and answering through opencode's API still works.
- The chat showed only the main session's permission prompts and questions. One raised by a
  subagent (an `explore` or `general` task) blocks the agent just the same but showed only in
  the TUI.
- The Workspaces tab did not show which mode (build, plan) the agent is in.

## What Changes

- Rename: while an agent runs in a workspace, its folder keeps its name and the new name is a
  symlink to it. The folder takes the new name the next time the agent starts (`fleet
  restart`, a model change), when the old name becomes the symlink. Close removes both.
- Chat (opencode): permission prompts and questions of every session of the agent's process
  are shown and answerable, and their events refresh the chat whatever session sent them.
- Desktop: the agent's mode as a coloured chip (plan violet, build green, others neutral) in
  the Workspaces tab, the chat's status line and the workspace rows.

## Capabilities

### Modified Capabilities
- `tasks`: rename keeps a running agent's folder.
- `agent-chat`: prompts of subagents.
- `desktop`: the agent's mode.

## Impact

`crates/fleet-core/src/cmd/rename.rs` (link instead of move, `settle_folder`),
`cmd/task.rs` (restart settles the folder), `cmd/close.rs` (removes the path symlink),
`agents/adapters/opencode/chat.rs`, the desktop `AgentChat`, `TaskDetail` and
`lib/status.ts`; `scripts/e2e-close.sh` section 2c; README. No API or config change.
