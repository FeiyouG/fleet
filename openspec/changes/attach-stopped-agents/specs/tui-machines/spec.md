## ADDED Requirements

### Requirement: Attach to a workspace whose agent is not running
Attaching from a task or workspace row on this computer SHALL go to the pane of its running
agent. When no agent process runs there (stopped, crashed, or after a reboot), it SHALL go to
the workspace's own tmux session, at the agent's place (else its first terminal's), the same
target `fleet attach` uses. When that session no longer exists on this computer, `Enter` on the
row and `fleet attach` SHALL both say so and name the restart command instead of showing a
tmux error. A session of a workspace on another machine SHALL NOT be reported as gone or
offered a restart: it is reached through its machine.

#### Scenario: Stopped agent after a reboot
- **WHEN** `fix-a/opencode` crashed in a reboot, tmux restored session `fix-a+opencode`, and the
  user attaches from the `fix-a` row
- **THEN** the TUI switches to `fix-a+opencode`, window `agent`

#### Scenario: Session gone
- **WHEN** the user attaches from `fix-a` and its session `fix-a+opencode` no longer exists
- **THEN** the status line reads `tmux session fix-a+opencode is gone; restart it with
  fleet restart fix-a`, and `fleet attach fix-a` fails with the same message

#### Scenario: Session on another machine
- **WHEN** the user attaches from a row whose session lives on cloud machine `box-1`
- **THEN** fleet does not say the session is gone and does not suggest `fleet restart`

### Requirement: Restart into a new two-pane session
Starting the agent of a task with the two-pane layout SHALL leave it in pane `1.1`, beside the
terminal in `1.0`, also when its tmux session has to be made anew.

#### Scenario: Restart after a reboot
- **WHEN** the user runs `fleet restart wip-a` for a two-pane task whose session is gone
- **THEN** fleet makes session `wip-a`, splits window 1 so the agent has pane `1.1`, and starts
  the agent there
