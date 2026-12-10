# Design

## D1. Rename never moves a folder an agent is running in

The check is the workspace's host session: a pane of its `agent` window (any pane of an old
two-pane layout) running something other than a shell. Unknown (tmux unreachable) counts as
not running, which moves the folder as before.

Running: `ln -s <folder> <new name>`, nothing else on disk; the branch, the host session and
the registry rename as usual, so the registry path is the new name (a symlink) and the folder
is one of the workspace's old paths. A later rename plans from the registry path, not the
resolved folder, so renaming twice works while the folder still waits.

`settle_folder` (run by restart after the old run ended and its port is free): when the
workspace path is a symlink to another folder, remove the symlink, `git worktree move` the
folder there, symlink the old name to it and re-point older aliases. A failure puts the
symlink back and the agent starts in the old folder through it.

Close already resolves paths canonically (so it finds the worktree through the symlink); it
now also removes the workspace path when that is a symlink.

Rejected: move and then restart the agent (cuts the turn that just ran the rename, on every
new task); never move folders (the folder would keep `wip-xxxx` forever).

## D2. Prompts of subagents

opencode's `GET /permission` and `GET /question` list the prompts of the whole process. One
process is one agent, so all of them belong in its chat. `permission.*` and `question.*`
events reload the chat whichever session they name.

## D3. Mode chip

The mode is the run's (`AgentRow.mode`: the agent of the session's last message), else the
record's. No API change.
