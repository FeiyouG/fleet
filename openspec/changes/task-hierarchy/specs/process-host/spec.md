## Purpose

The process host keeps a workspace's agent and terminals running on its machine while no
client is attached, and tells clients how to view them. tmux is its only implementation.

## ADDED Requirements

### Requirement: One host group per workspace
Every workspace SHALL have one host group on its machine (with tmux, a session named
`<task>+<workspace>` with `.` and `:` replaced by `_`), holding one process per agent
(`agent`) and per terminal (its name). The group's name SHALL be stored with the workspace and
used from then on, so a later rename that fails on one machine breaks nothing. Starting a
process SHALL do nothing while a live process of that name exists, and SHALL replace an exited
one in place. The agent process SHALL stay readable after it exits, with its exit status,
until restarted or closed. Every machine that hosts workspaces SHALL have the host installed;
`fleet machine doctor` SHALL report whether it is.

#### Scenario: Second terminal
- **WHEN** the user runs `fleet term add fix-a/opencode`
- **THEN** the session `fix-a+opencode` on the agent's machine gets a window `term-2` in the workspace's directory

#### Scenario: Restart after a crash
- **WHEN** `fix-a/opencode` crashed and the user runs `fleet restart fix-a/opencode`
- **THEN** the `agent` window is replaced by a new run and no second `agent` window exists

#### Scenario: Host missing
- **WHEN** `fleet machine doctor instabox-fix-a` runs on a machine without tmux
- **THEN** it reports tmux as missing and exits non-zero

### Requirement: Independent viewers without host chrome
Clients SHALL view a process through the command the host gives for it: on this computer the
host's own client, on a cloud machine the machine's remote command wrapping it (waking the
machine first, as before). Each viewer SHALL have its own view of the group, so viewing one
process never changes what another viewer of the same workspace sees; viewers SHALL not be
listed as sessions. Fleet's groups SHALL hide the host's status bar. Ending a viewer MUST NOT
end the process. A client SHALL not wake a paused cloud machine to show a process until the
user asks to.

#### Scenario: Agent and terminal side by side
- **WHEN** the desktop shows `fix-a/opencode`'s agent and its `term-1` at the same time, and the TUI attaches to `fix-a/opencode/term-2`
- **THEN** each view keeps showing its own process

#### Scenario: Close a terminal view
- **WHEN** the user closes the desktop view of `fix-a/opencode/term-1`
- **THEN** the shell keeps running and no tmux status bar was shown

#### Scenario: Paused sandbox
- **WHEN** the user selects `fix-a/opencode` in the Agents tab while `instabox-fix-a` is paused
- **THEN** the view shows `paused, open to wake` and the machine stays paused until the user clicks it

### Requirement: Sessions from before this change
A host session made before this change, with one window of two panes, SHALL be read as the
workspace's `term-1` (left pane) and `agent` (right pane): viewing one SHALL show that pane
alone, restarting one SHALL replace that pane, and a new terminal SHALL be a new window.

#### Scenario: Old session, new terminal
- **WHEN** `fix-a` was started before the upgrade and the user runs `fleet term add fix-a/opencode`
- **THEN** a window `term-2` is added and the two original panes are unchanged

### Requirement: Host listing and capture
The host SHALL list what runs on a machine: fleet's processes with their workspace, name, pid
and whether they run or exited (with the exit status), and every other session with its
windows, directory and command. It SHALL return the last lines of a process's screen on
request. On a cloud machine both SHALL reach clients through what the machine publishes.

#### Scenario: The user's own tmux session
- **WHEN** the user has a tmux session `notes` on the laptop
- **THEN** the Machines view lists `notes` under the laptop's other sessions, and no task lists it

#### Scenario: Exited terminal
- **WHEN** the shell in `fix-a/opencode/term-2` exits with status 1
- **THEN** the terminal is listed `exited (1)`, and `fleet restart fix-a/opencode/term-2` starts it again

### Requirement: No host words outside the host
Commands, list items other than the panes list, and UI text SHALL name tasks, workspaces,
agents and terminals, never the host's sessions, windows or panes, except the Machines view's
other sessions and `fleet ls --host`.

#### Scenario: JSON listing
- **WHEN** the user runs `fleet ls -j`
- **THEN** no field is named `tmux_session`, `pane_target` or `window`
