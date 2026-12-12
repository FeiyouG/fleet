## 1. Memory

- [x] 1.1 `procs::footprint(pid)` (macOS `proc_pid_rusage`, Linux `/proc`)
- [x] 1.2 `memory_bytes` on `AgentRow` and `AgentView`, filled for local agents
- [x] 1.3 `fleet ls --agents` and the TUI agent cell show it

## 2. Stop agents left idle or waiting

- [x] 2.1 `server.stop_agents_after_hours` (config, validation, shipped default)
- [x] 2.2 Registry column `agents.stopped_while`
- [x] 2.3 Pick function and the server loop stop
- [x] 2.4 Restart prompt from `stopped_while`, label `stopped · plan`
- [x] 2.5 `fleet send` restarts a stopped agent first
- [x] 2.6 TUI open-plan revives a `stopped · plan` agent

## 3. Revert the stop (agents lost their context)

- [x] 3.1 Remove `server.stop_agents_after_hours`, `cmd/idle.rs` and the server loop stop; keep the restart prompt for records stopped by 0.4.0
- [x] 3.2 A run with another conversation is not bound to a record; a second run in a workspace is listed untracked
- [x] 3.3 A two-pane session whose agent pane is gone gets it back on restart

## 4. Other

- [x] 4.1 TUI reaps notification processes
- [x] 4.2 README, tests
