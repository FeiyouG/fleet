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
it in a popup that stays until Esc. A launch SHALL refuse, before making its host group, a
group name that another open workspace on the machine owns, and SHALL end a group of that name
that nobody owns (a leftover) first; only a group the launch made is ended on undo. A review
start's retry SHALL be `fleet review start <id> --repo <project>`; a retry SHALL keep the
`--agent` and `--machine` the user chose. A cloud machine kept after a failure SHALL be named.
An attach after a successful launch is not part of the launch.

#### Scenario: Session another task uses
- **WHEN** `fleet new --name v1_2` runs while `v1.2` runs in `v1_2+opencode`
- **THEN** it fails naming `v1.2/opencode`, and `v1.2`'s agent keeps running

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
`fleet new` does, and say so. Only a definite answer from the forge (`git ls-remote
--exit-code` exits 2) counts as absent; any other failure to ask is an error.

#### Scenario: Forge unreachable
- **WHEN** `fleet task reopen lf` runs while the forge can't be reached
- **THEN** it fails saying so and starts no new branch A `fleet task reopen` that fails SHALL leave a task it reopened
closed again, so its name stays free.

#### Scenario: Retry of a rolled-back start
- **WHEN** `fleet new --name lf` failed and was undone, and the user runs `fleet task reopen lf`
- **THEN** `lf` starts on a branch made from `origin/main`, with the task's prompt

#### Scenario: Failed reopen
- **WHEN** `fleet task reopen lf --agent nosuch` fails
- **THEN** `lf` is closed again and `fleet new --name lf` is allowed
