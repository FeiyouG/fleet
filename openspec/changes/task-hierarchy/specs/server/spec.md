## ADDED Requirements

### Requirement: Task lists and keys
The server SHALL serve `GET /v1/workspaces` and `GET /v1/terminals` next to its other lists,
and `GET /v1/tasks` with the full task, all with the same bearer token, ETag, `304`, gzip and
`changed` event rules as the other lists. Tasks, workspaces, agents fleet started and
terminals SHALL be keyed by their ids (`task:<id>`, `ws:<id>`, `agent:<id>`, `term:<id>`),
which never change on rename and are never reused; an agent process fleet did not start SHALL
keep `agent:<machine>:<pid>`, and an untracked task SHALL be `task:<machine>:<path>`. A task
item SHALL carry every field of the task record, its address, its rolled-up state, its pending
steps, and the keys of its workspaces, agents and review. A workspace item SHALL carry its
address, machine, path, local branch, changed files, ahead and behind, pending steps, and the
keys of its agent and terminals. An agent item SHALL carry its address, task, workspace,
harness, profile, model, mode, conversation id, state, and `run`: the live process's fields
without host details, or null when stopped. A terminal item SHALL carry its address,
workspace, name, command and whether it runs or exited. `panes`, `worktrees`, `reviews` and
`meta` SHALL keep their shape; machine items SHALL list task ids. The build version SHALL be
0.4.0, so a client never reads lists of another shape silently.

#### Scenario: A task with two agents
- **WHEN** `fix-a` has agents on the laptop and on `instabox-fix-a` and a client fetches the lists
- **THEN** `/v1/tasks` has one item for `fix-a` listing two workspace keys, and `/v1/agents` has two items with addresses `fix-a/opencode` and `fix-a/claude`

#### Scenario: Agent stops
- **WHEN** `fix-a/claude`'s process exits
- **THEN** the next `changed` event names `agents` and `tasks`, and the agent item stays with `run: null` and state `stopped`

#### Scenario: Rename keeps keys
- **WHEN** a client shows `wip-x7k2` selected and the task is renamed `fix-limit`
- **THEN** the task's key is unchanged, the item's address is `fix-limit`, and the client keeps it selected
