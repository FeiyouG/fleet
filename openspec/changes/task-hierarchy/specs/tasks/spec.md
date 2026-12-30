## Purpose

A task is the unit of work a user starts, watches and closes: one branch (or one review) of
one project, worked on by any number of agents, each in its own workspace on any machine,
with terminals next to them.

## ADDED Requirements

### Requirement: Task record
A task SHALL record an id that never changes and is never reused, its name, its earlier
names, project, kind (`start` or `review`), branch (none for a review), base branch, title,
first prompt, context, the preset it came from, its default machine profile, the review it
is about (for a review task), when it was created and when it was closed. A name MUST be
unique among open tasks on every machine; starting or renaming to a name an open task has
MUST fail and name the machine that has it. A task without a typed name SHALL get a generated
`wip-xxxx` name its first agent may rename, as before this change. The branch of a start task
SHALL be derived from the name as before (`fix-a` gives `fix/a`). `fleet task edit <task>
--title t --context c` SHALL change the title and context.

#### Scenario: Name taken on a sandbox
- **WHEN** `fix-a` is open with a workspace on `instabox-fix-a` and the user runs `fleet new "…" --name fix-a --machine laptop`
- **THEN** the command fails and names `instabox-fix-a`

#### Scenario: Edit the context
- **WHEN** the user runs `fleet task edit fix-a --context "Linear MON-123, Docker needed"`
- **THEN** `fleet show fix-a` prints that context and every agent added afterwards gets it in its brief

#### Scenario: Name reused after close
- **WHEN** `fix-a` was closed and a new task is started with the name `fix-a`
- **THEN** the new task has a new id, and the closed task keeps its own

### Requirement: First task with no configuration
`fleet new "<prompt>"` SHALL work in a clone of a configured project with no user
configuration beyond the project: it SHALL use the preset named by `defaults.preset` (shipped
`start`), the machine `defaults.machine` (shipped `laptop`), and the agent `defaults.agent`,
or, when that is unset, the first of opencode, claude and codex found on `PATH`, printing
which and how to pin it. Outside any configured project it SHALL offer to add the current
repository as a project.

#### Scenario: Fresh install
- **WHEN** only `claude` is installed, `init.lua` sets no agent, and the user runs `fleet new "fix the limiter"` in a configured project
- **THEN** a task starts on the laptop with claude, and fleet prints `using claude (set defaults.agent to choose)`

### Requirement: Workspaces
A workspace SHALL be one checkout on one machine of the task's branch (for a review, of the
reviewed commit, detached), holding at most one agent and any number of terminals. A
workspace made for an agent SHALL take the agent's name; one made without an agent SHALL be
named `me` (then `me-2`, …). The first workspace of a start task on a machine SHALL check out
the task branch, in the task's folder; a further workspace on that machine SHALL check out its
own local branch `<branch>+<workspace>` made from the task branch, in a folder
`<task>+<workspace>`. In every start workspace, a plain `git push` and `git pull` SHALL target
the task branch on the forge, without changing the push settings of the project's main
checkout. Every new workspace SHALL start with one terminal, `term-1`, running
`defaults.terminal` when set and a login shell otherwise.

#### Scenario: Second workspace on the laptop
- **WHEN** `fix-a/opencode` is on the laptop on `fix/a` and the user adds agent `claude` on the laptop
- **THEN** `fix-a/claude` is a worktree on branch `fix/a+claude` made from `fix/a`, and `git push` in it updates `fix/a` on the forge

#### Scenario: Plain pull in the first workspace
- **WHEN** a coworker pushed to `fix/a` and the agent in `fix-a/opencode` runs `git pull`
- **THEN** it gets the coworker's commits, not the base branch

#### Scenario: Before the first push
- **WHEN** `fix-a/opencode` on the laptop has two local commits, nothing is pushed, and the user adds agent `claude` on the laptop
- **THEN** `fix-a/claude` starts from those two commits, nothing is pushed, and both rows show `not pushed`

#### Scenario: Review workspaces
- **WHEN** a review task has two agents on the laptop
- **THEN** both workspaces are detached checkouts of the reviewed commit

### Requirement: Workspaces on other machines
A workspace on a machine other than the ones holding the task's commits SHALL check out the
task branch from the forge. When the branch is not on the forge yet, fleet SHALL ask to push
it from the one workspace that has commits beyond base, and MUST refuse and list the
workspaces when several have diverged; with no commits beyond base the workspace SHALL start
from the base branch.

#### Scenario: Sandbox workspace before the first push
- **WHEN** `fix-a/opencode` on the laptop has unpushed commits and the user adds an agent on `instabox`
- **THEN** fleet asks `push fix/a from fix-a/opencode first? [Y/n]`, and on yes the sandbox workspace checks out the pushed branch

### Requirement: Push guard rails
Every start workspace SHALL refuse, before anything reaches the forge, a push of a ref whose
name contains `+` and a non-fast-forward push to the task branch, unless
`FLEET_ALLOW_FORCE=1` is set; the project's own pre-push hook SHALL still run. When a
workspace's checkout is no longer on its recorded branch, its row SHALL name the branch it is
on, and close SHALL consider that branch's commits too.

#### Scenario: Force push after a rebase
- **WHEN** the agent in `fix-a/claude` rebases and runs `git push --force`
- **THEN** the push is refused with `fleet: force push to fix/a refused (set FLEET_ALLOW_FORCE=1 to override)`

#### Scenario: Agent opens a second MR
- **WHEN** the agent in `fix-a/claude` runs `git push -u origin HEAD`
- **THEN** the push of `fix/a+claude` is refused and nothing is published

### Requirement: Sharing work between workspaces
`fleet pull <workspace>` SHALL merge the task branch from the forge into the workspace;
`--from <other workspace>` SHALL merge that workspace's commits instead, directly when both
are on one machine and, after asking to push the other workspace, through the forge
otherwise. `fleet pull` MUST refuse a workspace with uncommitted files and SHALL ask first when
its agent is working. `fleet push <workspace>` SHALL push the workspace to the task branch.
`fleet diff <workspace>` SHALL show the workspace's changes against the base branch. After a
pull or push, and when fleet sees a workspace's commits reach the task branch, the task's other
running agents SHALL receive a note naming the commits.

#### Scenario: Take the tester's fix on the same machine
- **WHEN** `fix-a/claude` committed a fix on the laptop and the user runs `fleet pull fix-a/me --from claude`
- **THEN** `fix-a/me` gets the commit and nothing is pushed

#### Scenario: Builder hears about the fix
- **WHEN** `fix-a/claude` on the laptop pushes one commit to `fix/a`
- **THEN** `fix-a/opencode` receives a note naming that commit and asking it to pull before building on it

### Requirement: Addresses
Every task, workspace, agent and terminal SHALL have one address, the same in every client:
`<task>`, `<task>/<workspace>`, and `<task>/<workspace>/<terminal>`. For `send`, `model`,
`term add`, `diff`, `pull` and `push`, a task address SHALL mean its only agent and MUST fail,
listing the candidates, when it has several; `attach` SHALL pick its most urgent agent. A
workspace address SHALL mean its agent for `stop`, `restart`, `model` and `send`, and the whole
workspace for `close`. A task address SHALL mean every agent and terminal for `stop` and
`restart`, and the whole task for `close`. Prefixes SHALL be accepted only by read verbs and
`attach`. An old name of a task SHALL resolve, with a hint naming the current one. Every
question a verb asks SHALL be answerable ahead with `--yes`.

#### Scenario: One agent, short address
- **WHEN** `fix-a` has only the agent `opencode` and the user runs `fleet send fix-a "go on"`
- **THEN** the message goes to `fix-a/opencode`

#### Scenario: Ambiguous
- **WHEN** `fix-a` has agents `opencode` and `claude` and the user runs `fleet send fix-a "go on"`
- **THEN** the command fails and lists `fix-a/opencode` and `fix-a/claude`

#### Scenario: Stop an agent, keep its terminal
- **WHEN** the user runs `fleet stop fix-a/opencode` while `fix-a/opencode/term-1` runs a dev server
- **THEN** the agent stops and the dev server keeps running

#### Scenario: Prefix not accepted for close
- **WHEN** the user runs `fleet close fix-`
- **THEN** the command fails and lists the open tasks starting with `fix-`

### Requirement: Command grammar
The CLI SHALL offer `fleet new [preset] [prompt…]`, reading the first word as a preset only
when it is exactly a preset's name (`-p <preset>` forces it), with today's start options
(`-m`, `-f`, `--project`, `--base`, `--skill`, `--no-skills`, `--no-attach`) and `--name`,
`--machine`, `--agent`, `--model`, `--mode`, `--context`; with no prompt it SHALL open
`$EDITOR`, and run in a terminal it SHALL attach, both as before. It SHALL offer `fleet agent
add <task>`; `fleet term add <address>` (`--mine`, `--machine`, `--name`, `--cmd`); `fleet ls`,
`fleet show`, `fleet attach`, `fleet send`, `fleet model` (`--list`), `fleet stop`,
`fleet restart`, `fleet close`, `fleet diff`, `fleet pull` and `fleet push` taking an address;
and `fleet task edit|rename|reopen|gc|adopt`. `fleet attach` with no address SHALL open the TUI
as before. For one release, `fleet task <preset> [name]`, `fleet start [name]`, `fleet agent
start|list|attach|send|stop|rename|diff|choices`, `fleet review start`, `fleet worktree
list|gc|close` and `fleet tmux list` SHALL keep working, an old positional name becoming
`--name`, and print one line naming the new command. `fleet status` SHALL keep its output for
the tmux status bar. Every read command SHALL accept `-j` for JSON.

#### Scenario: The shortest start
- **WHEN** the user runs `fleet new "fix the rate limiter off-by-one"`
- **THEN** a task starts with the default preset and the command prints its address

#### Scenario: A one-word prompt that is not a preset
- **WHEN** no preset is named `refactor` and the user runs `fleet new refactor`
- **THEN** a task starts with the default preset and the prompt `refactor`

#### Scenario: Old command with a name
- **WHEN** a script runs `fleet task bugfix fix-a -m "…"`
- **THEN** the task `fix-a` starts as with `fleet new bugfix --name fix-a -m "…"` and stderr shows `fleet: use fleet new bugfix --name fix-a`

#### Scenario: Your own terminal on the laptop
- **WHEN** `fix-a` runs only on `instabox-fix-a` and the user runs `fleet term add fix-a --mine --machine laptop`
- **THEN** a workspace `fix-a/me` is made on the laptop with `term-1`, and no agent is started

### Requirement: Stop and close
`stop` SHALL end what runs and keep every record and file; agents become `stopped`, and
`restart` starts agents and terminals again. `close` SHALL remove: a terminal ends and its
record closes; a workspace has its agent stopped, its processes ended, and its checkout and its
own local branch removed; a task has every workspace closed and its local task branch deleted
on each machine. fleet MUST NOT delete the branch on the forge. Before removing anything,
`close` SHALL show what it will do and MUST refuse, unless `--force` is given:
- a workspace with uncommitted files;
- when closing a task, a commit in neither the base branch nor the head of a merged review of
  the task's branch;
- when closing a workspace while its task stays open, a commit that is besides not on the
  forge task branch and not in an open workspace outside this close;
- an agent that is working or waiting on the user.

A workspace on a paused machine SHALL be woken to close it; on a gone machine its record SHALL
close with a warning. Closing a task's last workspace SHALL leave the task open and parked,
with its branch and review. `fleet task reopen <task> [--agent a] [--machine m]` SHALL give a
parked or closed task a new workspace from the forge branch, else its local branch, and MUST
refuse when neither exists or another open task has its name. `fleet task gc` SHALL close the
tasks whose review merged, after the same plan.

#### Scenario: Close one agent
- **WHEN** the user runs `fleet close fix-a/claude`, claude is idle and its commits are on the forge
- **THEN** claude stops, its terminals end, its checkout and `fix/a+claude` are removed, and `fix-a/opencode` is untouched

#### Scenario: Unpushed work held by two workspaces
- **WHEN** `fix-a/opencode` and `fix-a/claude` both hold commit `c1` that is not on the forge and the user runs `fleet close fix-a`
- **THEN** nothing is removed and the plan names `c1` in both workspaces

#### Scenario: Squash-merged task
- **WHEN** `!512` was squash-merged, the forge deleted `fix/a`, and the user runs `fleet close fix-a`
- **THEN** the task closes, the plan notes that the commits are in `!512`, and no forge branch is touched

#### Scenario: Close the last workspace
- **WHEN** `fix-a` has only `fix-a/opencode`, its work is pushed, and the user runs `fleet close fix-a/opencode`
- **THEN** the workspace closes, `fix-a` stays open with no workspace, and `fleet ls` shows it `▫ parked`

#### Scenario: Stop keeps everything
- **WHEN** the user runs `fleet stop fix-a`
- **THEN** every agent of `fix-a` is stopped, every terminal ends, every checkout stays, and `fleet restart fix-a` brings them back

### Requirement: Operations across machines
A name SHALL be reserved in the registry in the same transaction that records the new task,
workspace, agent or terminal, before any machine is touched. A rename or close step that
cannot reach a machine SHALL be recorded as pending on its record with its attempts and last
error, shown with it, and retried when the machine is next reached; nothing on other machines
SHALL wait for it.

#### Scenario: Two clients add an agent at once
- **WHEN** the TUI and the desktop both add a `claude` agent to `fix-a` at the same moment
- **THEN** one gets `fix-a/claude` and the other `fix-a/claude-2`

#### Scenario: Rename with a machine offline
- **WHEN** `wip-x7k2` has workspaces on the laptop and on an unreachable sandbox and is renamed `fix-limit`
- **THEN** the laptop side is renamed now, the sandbox workspace shows `pending: rename`, and it is renamed when the sandbox is next reached

### Requirement: Rename
`fleet task rename <task> <new>` SHALL rename the task and move every workspace's folder,
leaving a symlink at the old path. The branch of a start task SHALL be renamed in every
workspace only when every workspace is reachable and nothing is pushed; otherwise the branch
SHALL keep its name. The task's id SHALL not change. A rename requested by an agent on a cloud
machine SHALL be published by that machine and applied the next time fleet reads it.

#### Scenario: Rename before push
- **WHEN** `wip-x7k2` was never pushed, all its workspaces are reachable, and it is renamed `fix-limit`
- **THEN** its branch becomes `fix/limit`, its folders move and the old paths are symlinks

#### Scenario: Rename after push
- **WHEN** `wip-x7k2`'s branch `wip/x7k2` is on the forge and the task is renamed `fix-limit`
- **THEN** the task is `fix-limit`, its branch stays `wip/x7k2`, and `fleet attach wip-x7k2` still works with a hint

### Requirement: Status roll-up
An agent's state SHALL be needs-you (plan, question or permission), working, idle or stopped
(with its reason: by the user, or crashed with an exit status), overlaid by paused while its
machine is paused. A task's state SHALL be, first match wins: needs you when any agent needs
you; failed when its review's CI failed or it has conflicts; ready when every agent is idle or
stopped, every workspace (the user's included) is clean and pushed, and CI passed; merged when
its review merged; working when any agent works; idle when any agent is idle; parked when it
has no workspace; stopped otherwise. A saved status filter `dead` SHALL be read as `stopped`.
Every client SHALL show a task with that state's glyph and its number of agents.

#### Scenario: One agent asks
- **WHEN** `fix-a/opencode` is working and `fix-a/claude` asks a question
- **THEN** `fix-a` shows `?` and is listed under NEEDS YOU

#### Scenario: Only your workspace is left
- **WHEN** both agents of `fix-a` are stopped and `fix-a/me` is open with no review
- **THEN** `fix-a` shows `■ stopped`, not idle

### Requirement: Review tasks
An MR or PR SHALL have at most one open review task. Starting a review of an MR that already
has one SHALL re-review instead: each workspace SHALL move to the MR's new head and its agent
SHALL be told what changed since the commit that workspace last reviewed; a workspace with
uncommitted files SHALL be skipped and reported, never reset; a stopped agent SHALL get the
message when it is restarted. Another reviewer SHALL be added with `fleet agent add`. When the
open review task is parked (no open workspace), starting the review SHALL give it a new review
workspace detached at the MR's head, as a new review would, and keep the task; the task's
reviewed head SHALL change only once that workspace has started. A failed attach after the
review started SHALL be reported and SHALL NOT close the task.

#### Scenario: Re-review with two agents
- **WHEN** `review-512` has agents on the laptop and on `instabox-review-512`, new commits land on `!512`, and the user runs `fleet new review 512`
- **THEN** both workspaces move to the new head, both agents get the re-review message, and no second task is created

#### Scenario: A reviewer added later
- **WHEN** `review-512/opencode` last reviewed `a1` (it was skipped at `b2` for local edits), `review-512/claude` joined at `b2`, and the MR moves to `c3`
- **THEN** opencode is told what changed from `a1` to `c3` and claude what changed from `b2` to `c3`

#### Scenario: Review start on a parked review task
- **WHEN** every workspace of `review-1152` was closed (it is parked) and the user runs `fleet review start 1152`
- **THEN** `review-1152` gets one new workspace detached at the MR's current head with the review agent, no second task is created, and the task records the new head

#### Scenario: Attach fails after the review started
- **WHEN** `fleet review start 1152` starts the review agent and attaching to it fails (an ssh drop)
- **THEN** fleet reports the failed attach and `review-1152` stays open with its running workspace

### Requirement: Cloud sandboxes per task
A machine profile with one machine per task SHALL give each task one sandbox, made with its
first workspace on that profile, tagged with the task's id, found by that id (not by name)
for every later workspace of the task on that profile, and destroyed when the task's last
workspace on it closes. Its name SHALL be fixed at creation and cut to the provider's limit with
a short hash; clients SHALL show it with the task's current name. During a refresh fleet MUST
NOT run anything on a cloud machine; workspace process states and screen lines SHALL come from
what the machine publishes.

#### Scenario: Two agents on one sandbox
- **WHEN** `fix-a/opencode` runs on `instabox-fix-a` and the user adds `claude` with `--machine instabox`
- **THEN** `fix-a/claude` is made on `instabox-fix-a`, and closing `fix-a/claude` leaves the sandbox running

### Requirement: Untracked tasks and adopt
A git worktree or a directory with a running agent that no open task holds SHALL be listed as
an untracked task named after its folder, with its agents, marked untracked. `fleet task
adopt <path>` SHALL register it as a task with one workspace and its agents.

#### Scenario: Agent started by hand
- **WHEN** the user runs `opencode` in `~/src/scratch-api` outside fleet
- **THEN** an untracked task `scratch-api` lists that agent, and `fleet task adopt ~/src/scratch-api` makes it a task

### Requirement: Presets
The config key `presets.<name>` SHALL hold the recipes for starting a task (target project or
review, agent profile, mode, model, skills, instructions, machine profile, key). The key
`tasks` SHALL be read as an alias of `presets` for one release, with one warning per load;
`defaults.left_pane` SHALL be read as an alias of `defaults.terminal` likewise. A preset named
`edit`, `rename`, `reopen`, `gc` or `adopt` MUST be rejected at load with a message naming it.

#### Scenario: Old config
- **WHEN** `init.lua` defines `tasks = { bugfix = { key = "b" } }`
- **THEN** `bugfix` works as a preset and the config load warns once to rename `tasks` to `presets`

#### Scenario: Reserved name
- **WHEN** `init.lua` defines `presets = { gc = { … } }`
- **THEN** the config load fails with `preset name "gc" is reserved`

### Requirement: Registry migration
On first use, a registry without the new format SHALL be migrated once: fleet SHALL stop a
running server of the old version, write a consistent backup `fleet.db.bak-0.3`, and in one
transaction turn every old task row into one task, one workspace (named after the old row's
harness, at the same path), one agent (profile = that harness when such a profile exists, else
`defaults.agent`) and one terminal `term-1`, set the old rows aside where the old version does
not read them, and mark the registry as migrated. A migrated registry SHALL not be migrated
again. A workspace made before this change SHALL keep its host session and its two panes, read
as `term-1` (the left pane) and its agent (the right pane), until it is closed.

#### Scenario: Upgrade with open tasks
- **WHEN** the user upgrades with `fix-a` open (session `fix-a`, two panes, opencode on the right)
- **THEN** `fleet ls` shows `fix-a/opencode` with `term-1`, `fleet attach fix-a/opencode/term-1` shows the left pane, and `fleet.db.bak-0.3` exists

#### Scenario: Second start after upgrade
- **WHEN** fleet opens the migrated registry again
- **THEN** no row is added or changed and no new backup is written
