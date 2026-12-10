## MODIFIED Requirements

### Requirement: Tabs
The TUI SHALL have the tabs Tasks, Agents, Machines and Reviews, in that order, on the number
keys `1` to `4`. Tasks SHALL always be the first tab. The Worktrees tab is gone: a task's
workspaces show its checkouts. `tab.worktrees` and `goto.worktree` SHALL remain aliases of
`tab.tasks` and `goto.task` (`g t`).

#### Scenario: Tab order
- **WHEN** the TUI opens
- **THEN** the tab bar reads `Tasks │ Agents │ Machines │ Reviews` and `1` selects Tasks

#### Scenario: Old key name in a config
- **WHEN** a user's keys file binds `tab.worktrees`
- **THEN** that key opens the Tasks tab

### Requirement: Tree levels per tab
Each tab SHALL have a fixed list of tree levels: Tasks = Project → Task → Workspace (its
agent and terminals); Agents = Project → Agent; Machines = Provider → Machine → Session
(panes unfold on Enter); Reviews = Project → Review → Agent.

#### Scenario: Task with two agents on two machines
- **WHEN** task `fix-a` has agents on the laptop and on `instabox-fix-a`
- **THEN** unfolding `fix-a` shows both workspaces, each row showing its machine and agent

#### Scenario: Review with agents on two machines
- **WHEN** `!512` has review agents on the laptop and on `instabox-review-512`
- **THEN** both agents appear under `!512`, each row showing its machine, session and
  worktree

### Requirement: Columns
Tasks columns SHALL be `TASK · STATE · TITLE / AGENT · REVIEW / MODEL · AGENTS / MACHINE ·
AGE / TERMINALS`, the second name of each pair applying to workspace rows. Agents columns
SHALL be `AGENT · STATE · TITLE · TASK · WHERE · WORKTREE · REVIEW · AGE`, where WHERE =
machine type icon, machine name and session. Machines columns SHALL be
`MACHINE / SESSION · STATE · SIZE · IDLE · COST · AGENTS`.

#### Scenario: Remote agent row
- **WHEN** `feat-b` runs on `instabox-feat-b`
- **THEN** its WHERE cell reads `<cloud icon> instabox-feat-b › feat-b`

#### Scenario: Workspace row
- **WHEN** task `fix-a` has a workspace `tester` running claude on the laptop
- **THEN** its row shows `tester`, the agent's state, its model and `laptop`
