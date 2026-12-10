# Design: task hierarchy

Source: the approved plan of 2026-12-07 (`refactor/topic-hierarchy`). The requester decided:
the word *task*; a task spans machines; one workspace per agent; no harness switch inside an
agent, model switch allowed; design only in this change. Everything marked **(added)** was
decided while writing this design, after an adversarial review, to make the model hold
together; each says what it replaced. Tags: **[code-read]** read at `df18dc6`, **[LOCAL]**
run on the author's laptop (git 2.50.1, tmux 3.7c, opencode and claude CLIs), **[DOCS]**
vendor docs.

## Context

Today one registry row (`registry::Task`, `crates/fleet-core/src/registry.rs:10-36`) is at
once the task, the worktree, the tmux session (two panes: a shell, the agent) and the agent.
Its slug is the task name, the tmux session, the worktree folder and the branch. The server
joins agents and panes onto worktrees by directory prefix and process ancestry
(`join.rs:23-62`), and what the UIs call a task is a worktree with things joined onto it
(`OverviewRow`, `model.rs:305-315`).

The requester's goals, in their words: "work from anywhere and connect to everything, from my
local computer, from the cloud sandbox"; on the left all the tasks, on the right Overview
("everything that helps me understand what's going on"), Plan, Agent, Terminal; "multiple
agents and multiple terminals" on one task; "a terminal next to the agent, so whatever the
agent changes I can verify"; "from my computer or my phone I can just create a new task, by
default it chooses some machines, I could switch"; "switch the model" mid-way; "another
agent on the same branch testing things, with context over only this project and branch";
don't recreate tmux; later a hosted service and a phone app, while the open-source CLI works
alone.

## Goals / Non-Goals

**Goals**
- A model a new user gets in a minute: six nouns, one address per thing, one meaning per verb.
- Many agents and terminals per task, on the laptop and on sandboxes, with no git surprises.
- An agent survives a crash, a machine pause and a model change.
- Nothing fleet did not start disappears from view.
- Nothing here blocks a per-machine node, a write API, a hosted hub or a phone app.

**Non-Goals (follow-ups at the end)**: the node and streaming terminals; the write API; the
hosted hub and phone app; a native conversation view; switching an agent's harness;
splitting a task into a side branch.

## The model in one minute

```
project  monid-services
 └─ task  fix-rate-limit                       branch fix/rate-limit · MR !512 · "fix the limiter off-by-one"
     ├─ opencode  ☁ instabox-fix-rate-limit    an agent, in its own workspace (its checkout of the branch)
     │   ├─ term-1                              terminals next to it see its files
     │   └─ term-2
     ├─ claude    ▣ laptop                     a second agent, own workspace, testing
     │   └─ term-1
     └─ me        ▣ laptop                     your own workspace, no agent
         └─ term-1
```

| Noun | What it is |
|---|---|
| **project** | a repo |
| **task** | what you are doing: one branch (or one review), a title, the prompt you started with, context every agent gets |
| **agent** | an AI working on the task, on one harness (opencode, claude, codex), in its own workspace. You can change its model; it keeps the conversation |
| **workspace** | one checkout of the task's branch on one machine: an agent's, or yours (`me`). Its terminals see its files |
| **terminal** | a shell in a workspace |
| **machine** | where a workspace lives: your laptop or a cloud sandbox |

Workspaces of one task share work through git: on one machine instantly through local
branches (`fleet pull fix-rate-limit/me --from claude`), across machines through the forge.

**Addresses** are paths, the same in every client:

| Address | Is |
|---|---|
| `fix-rate-limit` | the task |
| `fix-rate-limit/opencode` | the workspace `opencode` and its agent |
| `fix-rate-limit/me` | your workspace (no agent) |
| `fix-rate-limit/opencode/term-2` | a terminal |

The same word means the same thing in the CLI, the TUI, the desktop, the API and the brief
agents read. The words session, window, pane, slug and worktree no longer appear outside the
host adapter, the Machines view's "other sessions", and git output.

## Decisions

### D1. "Task" is the thing you work on; config recipes become "presets"

The registry row, `fleet task`, `Space t` and "close the task" already call the unit of work a
task; the config recipes (`tasks.<name>`, `config/mod.rs:4-15`) took the same word for
something with no state. They become **presets** (`presets.<name>`). `tasks` is read as an
alias for one release, with one warning per load. While the old form `fleet task <preset>`
is accepted, a preset named like a `fleet task` verb (`edit`, `rename`, `reopen`, `gc`,
`adopt`) would be ambiguous, so such names are rejected at load. (`review` is a shipped
preset and stays.)

### D2. A task spans machines through workspaces

A process must run where its files are; the branch, prompt and review are on no machine. So a
task has 0..N **workspaces**, each one checkout on one machine. Starting on a sandbox and
later adding an agent, or your own workspace, on the laptop is one command.

Rejected: one machine per task with a later `move` (two machines on one branch impossible);
agents choosing machines with no workspace record (close, gc and "where are my files" have
nothing to act on).

### D3. One workspace per agent

Decided by the requester. `fleet agent add` makes a workspace for the agent. Terminals belong
to a workspace, so a terminal sits next to exactly one agent (or in yours) and sees exactly
those files. Two agents never edit the same files at the same time.

### D4. Every workspace has its own local branch that pushes to the task's branch (added)

*Replaces: a second checkout as `git clone --reference` (review found: clones are invisible to
discovery, need the branch on the forge first, and borrowed objects can be pruned by
`gc --auto` in the main clone).*

git refuses a second worktree of a branch that is already checked out (git-worktree(1)
[LOCAL]). So the first workspace of a task on a machine checks out the task branch itself
(`fix/rate-limit`), and every further workspace on that machine is a worktree on its own
local branch `<branch>+<workspace>` (`fix/rate-limit+claude`).

Every workspace, the first included, is set up the same way, so plain `git push` and
`git pull` mean "the task branch on the forge" everywhere. (*Added after the second review:
today the first worktree is made from `origin/<base>` and tracks it, `cmd/start.rs:173`, so a
plain `git pull` there merges main and a plain `git push` fails under git's default
`push.default=simple`.*)

```
git worktree add --no-track -b fix/rate-limit+claude <dir> <start>
git -C <dir> config extensions.worktreeConfig true          # once per clone
git -C <dir> config --worktree push.default upstream
git -C <dir> config branch.fix/rate-limit+claude.remote origin
git -C <dir> config branch.fix/rate-limit+claude.merge refs/heads/fix/rate-limit
git -C <dir> config --worktree core.hooksPath <fleet hooks dir>   # D4b
```

`<start>` is `origin/<base>` for a new task, the task branch for a further workspace.
Checked [LOCAL] in a scratch repo: the second workspace is created before anything is pushed;
a plain `git push` there creates or updates `origin fix/rate-limit`; a plain `git pull` pulls
it; the main clone's own `push.default` is untouched; the first workspace can
`git merge fix/rate-limit+claude` with no forge round trip, because worktrees of one clone share
refs; `git worktree list` shows both. `+` is valid in ref names (`git check-ref-format`).
`extensions.worktreeConfig` is set in the clone's shared config; git asks that `core.bare` and
`core.worktree` then live per worktree, which holds for a normal clone (`core.bare=false`, no
`core.worktree`). Whether libgit2-based tools (IDEs) read such a clone is to be checked in
phase 1.

Before the first push the forge branch does not exist, so git reports "upstream is gone".
fleet therefore shows ahead/behind against the forge task branch when it exists and otherwise
"not pushed, N commits on base"; and between two workspaces on one machine it shows how many
of the other's commits each lacks. The brief tells agents how to take a sibling's commits on
the same machine (`git merge fix/rate-limit+claude`, or `fleet pull --from claude`).

Across machines, a workspace on another machine checks out the forge branch. If the branch is
not on the forge yet, fleet asks to push it from the single workspace that has commits, and
refuses and lists them when several workspaces have diverged; with no commits beyond base the
new workspace starts from base.

### D4b. Guard rails on push (added)

Agents run `git push --force` after a rebase, `git push -u origin HEAD`, or `gh pr create` /
`glab mr create`; from a `+` workspace these would overwrite the task branch, or publish
`fix/rate-limit+claude` and open a second MR. Each workspace gets a fleet `pre-push` hook
(per-worktree `core.hooksPath`) that first runs the project's own `pre-push` hook, if any, and
then refuses pushing any ref containing `+` and any non-fast-forward to the task branch,
unless `FLEET_ALLOW_FORCE=1`. The brief says the same in words. When a workspace's HEAD is no
longer on its recorded branch (the agent ran `git checkout -b x`), its row says "on branch x",
and close counts the commits of HEAD as well as of the recorded branch.

Review tasks check out the reviewed commit detached; detached worktrees of one commit are
allowed, so they need none of this.

Rejected: `git worktree add --force` on the same branch (a commit in one checkout moves the
branch under the other; unsafe by git's own docs); a child branch per agent that you merge by
hand (not "the same branch").

### D5. An agent is a conversation on one harness; changing the model resumes it (amended)

Decided by the requester: no harness switch, model switch allowed. The agent row records
`harness`, `model`, `mode` and `conversation_id` (the harness's own id). A live process is a
**run** of the agent, discovered every tick and joined to the row, never stored. With no run
the agent is `stopped` and can be restarted.

*Amended: the first draft said opencode switches model live through `send --model`. The code
says otherwise: an override applies to one message and "must not become the session's last
agent/model" (`assets/fleet.ts:47-49`), and the toast reads "your own next message uses the
TUI's selection" (`assets/fleet.ts:130`).* So there is one path for every harness:

| Harness | Resume a conversation on a model | Source |
|---|---|---|
| opencode | `opencode --session <id> --model provider/model` | `opencode --help` [LOCAL] |
| claude | `claude --resume <id> --model <m>` | `claude --help` [LOCAL] |
| codex | `codex resume <id> --model <m>` | [DOCS, not run: not installed] |

`fleet model <agent> <model>` (and the model control in the UIs) records the model and
restarts the run with `LaunchSpec { resume: Some(conversation_id), model }`, asking first when
the agent is working. `fleet send --model` stays what it is today: a one-message override.
When the user picks a model inside the harness's own TUI, the run's reported model
(`AgentRow.model`) is shown and the next `fleet model` or restart writes it to the row;
the row never overrides a running harness.

When the harness no longer has the conversation, restart fails and says so; the user adds a
fresh agent.

### D6. Processes live in tmux behind an interface; clients will reach them through a node

Two jobs: **hosting** keeps agents and shells alive with nobody watching; **transport** lets a
client see and type into them. tmux does hosting well on every machine (fleet already
installs it on sandboxes when missing, `machines/remote.rs:193`). It cannot do transport for a
phone or a hosted service (no ssh certificate, no `tmux` binary there).

This change does hosting: a `ProcessHost` interface with one tmux implementation.
- One tmux session per workspace, `<task>+<workspace>` with `.` and `:` replaced by `_`, its
  name stored on the workspace row (`host`) and never derived again, so a rename that could not
  reach a machine breaks nothing.
- One window per agent (`agent`) and per terminal (`term-1`, …), `status off`.
- Every viewer attaches through its **own grouped session** (`tmux new-session -t <ws> -s
  <ws>~<viewer>` with `destroy-unattached on`, then `select-window`): sessions in a group share
  windows but each has its own current window (tmux(1), new-session `-t` [LOCAL]), so an
  Agents tab and a Terminals tab on one workspace, or the TUI and the app, never switch each
  other's view. *Added after review: with one shared session they would.*
- The agent window keeps `remain-on-exit on`, so a crashed agent's last screen stays readable,
  and the exit status is recorded (a crash is shown and notified as `stopped: crashed (exit
  1)`, a user stop as `stopped`). `spawn` does nothing only while the named process is alive;
  a dead one is respawned in place (`respawn-window -k`), which is how restart works.
- Viewer sessions are named `<group>~<viewer>`, use `window-size latest` so the last active
  viewer sets the size, and are hidden from "other sessions" and `fleet ls --host`.
- Sessions made before this change have one window with two panes. The adapter reads pane
  `.0` as `term-1` and `.1` as `agent`; viewing one selects and zooms its pane; restart
  respawns the pane (`respawn-pane -k`); new terminals become new windows.
- On a cloud machine the laptop never runs a command during a refresh (it would wake a paused
  sandbox, `add-remote-machines` design Q3). The sandbox's publisher adds each workspace's
  process states and the agent's last screen line to the metadata it already publishes; a
  process is told its workspace id at launch (`FLEET_WORKSPACE`). A view of a paused sandbox's
  process shows "paused, open to wake" and attaches only when the user clicks.

```rust
// crates/fleet-core/src/hosts/interfaces/mod.rs (proposed)
pub struct HostRef { pub machine: MachineRef, pub group: String }   // group = the tmux session

#[async_trait]
pub trait ProcessHost: Send + Sync {
    async fn ensure(&self, at: &HostRef, cwd: &Path) -> Result<()>;
    /// Idempotent by name. `None` runs a login shell.
    async fn spawn(&self, at: &HostRef, name: &str, cwd: &Path, command: Option<&str>) -> Result<()>;
    async fn send_text(&self, at: &HostRef, name: &str, text: &str) -> Result<()>;
    /// One process, or the whole group.
    async fn kill(&self, at: &HostRef, name: Option<&str>) -> Result<()>;
    async fn rename(&self, at: &HostRef, to: &str) -> Result<()>;
    /// The last `lines` of a process's screen (Overview previews, a phone later).
    async fn capture(&self, at: &HostRef, name: &str, lines: u32) -> Result<String>;
    /// argv a local terminal runs to view `name` as `viewer` (local tmux, or ssh + tmux).
    fn attach_argv(&self, at: &HostRef, name: &str, viewer: &str) -> Vec<String>;
    /// Everything on the machine: fleet's processes (alive or exited, with pid) and other sessions.
    async fn list(&self, machine: &MachineRef) -> Result<Vec<HostProcess>>;
}
```

The next change, `fleet-node`, puts a node on every machine that owns its workspaces through
this interface and streams each process with tmux control mode (`tmux -C`: tmux sends
`%output <pane> <bytes>` and takes commands, tmux(1) CONTROL MODE [LOCAL]; iTerm2's tmux
integration uses the same protocol) over `WS /v1/terminals/{key}`, dialing out to a hub (the
laptop's server standalone, a hosted service later). tmux keeps processes alive across node
restarts; any ssh shell can still `tmux attach`.

Rejected: a fleet-owned PTY host without tmux (recreates tmux; a node crash or upgrade kills
every agent); harness-native servers (`opencode serve` only; terminals still need a host);
ssh + tmux attach forever (cannot reach a phone or a hosted service).

### D7. Records have ids; names are labels (added)

*Replaces: keys built from names (review found: rename changes every key, and a reused name
inherits an old key).*

Every task, workspace, agent and terminal has a short random **id** with a prefix per kind
(`t_` task, `w_` workspace, `a_` agent, `x_` terminal, e.g. `t_7k2x9q`), created once, never
reused. API keys,
UI selection, folds and notification links use ids, so a rename changes nothing for a client.
Addresses (names) are how people type; they resolve to ids, and only open records' names
must be unique. Closed records keep their names for history.

| Thing | Key | Example |
|---|---|---|
| Task | `task:<id>` | `task:t_7k2x9q` |
| Workspace | `ws:<id>` | `ws:w_3fa81c` |
| Agent fleet started | `agent:<id>` | `agent:a_91bd2e` |
| Terminal | `term:<id>` | `term:x_c40e7a` |
| Untracked agent process | `agent:<machine>:<pid>` (unchanged) | `agent:local:48213` |
| Untracked task | `task:<machine>:<path>` | `task:local:/Users/me/src/scratch-api` |
| Machine, review, pane, worktree | unchanged (`lists.rs:132-146`) | `instabox:box_123` |

Ids are random rather than sequential so a laptop, a node and a hub can create them without
asking each other.

### D8. One grammar for the CLI (added)

*Replaces: verbs grown per noun (`fleet task <preset>`, `fleet agent start`, `fleet start`,
`fleet close`, `fleet worktree close`, `fleet tmux list`).*

**Creating** uses nouns; **everything else** takes an address.

| Command | Does |
|---|---|
| `fleet new [preset] [prompt…]` with today's start options (`-m`, `-f`, `--project`, `--base`, `--skill`, `--no-skills`, `--no-attach`) plus `--name`, `--machine`, `--agent`, `--model`, `--mode`, `--context`, `-p <preset>` | a task, its first workspace, `term-1` and agent. The first word is a preset only when it is exactly a preset's name (`-p` forces it). `fleet new "fix the limiter"` uses the default preset (`defaults.preset`). `fleet new review 512` uses the review preset on `!512`. No prompt opens `$EDITOR`, and it attaches when run in a terminal, both as today |
| `fleet agent add <task> [--agent] [--model] [--mode] [--prompt] [--machine] [--name]` | an agent in a new workspace |
| `fleet term add <address> [--mine] [--machine] [--name] [--cmd]` | a terminal. On a workspace: there. On a task: next to its only agent; `--mine` in your workspace on `--machine` (default the task's machine), created if missing |
| `fleet ls [address]` / `fleet show <address>` | the tree / the Overview as text; `-j` for JSON |
| `fleet attach <address>` | view an agent or terminal; `fleet attach` alone opens the TUI, as today (`cli.rs:38-40`) |
| `fleet send <agent> "text" [--model] [--mode]` | a message; `--model` for that message only |
| `fleet model <agent> <model>` / `fleet model <agent> --list` | change the model: resume the conversation on it (D5) / list the harness's models |
| `fleet stop <address>` / `fleet restart <address> [--mode]` | end the runs, keep everything / start them again, same conversations |
| `fleet close <address> [--force]` | remove: a terminal, a workspace (its agent, terminals, checkout), or a task. Shows the plan first |
| `fleet diff <workspace>` / `fleet pull <workspace> [--from <workspace>]` / `fleet push <workspace>` | what it changed against base / take another workspace's or the forge's commits / push |
| `fleet task edit <task> [--title] [--context]` / `rename` / `reopen` / `gc` / `adopt <path>` | task-level verbs |
| `fleet review list`, `fleet machine …`, `fleet server …`, `fleet config`, `fleet setup`, `fleet keys` | unchanged |

**How an address resolves.**
- A task address, for verbs about one agent or workspace (`send`, `model`, `term add`,
  `diff`, `pull`, `push`), means its only agent; with several, the verb fails and lists them.
  `attach` instead picks the most urgent agent, because looking is harmless.
- A workspace address (`fix-a/opencode`) means its agent for `stop`, `restart`, `model` and
  `send`, so stopping an agent leaves its terminals running for you; `close` on it removes the
  whole workspace.
- A task address for `stop` and `restart` means every agent and terminal; for `close`, the
  whole task.
- Prefixes are accepted only by reads and `attach`; every other verb needs exact names.
- Questions (`close` plans, restarting a working agent) can be answered ahead with `--yes`.

**Old commands**, each working for one release with a one-line hint:

| Old | New |
|---|---|
| `fleet task <preset> [name] …` / `fleet start [name] …` / `fleet agent start [name] …` | `fleet new <preset> --name <name> …` (the old positional name becomes `--name`) |
| `fleet agent choices` | `fleet model <agent> --list` |
| `fleet status` | `fleet ls` (`fleet status` stays for the tmux status bar, reading the same data) |
| `fleet agent list` | `fleet ls --agents` |
| `fleet agent attach|send|stop|rename|diff <name>` | `fleet attach|send|stop|task rename|diff <address>` |
| `fleet close <name>` / `fleet worktree close` | `fleet close <address>` |
| `fleet worktree list` / `fleet worktree gc` | `fleet ls --workspaces` / `fleet task gc` |
| `fleet tmux list` | `fleet ls --host` |
| `fleet review start <id>` | `fleet new review <id>` (both work) |

Every verb maps to one REST resource for the later write API (`POST /v1/tasks`,
`POST /v1/tasks/{id}/agents`, `POST /v1/workspaces/{id}/terminals`,
`POST /v1/agents/{id}/model`, `DELETE /v1/{kind}/{id}`), so a phone gets the same verbs.

### D9. stop and close mean the same on every noun (added)

- **stop** ends what runs and keeps everything. Agents become `stopped` and restartable;
  a terminal ends and `restart` starts it again. On a workspace address it is the agent only
  (D8); on a task, every agent and terminal.
- **close** removes. A terminal ends and its row closes. A workspace: its agent stops, its host
  group ends, its checkout and its own local branch go. A task: every workspace, then the
  local task branch on each machine when it is safe. fleet never deletes the forge branch;
  that is the forge's "delete source branch" on merge, as today.
- Before closing, fleet shows the plan, as today (`cmd/close.rs`), and **refuses**:
  - a workspace with uncommitted files;
  - closing a **task**: a commit in neither the base branch nor the head of a merged review of
    this branch, exactly today's rule (`Blocker::Unmerged`, `close.rs:59-64`; a squash merge
    is covered by the test `merged_review_containing_the_commits_is_a_note_not_a_blocker`);
  - closing **one workspace** while the task stays open: a commit that, besides that, is not
    on the forge task branch and not in an open workspace **outside this close**. (*Added after
    review: counting workspaces closed together as each other's backup would lose work.*);
  - an agent that is working or waiting on you (today's busy check, `close.rs:1093-1098`).

  `--force` overrides all three.
- A workspace on a paused machine is woken to close it; on a gone machine its row closes with
  a warning.
- Closing a task's last workspace leaves the task open and **parked**: no machine, no cost,
  branch and MR intact, shown with `▫`. (*Replaces: closing the last workspace closed the task,
  which made "close the old agent, add one on another harness" end the task.*) `fleet close
  <task>` closes it. `fleet task reopen <task> [--agent] [--machine]` gives a parked or closed
  task a new workspace (from the forge branch, else the local one, else refused) and, with
  `--agent`, an agent; it is refused when another open task has the name.
- `fleet task gc` lists tasks whose review merged and closes them after the same plan, as
  `fleet worktree gc` does today.

### D10. One open task per review; starting it again re-reviews (added)

Today a second `fleet review start` on an MR re-reviews in the same worktree
(`cmd/review.rs:146-160`). Kept: an MR has at most one open review task. Starting it again
moves each of its workspaces to the new head and tells each agent what changed since **its
own** last reviewed commit (stored per workspace, `reviewed_sha`); a workspace with
uncommitted files is skipped and reported, never reset; a stopped agent gets the message when
it is restarted. A second reviewer is `fleet agent add review-512`.

### D11. Every agent gets the task brief and hears about coworkers (added)

"Context over only this project and branch." Today fleet sends `defaults.system` (fleet's
own rules, with placeholders for the task's facts) first to every agent
(`cmd/prompt.rs`). That stays; the task's facts move into a **brief**, a config template
(`defaults.brief`, with a review variant) filled from the task:

```
Task fix-rate-limit in monid-services: branch fix/rate-limit (base main), MR !512.
Goal: Fix the rate limiter off-by-one in the token bucket.
Context: Linear MON-123. Docker is needed for the integration tests.
You are claude on laptop, in your own checkout on local branch fix/rate-limit+claude.
Plain git push and git pull use fix/rate-limit on the forge. Never force-push, never push
another branch, never open an MR: the task has one.
Also on this task: opencode on instabox-fix-rate-limit.
To take a coworker's commits on this machine: git merge <their branch>. On another machine:
they push, you git pull.
<your prompt>
```

The review variant says the checkout is detached at the reviewed commit and that findings go
to the review, not to a push.

Agents hear about each other as things happen, in one short note each, to every other
running agent of the task:
- an agent joins or leaves: `claude joined on laptop`;
- a workspace's commits reach the forge task branch or a sibling (seen by fleet after its
  `fleet push`/`fleet pull`, or on the next refresh): `claude pushed 2 commits to
  fix/rate-limit (c2 fix the off-by-one in refill); pull before building on them`.

The stored brief hash covers only the stable part (goal, context, branch, review link), so a
restart resends the brief only when that changed; coworkers come from notes.

### D12. Status rolls up from agents; MR verdicts stay at task level (amended)

*Amended after review: the first draft rolled up `failed`, `ready` and `merged`, which are MR
verdicts, not agent states.*

An agent's state is one of needs-you (plan, question, permission), working, idle, stopped,
plus the paused overlay of its machine. A task's agent state is the most urgent of its
agents' (needs you > working > idle > stopped). The task's overall state is today's rule
(`status::overall`, `status.rs:9-44`) applied to the task: needs you; else MR failed; else
ready (every agent idle or stopped, every workspace, yours included, clean and pushed, CI
passed); else merged; else working or idle from the agents; else **parked** (no workspaces)
or **stopped**. Workspaces without an agent do not count toward working or idle. The task row
shows that glyph and its number of agents. A saved status filter of `dead` (today's word) is
read as `stopped`.

### D13. Nothing disappears (added)

- A git worktree or directory with a running agent that no open task holds is an **untracked
  task** named after its folder; `fleet task adopt <path>` registers it.
- An agent process in a task's workspace that no agent row holds is listed under the task as
  untracked.
- tmux sessions fleet did not create stay on their machine in the Machines view, under "other
  sessions" (`panes` list, unchanged).

### D14. Zero configuration to the first task (added)

"I can just create a new task, by default it's going to choose some machines, I don't have to
do anything." Today a fresh install cannot start a task: `defaults.agent` is `nil -- REQUIRED`
(`config/default/defaults/mod.lua:2`). After this change:
- `defaults.preset = "start"` names the preset `fleet new` uses without one.
- With `defaults.agent` unset, fleet uses the first harness it finds on `PATH` (opencode,
  claude, codex, in that order), prints which one and how to pin it, and keeps working.
- `defaults.machine` stays `laptop`, so nothing costs money until a profile says otherwise.
- The project is the one containing the current directory, as today; outside any project,
  `fleet new` asks to add the current repo (`fleet project add`) instead of failing.

So `fleet new "fix the limiter"` in a fresh clone works with no `init.lua`.

### D15. Sharing work between workspaces (added)

`fleet pull <workspace> [--from <other>]` merges the forge task branch, or another
workspace's commits: directly on one machine (a local branch merge), and across machines
after asking to push the other workspace. It refuses a workspace with uncommitted files, and
asks first when that workspace's agent is working, because merging under a working agent
changes files it is editing. `fleet push <workspace>` pushes to the task branch. After either,
the task's other running agents get the D11 note. `fleet diff <workspace>` shows the changes
against base (today's `fleet agent diff`, which opens nvim in the workspace's host group).

## Records

```mermaid
erDiagram
    PROJECT ||--o{ TASK : has
    TASK ||--o{ WORKSPACE : has
    MACHINE ||--o{ WORKSPACE : hosts
    WORKSPACE ||--o| AGENT : "holds at most one"
    WORKSPACE ||--o{ TERMINAL : holds
    AGENT ||--o{ RUN : "live only"
    TASK }o--o| REVIEW : about
```

| Table | Columns | Why |
|---|---|---|
| `tasks` | `id`, `name`, `old_names`, `project`, `kind` (`start`, `review`), `branch`, `base`, `title`, `prompt`, `context`, `preset`, `machine` (default profile for new workspaces), `review_source`, `review_id`, `head_sha` (the MR head last fetched), `created_at`, `closed_at` | what is being done |
| `workspaces` | `id`, `task_id`, `name`, `machine` (profile), `machine_id`, `path`, `old_paths`, `local_branch`, `host`, `reviewed_sha` (review tasks), `created_at`, `closed_at` | where files are; `local_branch` is the task branch or `<branch>+<name>` (D4) |
| `agents` | `id`, `task_id`, `workspace_id`, `name`, `harness`, `profile`, `model`, `mode`, `conversation_id`, `port`, `prompt`, `brief_sha`, `created_at`, `closed_at` | the conversation |
| `terminals` | `id`, `workspace_id`, `name`, `command`, `created_at`, `closed_at` | sandbox terminals are not listed live (the laptop never execs during refresh, `add-remote-machines` design Q3), so a row is the only way to show them |
| `pending` | `id`, `record_id`, `machine_id`, `kind`, `args`, `attempts`, `last_error`, `created_at` | a step of a multi-machine rename or close that could not run; retried when the machine is next reached, shown on the record until done |

Workspace and agent are separate rows: a workspace may have no agent (yours), and the agent's
record outlives its runs. Names are reserved in the same transaction that inserts the row,
before any machine is touched, so two clients adding `fix-a/claude` at once get `claude` and
`claude-2`, never the same name.

**Joining runs.** Each tick a discovered process (`AgentRow`) is joined to an agent row first
by the host: the process tree under the workspace's `agent` window (as `join.rs:49-62` does
with panes today); then by machine, workspace path and harness; then by `conversation_id` or
`port`. The first match fills `conversation_id` when the row has none. Unmatched processes are
untracked (D13). Host fields (`pane_target`) are dropped from the run before it leaves the
server.

**Terminals** have a state from the host: `running` or `exited` (with its exit status).

**Folders.** The first workspace of a task on a machine keeps today's folder,
`<worktrees dir>/<project>/<task>` (`/data/home/src/wt/<task>` on a sandbox); further ones are
`<task>+<workspace>` next to it. Rename moves them and leaves a symlink at the old path,
because running agents keep absolute paths (today's rule, `cmd/rename.rs`).

**Machines.** `per_task` cloud profiles create one sandbox per task, named once at creation,
`<profile>-<task name then>` (cut to the provider's limit with a short hash; today it cuts at
63 characters, `machines/remote.rs:416-420`), and tagged with the task id in its metadata
(`fleet.task`). All workspaces of the task on that profile share it: `acquire` finds it by task
id, not by name, instead of failing as it does today (`remote.rs:385-392`). It is destroyed
when the task's last workspace on it closes (today one close destroys it,
`cmd/remote_task.rs:193-196`). Its name never changes; the UIs show it with the task's current
name. A sandbox publishes one metadata entry per workspace, `fleet.w.<workspace id>` (process
states, last screen line, a requested rename), instead of `fleet.t.<slug>`; the laptop reads
both during the transition.

**Renames requested on a sandbox.** An agent renames its task by running `fleet task rename`
(the kick-off text asks a `wip-` task's first agent to, `cmd/prompt.rs:82-86`). On a sandbox
there is no registry, so the sandbox's fleet records the request in its published metadata
and the laptop applies it on its next read. The branch is renamed only when every workspace of
the task is reachable and nothing is pushed; otherwise the task is renamed and the branch keeps
its name. An old address still resolves, with a hint naming the new one.

**`pending`** rows have a kind (`rename`, `close`), the step's arguments, an attempt count and
the last error.

## Lifecycle (agent)

```mermaid
stateDiagram-v2
    [*] --> working: fleet new, fleet agent add
    working --> needs_you: plan, question, permission
    needs_you --> working: you answer
    working --> idle: turn done
    idle --> working: fleet send
    working --> stopped: fleet stop, crash, machine stopped
    needs_you --> stopped: fleet stop, crash
    idle --> stopped: fleet stop
    stopped --> working: fleet restart, fleet model
    idle --> working: fleet model (restart on the new model)
    stopped --> [*]: fleet close
    idle --> [*]: fleet close
    working --> [*]: fleet close --force
    needs_you --> [*]: fleet close --force
```

`paused` overlays any state while the agent's machine is paused. Sending to a stopped agent
offers a restart first. `stopped` carries its reason: `stopped by you`, or `crashed (exit N)`,
which is notified like a failure.

## The requester's day, end to end (proposal)

```mermaid
sequenceDiagram
    participant You as You (laptop or phone)
    participant F as fleet
    participant instabox as sandbox instabox-wip-x7k2
    participant lap as laptop
    participant Forge as GitLab
    You->>F: fleet new "fix the rate limiter off-by-one"
    Note over F: preset start, configured here with machine instabox, agent opencode, mode plan. Task wip-x7k2
    F->>instabox: sandbox instabox-wip-x7k2, workspace opencode, term-1, agent window, brief
    instabox-->>F: agent runs fleet task rename wip-x7k2 fix-rate-limit (published, applied by the laptop)
    instabox-->>You: notification "fix-rate-limit/opencode: plan to review"
    You->>F: approve in the Plan tab
    You->>F: fleet model fix-rate-limit/opencode openai/gpt-5.2
    F->>instabox: opencode --session <id> --model openai/gpt-5.2 (same conversation)
    instabox->>Forge: push fix/rate-limit, open !512
    rect rgb(255,240,200)
    You->>F: fleet agent add fix-rate-limit --agent claude --machine laptop --prompt "run e2e on a device"
    F->>lap: workspace claude on fix/rate-limit (first on the laptop), term-1, brief naming opencode
    F->>instabox: note to opencode: claude joined on laptop
    You->>F: Agents tab, claude, split terminal: run the app, see claude's edits
    lap->>Forge: claude pushes a fix to fix/rate-limit
    F->>instabox: note to opencode: claude pushed 1 commit, pull before building on it
    end
    Forge-->>F: !512 squash-merged, source branch deleted by the forge
    You->>F: fleet close fix-rate-limit
    Note over F: commits are in the merged review's head: safe (today's rule)
    F->>instabox: close workspace opencode, last on the sandbox, destroy the sandbox
    F->>lap: close workspace claude, delete the local branch
```

## Screens (proposal)

Legend: `●` working, `○` idle, `◆` plan waits, `?` question, `!` permission, `■` stopped,
`▫` parked, `·` your workspace (no agent), `✕` failed, `✓` ready or merged, `⏸` paused,
`▣` laptop, `☁` sandbox, `⎇` untracked.

### Desktop

```
┌ Tasks            ⌘N ┐┌ ◆ fix-rate-limit · Fix rate limiter off-by-one · fix/rate-limit · !512 ──────┐
│ ⌕ filter   ⌘K       ││ Overview │ Plan ◆ │ Agents 2 │ Terminals 4 │ Changes │ Review !512           │
│ NEEDS YOU           ││                                                                              │
│ ◆ fix-rate-limit  2 ││ Goal      Fix the rate limiter off-by-one in the token bucket … more         │
│ WORKING             ││ Context   Linear MON-123. Docker is needed for integration tests.   ✎        │
│ ● review-512      1 ││ Preset    start · plan mode · started 2h ago                                 │
│ IDLE                ││ Branch    fix/rate-limit → main · 3 commits · pushed                         │
│ ○ docs-cleanup    1 ││ Review    !512 · CI ✓ · 1 open thread · approvals 0/1                        │
│ PARKED              ││                                                                              │
│ ▫ api-v2          0 ││ ◆ opencode  ☁ instabox-fix-rate-limit  opus-5-5    plan waits 4m             │
│ UNTRACKED           ││     └ "Plan: change the refill to use ≤ instead of <…"                       │
│ ⎇ scratch-api     1 ││     term-1 term-2 · clean · pushed                                           │
│                     ││ ○ claude    ▣ laptop                   sonnet-4-5  idle 10m                  │
│ Tasks    Agents     ││     └ "All 41 e2e tests pass on the simulator."                              │
│ Machines Reviews    ││     term-1 · 2 files changed · behind 1 ⇣                                    │
│                     ││ · me        ▣ laptop                   your workspace                        │
│                     ││     term-1                                                                   │
│                     ││                                   [+ agent ⌘⇧A]  [+ terminal ⌘T]             │
└─────────────────────┘└──────────────────────────────────────────────────────────────────────────────┘

Plan:       [opencode ◆] [claude]        the agent whose plan waits is selected
Agents:     [opencode ◆ ☁] [claude ○ ▣] [+]
            ┌ agent ────────────────────────────────┬ term-1 │ term-2 │ + ───────┐
            │ opencode TUI (embedded)               │ $ make test                │
            └───────────────────────────────────────┴────────────────────────────┘
            header: model ▾  mode ▾  restart  stop  open in editor  diff
Terminals:  every terminal of the task, labelled opencode/term-1, claude/term-1, me/term-1, [+ in ▾]
Changes:    the selected workspace's diff against base, file list and hunks; pull / push buttons
Review:     the MR view, as before
```

- The Agents tab is a split: the agent on the left, its workspace's terminals on the right
  (`⌘T` adds one, `⌘\` hides the split). This is the "terminal next to the agent" the
  requester asked for; the Terminals tab lists every terminal of the task.
- Overview shows, under each agent, the last line of its screen (`ProcessHost::capture`
  locally, the published metadata for a sandbox, so a paused sandbox is never woken), so
  "what's going on" is readable without opening anything.
- `⌘N` new task: one prompt box; preset, machine, agent and model are pills preset to the
  default preset. Enter alone starts it.
- `⌘⇧A` add agent, `⌘T` new terminal in the selected workspace, `⌘W` close the view (the
  process keeps running, like closing a tab), `⌘⌫` close the selected terminal (ends it, after
  a confirm), `⌘M` model picker, `⌘K` jump to any task, agent or terminal by name.
- "Open in editor" opens the local path, or a remote-ssh URI for a sandbox workspace.
- Every row has a context menu with the CLI's verbs and the CLI's confirmations.

### TUI

Tabs `Tasks │ Agents │ Machines │ Reviews` (keys `1`–`4`, `g t` replaces `g w`); Tasks is
shown at start and replaces Worktrees. Agents is the flat list of every agent, most urgent
first, for triage across tasks. Note for today's users: `1` was Agents and `3` Worktrees
(`config/default/keys/mod.lua`); `1` is now Tasks and `2` Agents. The release notes say so,
and `keys` in `init.lua` can restore the old numbers.

```
 Tasks │ Agents │ Machines │ Reviews        project: all  machine: all  group: status  sort: status
 NEEDS YOU
 ▾ ◆ fix-rate-limit      Fix rate limiter off-by-one      !512 ✓   2 agents  2h
     ◆ opencode  ☁ instabox-fix-rate-limit  opus-5-5   plan waits    term-1 term-2
     ○ claude    ▣ laptop                   sonnet-4-5 idle          term-1
     · me        ▣ laptop                   your workspace           term-1
 WORKING
 ▸ ● review-512          Review: limiter refactor          !512     1 agent   20m
```

`Enter` on a task attaches to its agent (the most urgent one when several); on an agent or
terminal, to it. Leader entries keep today's letters where the meaning is the same:
`a` attach, `m` send, `s` stop, `x` close, `n` rename, `d` diff, `u`/`U` push/pull, `p`
open plan, `S` new terminal ("shell here" today), `t` new task (presets). New: `A` add agent,
`R` restart, `M` model.

## Compatibility and migration

- **Version** 0.4.0. Clients trust only a server of their own build
  (`openspec/specs/server/spec.md`), so an old TUI never reads new lists silently.
- **Registry**: the new tables are `tasks`, `workspaces`, `agents`, `terminals`, `pending`;
  the database's `user_version` becomes 4. On first open of a version-0 database, fleet stops a
  running 0.3 server (it would keep writing the old table), writes a consistent backup with
  `VACUUM INTO 'fleet.db.bak-0.3'`, then in one transaction turns each old `task` row into a
  task, a workspace (name = the old `agent` column, which holds the harness, e.g. `opencode`;
  `local_branch` = the branch; `host` = the old session name), an agent (`profile` = that
  harness name when such a profile exists, else `defaults.agent`, with a note; same port;
  `conversation_id` filled on the next tick, and when it never is, restart says "no
  conversation recorded, add a new agent") and a terminal `term-1`, renames the old table to
  `task_v03`, and sets `user_version = 4`. With `user_version = 4` nothing runs again. A 0.3
  binary opened afterwards sees an empty registry (its own `task` table, recreated empty) and
  still discovers agents and worktrees as it always did.
- **Sessions made before this change** keep their two panes, read as `term-1` (left) and the
  agent (right), until closed (D6).
- **Downgrading** to 0.3: restore `fleet.db.bak-0.3`. Tasks created after the upgrade are then
  unknown to 0.3 (it still shows their worktrees and agents, untracked); their `+` branches,
  per-worktree config and `<task>+<workspace>` sessions stay until removed by hand or by
  upgrading again. The README says exactly this.
- **Config**: `presets` is read, `tasks` is its alias; `defaults.left_pane` becomes
  `defaults.terminal` (the command `term-1` runs), the old key an alias.
- **Cloud machines** run the build `configure_fleet` installed; a 0.3 sandbox publishes
  `fleet.t.<slug>`, read as a one-workspace task until it is re-prepared.
- **Server API**: `tasks` items change shape and key (`task:<id>`), `workspaces` and
  `terminals` are new, `agents` items gain fields and fleet-started agents change key;
  `panes`, `worktrees`, `reviews` and `meta` keep their shape; `machines` items list task ids.

## Risks / Trade-offs

- [Two agents on one branch diverge] → each workspace shows ahead/behind; notes tell agents
  when a coworker pushed; a push that is behind is refused by git, and a force push by the
  fleet pre-push hook (D4b).
- [The pre-push hook is bypassed (`--no-verify`) or the agent pushes another ref] → the brief
  forbids it, and the row shows a workspace on another branch; fleet cannot stop a determined
  agent, only make the safe path the plain one.
- [Local alias branches surprise someone reading `git branch`] → they are named after the
  workspace (`+claude`), removed with it, and the brief explains them to the agent.
- [Pushing to share across machines triggers CI on the MR] → the same as two people on one
  branch; same-machine sharing needs no push.
- [A sandbox per task costs money while idle] → unchanged: idle pause per profile; a parked
  task has no machine.
- [A bigger CLI] → the everyday path is one command (`fleet new "…"`); old commands keep
  working one release; `fleet ls` shows every address you can type.
- [tmux still needed on the laptop for local tasks] → accepted until `fleet-node`; no client
  shows tmux chrome.

## Follow-ups

1. `fleet-node`: a node per machine streaming processes and state (D6); replaces ssh attach and
   metadata publishing.
2. Write API on the D8 resources, used by the desktop and a phone.
3. Hosted hub: login, credential store, phone client; nodes dial out to it; default machine
   policy for a task created when the laptop is asleep.
4. Native conversation view: `AgentAdapter::transcript`, rendered in the Agents tab.
5. `fleet new --from <task>`: a side branch as its own task.
6. Archive `add-remote-machines` and `desktop-app`; reconcile `openspec/specs/server`.
