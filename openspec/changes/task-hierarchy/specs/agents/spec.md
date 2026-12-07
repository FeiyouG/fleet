## Purpose

An agent is one AI conversation working on a task, on one harness, in its own workspace. It
outlives the process that runs it, so it survives crashes and machine pauses and can be
continued on another model.

## ADDED Requirements

### Requirement: Agent record
An agent SHALL record an id that never changes, its task, its workspace, its name (unique
among the task's open agents and equal to its workspace's name), its harness, the agent
profile it was started from, its model, its mode, the harness's conversation id once known,
its first prompt, the hash of the brief it last received, and when it was created and closed.
The default name SHALL be the agent profile's name, then `-2`, `-3` on collision; `--name`
SHALL override it. An agent's harness MUST NOT change during its life.

#### Scenario: Two agents of one profile
- **WHEN** the user adds two `opencode` agents to `fix-a`
- **THEN** they are `fix-a/opencode` and `fix-a/opencode-2`

#### Scenario: Conversation id learned after start
- **WHEN** `fix-a/opencode` starts and its harness creates conversation `ses_9f2`
- **THEN** within one snapshot the agent records `ses_9f2`

### Requirement: Add an agent
`fleet agent add <task>` SHALL make a workspace on the given machine (`--machine`, else the
task's default machine profile) with its `term-1`, and start the agent in it with the given or
the preset's agent profile, model and mode. The agent's first message SHALL be the task brief
followed by `--prompt` when given.

#### Scenario: Testing agent on the laptop
- **WHEN** `fix-a` runs `opencode` on `instabox-fix-a` and the user runs `fleet agent add fix-a --agent claude --machine laptop --prompt "run the e2e suite"`
- **THEN** a workspace `fix-a/claude` is made on the laptop and claude starts with the brief and that prompt

### Requirement: Task brief
Every new agent SHALL start, after fleet's system text (`defaults.system`, as before), with a
brief built only from its task: project, branch, base and the agent's own local branch (or,
for a review, the reviewed commit), the review and its link, the task's title, first prompt
and context, the agent's own name and machine, the task's other open agents with their
machines, how to share work through git, and that it must not force-push, push another branch
or open another MR. Its text SHALL come from config (`defaults.brief`, and a review variant).
When an agent joins or leaves the task, every other running agent of the task SHALL receive
one short note naming it and its machine. A restart SHALL resend the brief only when its
stable part (goal, context, branch, review link) changed since the agent last received it.

#### Scenario: Coworkers in the brief
- **WHEN** `fix-a/claude` is added while `fix-a/opencode` runs on `instabox-fix-a`
- **THEN** claude's brief names opencode on `instabox-fix-a`, and opencode receives `claude joined on laptop`

#### Scenario: Nothing from other tasks
- **WHEN** an agent is added to `fix-a` while `fix-b` is open in the same project
- **THEN** its brief does not mention `fix-b`

### Requirement: Runs
A process running an agent SHALL be its run. Runs SHALL be discovered as before this change
and joined to an agent first through the host (the process under the workspace's agent
process), then by machine, workspace path and harness, then by conversation id or port. An
agent with no run SHALL be `stopped`, with the reason: stopped by the user, or crashed with
its exit status; a crash SHALL be notified like a failure. Runs MUST NOT be stored, and host
details (session, window or pane names) MUST NOT appear in a run as clients see it.

#### Scenario: Crash
- **WHEN** the opencode process of `fix-a/opencode` exits with status 1
- **THEN** `fleet ls` shows `fix-a/opencode ■ crashed (exit 1)` with its model and conversation id, its workspace and terminals remain, its last screen stays readable, and the desktop notifies `fix-a/opencode: crashed`

### Requirement: Change the model
`fleet model <agent> <model>` (and the model control in every client) SHALL record the model
on the agent and start a new run that continues the agent's conversation on it, through the
harness's own resume (opencode `--session`, claude `--resume`, codex `resume`) with the model
option, asking first when the agent is working. `fleet send <agent> --model m` SHALL keep its
meaning: that one message uses `m`. When the user changes the model inside the harness, the
client SHALL show the run's reported model.

#### Scenario: Switch model
- **WHEN** the user runs `fleet model fix-a/opencode openai/gpt-5.2` while it is idle
- **THEN** opencode is restarted with `--session <id> --model openai/gpt-5.2`, the conversation continues, and the agent records `openai/gpt-5.2`

#### Scenario: Working agent
- **WHEN** the user picks a model for `fix-a/claude` while it is working
- **THEN** fleet asks `restart fix-a/claude on opus now? it is working` and changes nothing until confirmed

### Requirement: Restart
`fleet restart <address> [--mode p]` SHALL start a new run of each stopped (or, after a
prompt, running) agent at the address, continuing its conversation. When the harness no longer
has the conversation, or none was ever recorded (an agent migrated from before this change
whose process ended before fleet saw its conversation), restart MUST fail, say so, and suggest
`fleet agent add`.

#### Scenario: Conversation gone
- **WHEN** the conversation file of `fix-a/claude` was deleted and the user restarts it
- **THEN** restart fails with `conversation <id> no longer exists in claude; start a new agent with fleet agent add fix-a`

### Requirement: Send and attach by address
`fleet send <agent> <text>` SHALL deliver a message to the agent's run as before this change
(the harness's control channel, else typed into its process). Sending to or attaching to a
stopped agent SHALL offer to restart it first.

#### Scenario: Attach to a stopped agent
- **WHEN** the user runs `fleet attach fix-a/opencode` and it is stopped
- **THEN** fleet asks `restart fix-a/opencode? [Y/n]` and attaches after the restart

### Requirement: Untracked agents
A running agent process that no agent record holds SHALL be listed as before this change,
keyed `agent:<machine>:<pid>`, under the task whose workspace contains its directory, or under
an untracked task, and marked untracked.

#### Scenario: Hand-started agent inside a workspace
- **WHEN** the user runs `claude` by hand inside `fix-a/opencode`'s checkout
- **THEN** it is listed under `fix-a` as untracked, and opencode's state is unaffected
