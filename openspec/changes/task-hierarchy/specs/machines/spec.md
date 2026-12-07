## MODIFIED Requirements

### Requirement: Machine lifecycle per profile
A profile with `per_task = true` (the default for cloud providers) SHALL give each task one
machine, shared by all of the task's workspaces on that profile, as the `tasks` capability's
"Cloud sandboxes per task" describes: tagged with the task's id and found by it, named
`<profile>-<task>` when created, and deleted when the task's last workspace there closes. A
profile with `per_task = false` SHALL reuse a running machine of that profile when one exists,
and the machine SHALL be deleted when its last workspace closes.

#### Scenario: Per-task machine
- **WHEN** task `fix-a` gets its first workspace on profile `instabox` with `per_task = true`
- **THEN** a machine `instabox-fix-a` is created, and a second workspace of `fix-a` on that
  profile runs on the same machine

#### Scenario: Shared machine
- **WHEN** two tasks start on a `per_task = false` profile
- **THEN** both run on the same machine, each workspace in its own host group and worktree

### Requirement: tmux on every machine
Every workspace fleet starts SHALL run in a host group on its machine through the
`process-host` capability (tmux today). `fleet machine doctor` SHALL report whether `tmux`,
`git` and the harness are present on a machine.

#### Scenario: Doctor on a machine without tmux
- **WHEN** `fleet machine doctor instabox-fix-a` runs on a machine without tmux
- **THEN** it reports tmux as missing and exits non-zero

## REMOVED Requirements

### Requirement: Unique agent names across machines
**Reason**: Names belong to tasks now, and an agent's name is unique only within its task.
**Migration**: The `tasks` capability's "Task record" requires open task names to be unique
across machines; `fleet new` fails with the machine that holds the name.
