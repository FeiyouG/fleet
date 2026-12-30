## ADDED Requirements

### Requirement: Failed launch
A launch that fails after it started (`fleet new`, `fleet agent add`, `fleet task open`,
`fleet task reopen`, a review start; from the CLI, the TUI or the server) SHALL undo what it
made, each step best effort and in reverse order: end the workspace's host group, remove its
worktree, and delete its branch only when this launch created it and nothing else has it (a
new task's branch, a branch started again from the base, a workspace's `+` branch; never a
review's checkout, an existing local branch or a branch fetched from the forge). The workspace
SHALL be closed in the registry; a task the launch made or reopened SHALL be closed again with
its prompt kept. The failure SHALL be appended to `<data>/launch-errors.log` with the time,
task, project, machine, the failed step, the full cause, the warnings seen during the launch
(such as a mode/model listing that timed out), the cleanup, the retry command and every step
with its duration. The error SHALL name the failed step in plain words ("creating the
worktree", "checking mode/model with opencode", "starting the agent in tmux session …"), the
cause, the warnings, each cleanup step with ✓ or ✗ and its reason, the command that finishes a
failed cleanup step by hand, a retry command that works, and the log file. The TUI SHALL show
it in a popup that stays until Esc.

#### Scenario: Model the harness lacks
- **WHEN** `fleet new --name lf --model e2e/missing` fails while checking mode/model
- **THEN** the session `lf+opencode`, the worktree and the branch are gone, the task is closed, the error ends with `Retry: fleet task reopen lf`, and `launch-errors.log` has the entry

#### Scenario: Cleanup that fails
- **WHEN** the worktree of a failed launch can't be removed
- **THEN** its line reads `✗ <reason>` and the error gives `git -C <repo> worktree remove --force <folder>`

#### Scenario: Timed-out model listing
- **WHEN** `opencode models` timed out during a launch that then failed
- **THEN** the error and the log entry show the warning

### Requirement: Reopen a task whose branch is nowhere
`fleet task reopen` of a start task whose branch is neither on the machine, nor on the forge,
nor in an open workspace of the task SHALL start the branch again from `origin/<base>`, as
`fleet new` does, and say so. A `fleet task reopen` that fails SHALL leave a task it reopened
closed again, so its name stays free.

#### Scenario: Retry of a rolled-back start
- **WHEN** `fleet new --name lf` failed and was undone, and the user runs `fleet task reopen lf`
- **THEN** `lf` starts on a branch made from `origin/main`, with the task's prompt

#### Scenario: Failed reopen
- **WHEN** `fleet task reopen lf --agent nosuch` fails
- **THEN** `lf` is closed again and `fleet new --name lf` is allowed
