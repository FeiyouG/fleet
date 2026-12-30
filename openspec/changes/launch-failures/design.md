## Context

Evidence from the laptop, Dec 29 2026, on a scratch tmux server: `send-keys -l` of 15,000
bytes works, 16,500 and 20,299 bytes fail with "command too long". Typing the line in 8 KB
pieces works but takes 48 s (zsh plugins handle every typed key); a tmux paste buffer takes
2 s; writing the line to a file and typing a short command that runs it takes 1 s and keeps
an embedded newline.

## Decisions

- **Save the line, type a short command.** The file is the record of what the agent was
  started with; a paste buffer leaves nothing to reread. It is written through the machine
  adapter (`write_file`), so cloud machines work the same way.
- **`eval "$(command cat -- file)"`, not `. file`.** (`command` skips a `cat` alias.) Both run the line in the window's own shell, like
  typing it. But bash and sh run a command from a sourced file so that it survives the
  window's hangup: `fleet stop` (`respawn-window -k`) left the agent running (measured with
  bash and sh; zsh was not affected). `eval` behaves as a typed line in all three.
- **One routine for every launch failure.** `spawn_workspace` tracks what it made (`Made`):
  the step running, the workspace row, the host session, the worktree, a branch it created,
  and warnings. A failure undoes those in reverse order, best effort, and returns a
  `LaunchFailed`. The command that started the launch sets the retry command and records it
  (`launch::report`), so a reopen that calls the agent-add path records once, with its own
  retry.
- **Which branch is deleted.** Only one this launch created that nothing else has: the branch
  of a new task, a branch started again from the base, or a workspace's own `+` branch. Never a
  review (detached), an existing local branch, or the local copy of a branch fetched from the
  forge.
- **Its own log file.** Launches run in the process that asked (CLI, TUI, server), so
  `server.log` can't hold them: `<data>/launch-errors.log`, appended.
- **Warnings go into the record.** A timed-out `opencode models` (the local mode/model check)
  or remote model listing is logged as before and kept; with the step durations it is the
  likely explanation of the short launches that failed in about 7 s.
- **Reopen of a branch that is nowhere.** Only for a start task with a base and no open
  workspace anywhere: then no workspace can hold unpushed commits of that branch. Otherwise the
  error stays ("push it from the workspace that has it first").

## Risks

- A task reopened after its branch was merged and deleted on the forge starts a new branch
  from the base instead of failing; the progress line says so.
- A launch file named after a host group that was later renamed is not removed on close.
