## ADDED Requirements

### Requirement: Launch lines are saved and run from a file
Starting a process with a command SHALL write the command line to `<data>/launch/<group>.sh`
on the process's machine (`<group>.<name>.sh` for a terminal; `<data>` is fleet's data folder
there) and type only `eval "$(command cat -- '<file>')"` into the process's shell, on a
launch and on a restart, so a line of any length starts and the process behaves as if the line had been typed (same shell, stopped by
`fleet stop`). The file SHALL be readable by its owner only (0600, in a 0700 folder), SHALL stay after the
launch, SHALL be replaced by the next launch of that process, SHALL follow a task rename, and
SHALL be removed when its workspace is closed. Names in the file name are reduced to letters,
digits, `-`, `_` and `+`.

#### Scenario: Restart with a long brief
- **WHEN** an agent whose resume line is over 16 KB is restarted
- **THEN** it starts with the whole line

#### Scenario: A 20 KB prompt
- **WHEN** `fleet new` starts an agent whose prompt is 20,299 bytes with a newline inside
- **THEN** the agent starts with every byte of the prompt, and only a short command is typed into tmux

#### Scenario: Closed workspace
- **WHEN** a workspace is closed
- **THEN** its launch files on its machine are gone

### Requirement: The TUI shell opens the workspace's own host
The TUI's shell action on a workspace SHALL open a window in that workspace's host group, the
one stored with the workspace, even when the snapshot has not yet seen the workspace's agent.

#### Scenario: Agent not in the snapshot yet
- **WHEN** the user opens a shell on `review-1302` seconds after its agent started in `review-1302+opencode`
- **THEN** the shell opens in `review-1302+opencode` and no session `review-1302` is made
