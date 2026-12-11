## ADDED Requirements

### Requirement: Stop agents left idle or waiting
The server SHALL stop, as `fleet stop` does, every local agent whose run is idle or waiting
on a plan, question or permission and whose last activity is older than
`server.stop_agents_after_hours` hours. `0` SHALL disable it. A working agent, a remote
agent and an agent with no known last activity MUST NOT be stopped. The registry SHALL
record what the agent was waiting on, its state SHALL read `stopped · plan` (`· question`,
`· permission`), and its next restart SHALL tell it it was stopped to free memory and to
submit its plan (ask its question, continue) again. `fleet send` to a stopped agent SHALL
restart it, then send.

#### Scenario: Plan left for a day
- **WHEN** an agent has waited on a plan for 14 h and the limit is 12
- **THEN** the server stops it, it reads `stopped · plan`, and `fleet restart` starts it with a prompt to submit the same plan again

#### Scenario: Working agent
- **WHEN** an agent has been working for 20 h
- **THEN** it is not stopped

#### Scenario: Open the plan of a stopped agent
- **WHEN** the TUI opens the plan of a `stopped · plan` agent
- **THEN** it restarts the agent and opens the new plan page once the agent has submitted it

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
30), `listen` (string, `127.0.0.1:7788`) and `stop_agents_after_hours` (integer, 12, `0` =
never). Unknown keys under `server` MUST be reported by config validation. `keys.detach`
SHALL exist (shipped `q` under the leader).

#### Scenario: Non-loopback listen
- **WHEN** `server.listen` is not a loopback address
- **THEN** the server starts and prints a warning that traffic is unencrypted and the token is required
