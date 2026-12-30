## Why

After a reboot every agent is stopped or crashed, but tmux brings their sessions back. In the
TUI, going to such a task or workspace said `no tmux pane on this row`: the row only knew a
pane from a running agent process, so a stopped agent had nothing to attach to, even though
`fleet attach <task>` worked.

Restarting an agent of an older two-pane task whose tmux session was gone failed with
`can't find pane: 1`: `spawn` made a new session with one pane (`1.0`, the terminal's) and then
typed the agent's command into `1.1`, which did not exist. Running the restart a second time
worked, because then the session existed and the split-pane path ran.

## What Changes

- A task or workspace row without a running agent pane attaches to the workspace's own tmux
  session, at the agent's place (else the first terminal's), the same target `fleet attach`
  uses. Cloud workspaces keep attaching through their machine.
- When that session no longer exists on this computer, the TUI (`Enter` on a task or workspace
  row) and `fleet attach` say `tmux session <name> is gone; restart it
  with fleet restart <address>` instead of a tmux error. A session on a cloud machine is never
  called gone nor offered a restart from here.
- `spawn` of the agent in a two-pane task whose session is new adds the agent's pane `1.1`
  beside the terminal's before typing the command.
- `hosts::local_target` is the one place that turns a host target into the form
  `tmux::attach` takes (used by `fleet attach` and the TUI).

## Capabilities

### New Capabilities
- none

### Modified Capabilities
- `tui-machines`: attach from a task or workspace row whose agent is not running.

## Impact

- `crates/fleet-core/src/hosts.rs`, `crates/fleet-core/src/cmd/task.rs`,
  `crates/fleet/src/tui/tabs/tree.rs`, `crates/fleet/src/tui/app.rs`.
- No config, registry or API change.
