## Context

Memory investigation, Dec 10 2026: opencode agents held 28 GB of a 36 GB laptop, most of it
swapped out, kept by processes idle or waiting on a plan for days. An idle opencode keeps
what it once allocated (native allocator memory, `vmmap`), so stopping the process is the
only thing that frees it.

## Decisions

- **Stop, don't pause.** `fleet stop` already kills the pane's process and keeps the
  conversation; the automatic stop reuses it, so restart, close and gc behave as today.
- **Idle and waiting alike.** A waiting agent is just as large as an idle one. The plan text
  lives in the conversation, so a restart with a short prompt makes the agent submit it
  again. A review tab opened before the stop no longer reaches anything; opening the plan
  from fleet revives the agent instead.
- **Time since last activity.** `AgentRow.last_activity` (the session's last update) is the
  clock. No activity known means no stop. Working agents are never stopped.
- **In the server loop.** Only the server acts, once per agent per run; a TUI-forked server
  only stops agents while it runs. Remote agents are skipped (their machines pause).
- **`stopped_while` in the registry.** One nullable column on `agents`, added in place with
  `alter table` when missing, so no `user_version` bump and old binaries keep reading the
  file.
- **Footprint, not RSS.** `proc_pid_rusage` `ri_phys_footprint` on macOS counts compressed
  and swapped pages (Activity Monitor's "Memory"); Linux reads `VmRSS`.

## Risks

- A review tab left open across the stop loses unsent annotations.
- An agent restarted to resubmit costs one model turn.
