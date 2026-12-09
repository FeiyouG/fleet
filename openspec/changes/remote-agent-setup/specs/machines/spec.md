## ADDED Requirements

### Requirement: Skills on cloud machines
Starting a workspace on a cloud machine SHALL copy each of the task's skill folders, with
symlinks resolved, into the harness's first skill folder under the machine's home, named by the
skill's name, replacing an older copy. A skill that cannot be copied SHALL be logged and left
out of the prompt's skill list.

#### Scenario: Review skill linked from another folder
- **WHEN** a review starts on an InstaBox machine with skill `~/.agents/skills/review-team-mr/SKILL.md`, a symlink to another folder
- **THEN** the machine has `~/.config/opencode/skills/review-team-mr/SKILL.md` as a plain file and the prompt names `review-team-mr`

### Requirement: Model checked on cloud machines
Before a new opencode agent starts on a cloud machine with a model set, fleet SHALL list the
models opencode offers there, from the project's clone, and SHALL refuse the start when the
model is not listed, naming the providers it offers and how to give the machine the login. A
listing that fails SHALL be logged and the start SHALL go on unchecked.

#### Scenario: Missing login plugin
- **WHEN** opencode on the machine offers only `gitlab/…` models and the agent's model is `anthropic/claude-opus-5-5`
- **THEN** the start fails with "opencode on <machine> can't use anthropic/claude-opus-5-5 (it offers models of gitlab)" and no agent runs

### Requirement: Snapshots carry the agent config
`fleet machine snapshot` SHALL copy `~/.config/opencode` (no auth files, no `node_modules`)
and `~/.agents/skills` with symlinks resolved. Plugins named by a path on this computer SHALL
be left out of the machine's `opencode.json`, each one logged, and MCP servers the machine's
own config defines SHALL be kept unless yours names the same server.

#### Scenario: Snapshot with a local plugin
- **WHEN** your `opencode.json` lists `/Users/me/plugin.ts` and `@plannotator/opencode@0.27.17`
- **THEN** the snapshot's `opencode.json` lists only `@plannotator/opencode@0.27.17` and the build logs the left-out path

### Requirement: One plan port per cloud agent
An agent started on a cloud machine SHALL get its plan-review server on a free port of its own
(`PLANNOTATOR_PORT=0`), so agents sharing a machine never wait on one fixed port, and the
machine's publisher SHALL report each waiting plan with its own port.

#### Scenario: Three reviews on one machine
- **WHEN** three review agents on instabox-1 each submit a plan
- **THEN** each plan is served on its own port and each shows as waiting on the laptop, opening through its own private link
