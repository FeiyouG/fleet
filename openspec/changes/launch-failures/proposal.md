## Why

On Dec 29 2026 launches on the laptop failed and left nothing to explain them:

- A 20,299-byte prompt (wip-oqi0) could never start: fleet typed the whole launch line with one
  `tmux send-keys -l`, and tmux refuses one command over about 16 KB ("command too long").
- Failed launches left their worktree, branch and host session behind (wip-rkba, wip-rkek,
  wip-oqi0). The error was one TUI status line that the next message replaced, and nothing was
  written anywhere. Several short prompts failed in about 7 s for a cause nobody can tell now.
- The retry a user would try, `fleet task reopen <task>`, failed for such a task: its branch
  was never pushed ("is not on the forge yet"), and the failed reopen left the task open and
  parked, so `fleet new --name <task>` then refused the name.
- The TUI's shell action opened an empty session named after the folder (`review-1302`) while
  the agent ran in `review-1302+opencode`.

## What Changes

- A process's launch line is saved to `<data>/launch/<host group>.sh` on its machine and only
  `eval "$(cat '<file>')"` is typed. The file stays (it shows what the agent started with), is
  replaced by the next launch and removed when the workspace closes.
- Every failed launch (`fleet new`, `fleet agent add`, `fleet task open|reopen`, a review
  start, from the CLI, the TUI or the server) undoes what it made in reverse order (host
  session, worktree, a branch only it created), closes its workspace row, appends a record to
  `<data>/launch-errors.log` (step, full cause, warnings such as a timed-out model listing,
  cleanup, retry, each step with its duration) and fails with one message naming the failed
  step, the cause, the cleanup and a retry command that works.
- The TUI shows that message in a popup that stays until Esc.
- `fleet task reopen` of a start task whose branch is nowhere (not here, not on the forge, no
  open workspace) starts the branch again from `origin/<base>`, as `fleet new` does. A reopen
  that fails closes the task again.
- The TUI's shell action finds a workspace's host session in the registry when the snapshot
  has not seen its agent yet.

## Capabilities

### New Capabilities
- none

### Modified Capabilities
- `tasks`: failed launches, reopen of a branch that is nowhere.
- `process-host`: launch lines saved to a file; the shell action's session.

## Impact

`hosts.rs` (spawn), `machines` (`On::write_file`, `On::data_dir`, the local adapter's
`write_file`), `cmd/task.rs` (launch steps, undo, reopen), a new `cmd/launch.rs` (the failure
record), `cmd/review.rs`, close (launch files), the registry (`host_for_path`), the TUI (popup,
shell action), `scripts/e2e-close.sh`, README.
