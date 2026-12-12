## ADDED Requirements

### Requirement: Agents are never stopped for being idle
The server MUST NOT stop, pause or end an agent by itself, however long it has been idle or
waiting on a plan, question or permission: only the user stops agents (`fleet stop`, the TUI,
closing). An agent record stopped by fleet 0.4.0 while it waited keeps `stopped_while`: its
state SHALL read `stopped · plan` (`· question`, `· permission`) and its next restart SHALL
tell it to submit its plan (ask its question, continue) again. `fleet send` to a stopped agent
SHALL restart it, then send. A `server.stop_agents_after_hours` key left in a config SHALL be
reported as an unknown key and otherwise ignored.

#### Scenario: Plan left for a day
- **WHEN** an agent has waited on a plan for 30 h
- **THEN** the server leaves it running

#### Scenario: Restart of an agent stopped by fleet 0.4.0 while its plan waited
- **WHEN** `fleet restart` starts an agent that reads `stopped · plan`
- **THEN** it starts with a prompt to submit the same plan again

#### Scenario: Open the plan of a stopped agent
- **WHEN** the TUI opens the plan of a `stopped · plan` agent
- **THEN** it restarts the agent and opens the new plan page once the agent has submitted it

### Requirement: A run belongs to its agent only when nothing contradicts it
A live agent process outside its workspace's agent window SHALL be joined to an agent record
only when, in the workspace path and with its harness, its conversation id or port matches the
record, or it is the only such process and neither side has a conversation id yet. Any other
process there SHALL be listed as untracked under the task, or as an untracked task of its own
when the workspace already shows its agent; it MUST NOT be hidden.

#### Scenario: An old path links to another worktree
- **WHEN** a renamed workspace's old path is a symlink to another worktree whose agent has another conversation
- **THEN** that agent is not shown as the renamed workspace's agent

#### Scenario: A second agent in a checkout
- **WHEN** a second opencode is started by hand in a workspace whose agent runs
- **THEN** both are listed, the second as untracked

### Requirement: Agent memory
Every local agent run SHALL carry `memory_bytes`, its physical footprint (on macOS the
footprint Activity Monitor shows, compressed and swapped pages included), read each tick.
`fleet ls --agents`, its JSON and the TUI agent cell SHALL show it. A remote agent or a
process gone before the read SHALL carry none.

#### Scenario: List
- **WHEN** `fleet ls --agents` runs and an agent holds 1.1 GB
- **THEN** its line shows `1.1 GB`

## MODIFIED Requirements

### Requirement: Server config table
Config SHALL accept a `server` table with `enabled` (bool, shipped true), `auto_start`
(bool, true), `exit_unattached_secs` (integer, 10), `unattached_refresh_secs` (integer,
30) and `listen` (string, `127.0.0.1:7788`). Unknown keys under `server` MUST be reported by config validation. `keys.detach`
SHALL exist (shipped `q` under the leader).

#### Scenario: Non-loopback listen
- **WHEN** `server.listen` is not a loopback address
- **THEN** the server starts and prints a warning that traffic is unencrypted and the token is required
