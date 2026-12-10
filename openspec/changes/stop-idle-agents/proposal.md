## Why

Every agent is a long-lived opencode process that keeps 1 to 8 GB even when idle, and fleet
never stopped one by itself. On a 36 GB laptop, 26 agents (nine of them 9 to 13 days old)
held 28 GB, and with a burst of test workers the machine ran out of memory 7 times between
Dec 2 and Dec 10 2026 (macOS jetsam reports). Nothing in fleet showed which agent held how
much, and the TUI leaked one zombie process per desktop notification.

## What Changes

- Each local agent's memory (physical footprint) is read every tick and shown in
  `fleet ls --agents`, its JSON and the TUI agent cell.
- The server stops an agent that has been idle, or waiting on a plan, question or
  permission, for longer than `server.stop_agents_after_hours` (shipped 12, `0` = never).
  The conversation is kept, as with `fleet stop`.
- The registry records what a stopped agent was waiting on (`stopped_while`). Its state reads
  `stopped · plan` (or `· question`, `· permission`).
- Restarting such an agent tells it why it was stopped and to submit its plan (ask its
  question, continue) again.
- `fleet send` to a stopped agent restarts it first instead of failing.
- The TUI's open-plan on a `stopped · plan` agent restarts it and opens the new plan page.
- The TUI reaps its notification processes.

## Capabilities

### New Capabilities
- none

### Modified Capabilities
- `server`: stopping agents left idle or waiting, agent memory, the new config key.

## Impact

- `fleet-core`: `procs.rs` (footprint), `model.rs`, `join.rs`, `registry.rs` (column
  `agents.stopped_while`, added in place), `config`, `server/mod.rs`, `cmd/task.rs`,
  `cmd/idle.rs` (new), `taskview.rs`. `openapi/fleet.json` and the desktop types (new optional field).
- `fleet`: `verbs.rs`, TUI agent cell, open-plan, notifications.
- README. Wire format: new optional field `memory_bytes`, old clients ignore it.
