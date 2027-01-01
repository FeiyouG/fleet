# fleet

A terminal UI (and a macOS app, see [Desktop app](#desktop-app)) that tracks and launches your
coding agents across machines, git worktrees and code reviews. Built for one workflow: several
agents per task, each in its own checkout, GitLab/GitHub merge requests, Plannotator plan reviews.

```
 fleet [1 Tasks] 2 Agents  3 Machines  4 Reviews   project: all  machine: all ▸ 9 tasks · 3 need you · 4 working
 TASK                              STATE         TITLE / AGENT                 REVIEW / MODEL       AGENTS / MACHINE
▸▾ monid-services                                6 tasks · 2 need you · 3 working
   ▾ admin-users                   ◆ WAIT:plan   Admin users paging            !537 open – 💬5 ✘3   2 agents
       ↳ build                     ◆ WAIT:plan   opencode                      claude-opus-5-5      󰌢 laptop
       ↳ tester                    ● WORKING     claude                        sonnet               󰅟 instabox-admin-users
     signup-credits                ● WORKING     Signup credit codes           !534 open – 💬15     1 agent
```

What it answers, without opening anything:

- which agent is **waiting for me** (a plan to approve, a question, a permission prompt), and the Plannotator URL to reopen it — even after the tab was closed;
- what each **task** is doing: its agents, where they run, their models, the terminals next to them;
- which checkout is **unpushed / dirty**, and which MR it belongs to;
- which open MR is **approved / failed / has unresolved threads**, and whether a task works on it;
- which machine (this laptop or a cloud machine) hosts which agent, and how to jump there.

It also starts work: `fleet new "fix the limiter"` creates a branch, a checkout, an agent and a
terminal; `fleet agent add` puts a second agent (a tester, a reviewer) on the same task, on this
machine or a cloud one; `fleet new review 512` starts a review of a teammate's MR.

## The model in one minute

- A **task** is a goal with one branch and at most one MR: `fix-limiter`.
- A task has **workspaces**: one checkout on one machine, each with at most one **agent** and any
  number of **terminals**. Agents of one task never share a checkout. Every workspace pushes to
  the task branch; a second workspace on the same machine works on a local branch
  `<branch>+<workspace>` (a hook refuses to push `+` branches and force pushes).
- An **agent** is one conversation on one harness (opencode, Claude Code, Codex). Changing its
  model resumes that conversation on the new model.
- **Addresses** name things: `fix-limiter` (the task), `fix-limiter/tester` (a workspace and its
  agent), `fix-limiter/tester/term-1` (a terminal). Where a task has one agent, the task name
  is enough.
- **Stop** ends what runs and keeps everything; **close** removes it (after showing the plan).
  Closing a task's last workspace parks the task (`fleet task reopen` brings it back); closing
  the task deletes its local branch, never the remote one.
- A **preset** is a named way to start a task (`start`, `review`, `explain`, yours); the config
  key is `presets` (`tasks` still works for one release).

## Install

Requires Rust (stable), `tmux`, `git`, at least one coding agent CLI (`opencode`, `claude` or
`codex`), `glab` / `gh` logged in for the forges you use, and a
[Nerd Font](https://www.nerdfonts.com) in the terminal (the TUI's type icons).

```bash
cargo install --git https://github.com/FeiyouG/fleet fleet --locked
```

## Getting started

fleet ships every default except two things only you know: **which agent CLI you have** and
**which repos you work in**. Create `~/.config/fleet/init.lua` with this (keep the agents you
actually have installed):

```lua
-- ~/.config/fleet/init.lua
local home = os.getenv("HOME")

return {
  -- 1. Your agents: a name of your choice -> which harness it runs on, and optionally a model
  --    in that harness's own naming. Define at least one.
  agents = {
    opencode = { harness = "opencode" },              -- e.g. model = "anthropic/claude-opus-5-5"
    -- claude = { harness = "claude" },               -- if you use Claude Code; e.g. model = "opus"
    -- codex  = { harness = "codex" },                -- if you use Codex;       e.g. model = "gpt-5.4"
  },

  -- 2. Which agent new tasks use (one of the names above) and the mode they start in.
  defaults = { agent = "opencode", mode = "plan" },   -- plan (read-only) | build | yolo (no prompts)

  -- 3. Your repos. `fleet project add <path>` appends one for you (reviews from `origin`).
  projects = {
    { name = "my-repo",
      repo = home .. "/Projects/my-repo",
      worktrees = home .. "/Projects/my-repo-worktrees",  -- where fleet puts new task worktrees
      reviews = "github:owner/my-repo",                   -- or "gitlab:group/project"; omit = no reviews
      base = "main" },
  },
}
```

Then:

```bash
fleet config --check   # validates it: fatal problems stop fleet, warnings are listed
fleet setup            # installs the hook/plugin for each agent you defined (permission prompts)
fleet                  # the TUI; Space opens the menu for the selected row, Space t the presets
fleet new "fix the flaky login test"   # or start a task from the shell
```

`fleet config --init` writes this file for you with the current repo as the first project.
Everything else — presets, keys, prompts, modes — has a shipped default you can see with
`fleet config --default` and override piece by piece (next section).

## The server

Like `tmux`, `fleet` is a client of a server. The **fleet server** is one background process per
machine that runs the snapshot loop (process table, tmux, git, registry, the forges) and serves
the result over HTTP on `127.0.0.1:7788` to the TUI, the one-shot CLI and anything else that can
read JSON. One loop instead of one per TUI plus one cold rebuild per CLI call: `fleet agent list`
answers in milliseconds instead of seconds.

Its lifecycle is tmux's:

| tmux | fleet | what happens |
|---|---|---|
| `tmux` | `fleet` | no server running: forks one in the background and attaches |
| `tmux attach` / `tmux a` | `fleet attach` / `fleet a` | attach to the running server (start one if none) |
| `tmux start-server` | `fleet server start` | a persistent server in the background (`--foreground` keeps it in the terminal) |
| `prefix d` | `Space q` | detach: the TUI exits, the server keeps running |
| last client gone | `q` | a server the TUI forked exits 10 s later unless someone re-attaches; a server started by hand stays |
| `tmux kill-server` | `fleet server kill` | stop the server now |
| `tmux list-clients` | `fleet server status` | pid, URL, how it was started, attached clients, last snapshot and how long it took |
| `tmux -S path` | `fleet --server URL` | read from a specific server |

While a client is attached the server snapshots every `defaults.refresh_secs` (5 s shipped; set
it lower in `init.lua` if your repos are small); while nobody is attached, every
`server.unattached_refresh_secs` (30 s). `fleet server status` shows how long the last snapshot
took, so you can tune the interval to your machine. In the TUI, `r`, `R` (refresh reviews) and
the refresh after an action ask the server to snapshot right away.

**Config edits** apply within one snapshot: the server notices that a file in your config folder
changed and reloads it. If the edit does not load, the server keeps the config it had (every
`fleet` command reports the error itself, and `config_error` in `GET /v1/health` says it too). A new `server.listen` needs `fleet server kill`. A command
run with another config (`fleet --config other.lua …`) does not read the server; it snapshots by
itself.

**Builds.** A client only reads a server started from the same build of fleet (same version and
the same binary). After you rebuild or upgrade fleet, commands print `the server runs another
build of fleet …; run: fleet server kill` and snapshot by themselves until you do.

**API.** The server serves the snapshot as lists, one per kind of thing, each row once and
pointing at the others by `key` (`task:t_8f3k2m1q`, `ws:w_…`, `agent:a_…`, `term:x_…`,
`wt:local:/path`, `github:owner/repo!12`). Ids never change, so a rename keeps every key:

| route | what |
|---|---|
| `GET /v1/meta` | when the snapshot was taken, collector warnings |
| `GET /v1/tasks`, `/v1/workspaces`, `/v1/terminals`, `/v1/agents`, `/v1/panes`, `/v1/worktrees`, `/v1/reviews`, `/v1/machines`, `/v1/projects` | `{"items": [...]}`, each with an ETag (`If-None-Match` → `304`); filter with `?project=`, `status=` (`needs_you`, `working`, `idle`, `ready`, `failed`, `merged`), `machine=` (a name or `provider:<p>`), `task=`, `q=` (text) |
| `GET /v1/reviews/{key}` | one MR/PR in detail: description, CI jobs, threads with comments (the PR conversation too), changed files with diffs (up to 500 files and threads, each diff cut at 2,000 lines), fetched with your `glab`/`gh` login and kept for `review_ttl_secs` (at most `server.review_detail_cache`, 50) |
| `GET /v1/events` | Server-Sent Events: `changed` after each snapshot, naming the lists that changed |
| `GET /v1/health`, `POST /v1/refresh`, `POST /v1/persist` | status, snapshot now, keep running after the last client |
| `POST /v1/tasks`, `PATCH /v1/tasks/{name}`, `POST /v1/tasks/{name}/agents`, `POST /v1/review-agents` | create a task (`fleet new`), rename it or edit its title and context, add an agent, start a review agent |
| `POST /v1/addresses/{address}/…` | `messages`, `stop`, `restart`, `push`, `pull`, `terminals`, `close-plans` on an address (it may contain `/`: `fix-a/opencode/term-2`); `PUT …/model`, `GET …/models`, `GET …/changes` |
| `POST /v1/close-plans`, `POST /v1/gc-plans`, `POST /v1/plans/{id}/apply` | plan a close or gc, then apply exactly that plan, once |
| `POST /v1/machines/{name}/{verb}`, `PUT /v1/projects`, `PATCH /v1/projects/{name}` | machine verbs (`pause`, `resume`, `keep`, `idle`, `stop`, `start`, `delete`, `credentials`); project pins and order |
| `GET /v1/openapi.json` | the contract: every route and type as OpenAPI 3.1 (no token needed); committed as `openapi/fleet.json` |

The server holds fleet's state and nothing about any client: a filter is a query parameter, not
a setting, so two clients filtering differently never affect each other. Errors are
`application/problem+json` (`400` bad input, `404` unknown, `409` conflict or a plan already
applied, `422` refused, e.g. it would lose unpushed work). A create sent with an
`Idempotency-Key` header is done once even if retried. The desktop app makes every change this
way, with TypeScript types generated from the contract
(`FLEET_BLESS=1 cargo test -p fleet-core openapi` regenerates both files after a type changes).

Responses are gzip-compressed. A client fetches only what a `changed` event names, with the ETag
of the copy it has; joined back, the lists are exactly what `fleet status --json` prints. The
server keeps only its newest snapshot, in memory.

Every request carries a bearer token from `~/.local/share/fleet/server.token` (mode 0600;
`fleet server token` prints the path). `~/.local/share/fleet/server.json` says where the server
listens; `server.log` is its log. Without a server (none running and `server.auto_start = false`,
`server.enabled = false`, or `FLEET_NO_SERVER=1`) every command snapshots by itself exactly as
before. The CLI's and TUI's writes (`new`, `agent add`, `send`, `stop`, `restart`, `model`,
`close`, `task gc`) run in their own process, through the same functions as the write routes, on
a fresh snapshot of their own, and show up in the next snapshot.

**Remote.** The server binds loopback. To read a server on another machine, tunnel to it and
name it: `ssh -L 7788:127.0.0.1:7788 box`, then `FLEET_SERVER_TOKEN=<that machine's token>
fleet --server http://127.0.0.1:7788`. Reads work; writes against a remote server are refused
for now. (Or do what tmux does: `ssh -t box fleet`.) `server.listen = "0.0.0.0:7788"` accepts LAN
clients directly, unencrypted; fleet warns when it starts that way.

```lua
server = {
  enabled = true,                 -- read from a server when one runs
  auto_start = true,              -- `fleet` forks one when none runs
  exit_unattached_secs = 10,      -- a TUI-forked server exits this long after its last client leaves
  unattached_refresh_secs = 30,   -- snapshot interval while nobody is attached
  credentials_secs = 300,         -- push changed credentials to running cloud machines (0 = off)
  listen = "127.0.0.1:7788",
  review_detail_cache = 50,       -- MR/PR details kept in memory for the desktop app
}
```

## Desktop app

`apps/desktop` is fleet in a window (macOS first; Tauri 2 + React, so Windows, Linux and a
browser can follow). It shows what the TUI shows and does what the TUI does:

- the same four views (Tasks, Agents, Machines, Reviews; `⌘1`…`⌘4`), organised the same way
  as the TUI (group, sort, status filter, pinned projects; each window keeps its own, see
  [Organising views](#organising-views));
- a task's **Overview**: its goal and context, each workspace with its agent's state, model and
  the last line on its screen, the branch and whether it is pushed; **Plan** per agent (the live
  Plannotator page, to read, annotate and approve); **Workspaces** (one workspace at a time: an
  agent shows as a chat, see [Agent chat](#agent-chat), and its terminal only when you open it
  with Terminal or `⌘T`; then enlarge the terminal, enlarge the agent, add a terminal or close it.
  **New** adds an agent or a terminal in a workspace of your own); **Changes** (what each
  workspace changed); **Review**;
- the **MR/PR**, drawn by the app: description, CI jobs, threads with comments, diffs. It comes
  from the server through the `glab`/`gh` login fleet already uses, so there is nothing to log in to;
- terminals attached by address, each view through its own viewer, so two views of one task
  never fight over its size; closing a view only detaches;
- the actions: `⌘N` new task, `⇧⌘A` add an agent, `⌘T` show a terminal, `⌘M` change the model,
  `⌘W` close the view (what runs keeps running), `⌘⌫` close a terminal, message, stop, restart,
  rename, edit the context, push, pull, close (shows the plan and refuses to lose work), open in
  your editor, machine pause/resume/…, and `⌘K` for all of them. A paused sandbox wakes only
  when you click to view it;
- a notification naming the agent (`fix-limiter/tester`) when it starts waiting on you or
  crashes, and when a task turns failed or ready.

It follows the macOS appearance (light or dark). Drag the window by its header; `⌘+`, `⌘−` and
`⌘0` scale everything and the size is remembered. Review-bot comments render as on the forge
(folded sections, icons), with anything that could run code removed. The design is in
[`apps/desktop/BRAND.md`](apps/desktop/BRAND.md).

![A task waiting on its plan](apps/desktop/docs/plan-dark.png)
![An MR with a review-bot thread](apps/desktop/docs/review-dark.png)
![The same MR in light mode](apps/desktop/docs/review-light.png)

It reads from the fleet server (it starts one when none runs) and makes changes itself, with the
same code the TUI uses; there is no other backend. Run it from a checkout (needs Node 22+, pnpm
and Rust):

```bash
cd apps/desktop
pnpm install
pnpm tauri dev                          # the app, rebuilding as you edit
pnpm tauri build --bundles app          # target/release/bundle/macos/fleet.app (not signed)
pnpm dev                                # a read-only preview in your browser at localhost:1420
```

The app finds `fleet` on your login shell's `PATH` (or `$FLEET_BIN`) and must be the same
version as the server; after an upgrade it offers to restart the server.
`scripts/desktop-demo.sh` starts a scratch fleet (stub agents, one with a plan, a stub `gh` with
one PR and a review-bot comment) to try it without touching your own tasks.

### Config: `~/.config/fleet/init.lua`

fleet ships a complete default configuration (`config/default/` in this repo, embedded in the
binary). Your `~/.config/fleet/init.lua` is **deep-merged over it**: tables merge key by key,
scalars and lists replace. Write only what differs. `fleet config --default` prints the shipped
tree (the reference and the template), `fleet config --effective` the merged result,
`fleet config --check` validates yours.

Lua 5.4, sandboxed: `string`, `table`, `math`, `os.getenv`, plus `require("name")` (loads
`name/mod.lua` or `name.lua` next to the calling file) and `read("file.md")` (the text of a file
next to the calling file). Each section can be its own folder with a `mod.lua`, and a prompt
lives beside the Lua that reads it — no `[[ … ]]` long strings.

Three layers: a **harness** is an adapter in code (`opencode`, `claude`, `codex`); an **agent
profile** is your named configuration of a harness (`agents.<name>`); a **preset** is a way to
start a task (`presets.<name>`; `tasks.<name>` still works for one release). Every section can be
overridden per project.

```lua
-- ~/.config/fleet/init.lua
local home = os.getenv("HOME")
return {
  -- defaults = { agent = "opencode", mode = "plan" },         -- see `fleet config --default`
  agents = {
    opencode = { model = "anthropic/claude-opus-5-5" },         -- model in the harness's own naming
    -- fast = { harness = "opencode", model = "anthropic/claude-sonnet-4-5" },
    -- per agent: harness, enabled, bin, args, model, skills = { "/abs/SKILL.md" }, system = "…"
  },
  presets = require("presets"),                                 -- ~/.config/fleet/presets/mod.lua, see below
  projects = {
    { name = "monid-services",
      repo = home .. "/Projects/monid/monid-services",
      worktrees = home .. "/Projects/monid/worktrees",          -- where new worktrees go
      reviews = "gitlab:monid-ai/monid-services",                -- or "github:owner/repo"; omit = no Reviews for it
      base = "main",
      -- any section, for this project only:
      -- defaults = { agent = "claude", mode = "build" },
      -- agents = { opencode = { model = "anthropic/claude-sonnet-4-5" } },
      -- presets = { review = { skills = { … } }, release = { key = "R", skills = { … } } },
      -- keys = { ["tab.reviews"] = "5" },
    },
  },
  -- keys = { ["agent.stop"] = "K" },                           -- `fleet keys` lists every action
}
```

```lua
-- ~/.config/fleet/presets/mod.lua
local skills = os.getenv("HOME") .. "/.config/opencode/skills"
return {
  start  = { skills = { skills .. "/implement-change/SKILL.md" } },
  review = { skills = { skills .. "/review-team-mr/SKILL.md" }, instructions = read("review.md") },
  bugfix = { key = "b", mode = "build", prompt = "Fix the bug described below.",
             instructions = read("bugfix.md") },
}
```

Discovery lists every worktree git knows for a project's repo wherever it lives; `worktrees`
only decides where new ones go. A project without `reviews` has no Reviews section and
review presets are greyed out for it.

### Presets

A preset is what `Space t <key>` in the TUI and `fleet new <preset>` on the CLI start. Fields:
`key` (the key after `Space t`), `on` (`project` → a new branch from `base`; `review` → the
selected MR/PR head, detached), `agent`, `mode`, `model`, `machine`, `skills` (absolute
`SKILL.md` paths), `instructions` (text after fleet's system text; keep it in a `.md` and
`read()` it), `prompt` (preset, editable in the popup), `label`. Three ship: `start` (`s`, the
default: `defaults.preset`), `review` (`r`, plan mode, with review instructions), `explain` (`e`,
plan mode: explain a part of the codebase to a newcomer with diagrams and `file:line`
excerpts). `edit`, `rename`, `reopen`, `gc` and `adopt` are reserved names.

Resolution for every field: CLI flag / popup edit → project preset → global preset → project
agent → global agent → project defaults → global defaults (your file over the shipped one at
each level). Skills accumulate (agent + preset); everything else: first one wins. With no
`defaults.agent`, fleet uses the first harness it finds installed.

What the agent receives: fleet's system text (`defaults.system`, placeholders `{slug} {repo}
{branch} {base} {agent} {review_id} {review_url} {review_title} {source_branch}
{target_branch}`), the rename line for a `wip-*` name (`fleet task rename wip-xxxx <name>`), the
review line for reviews, `Skills to read and follow first: …`, the agent's `system`, the preset's
`instructions`, then the prompt. Then the **brief** (`defaults.brief`, `defaults.brief_review`):
the goal and context, who this agent is and on which machine, its local branch, how push and pull
work, and its coworkers on the task, so agents know about each other. Coworkers get a note when
an agent joins, leaves or pushes. Claude Code gets the system part through
`--append-system-prompt`; opencode and Codex get it prepended to the first message. A skill
outside the harness's own skill folders is symlinked into them so the agent can load it by name.
`defaults.terminal` (was `left_pane`) is typed into `term-1` of every new workspace.

### Machines (laptop and cloud)

A **machine profile** says where a task runs: `machines.<name> = { provider = …, … }`, picked
like agents (`--machine` → project preset → preset → project defaults → `defaults.machine`). Two
providers are built in: `local` (this computer; the shipped `laptop` profile and default) and
`instabox` ([InstaBox](https://instabox.sh) cloud machines, over its HTTP API — no CLI needed).

```lua
machines = {
  instabox = {
    provider = "instabox",
    api_key = "instabox",                  -- the API key is credentials.instabox (else $INSTABOX_API_KEY)
    snapshot = "fleet-monid-services",     -- or template = "agent-browser"
    size = { vcpus = 4, mem_mib = 8192 },
    per_task = true,                       -- one machine per task, shared by its workspaces (default); false = shared
    idle_min = 30, max_run_min = -1,       -- paid plans only; leave out on the free plan
    credentials = { "gitlab", "opencode" }, -- pushed by fleet, see Credentials below
  },
},
presets = { review = { machine = "instabox" } },
```

On a cloud machine, a new workspace creates (or reuses) the machine, installs tmux and lsof if missing,
sets git credentials to read `GITLAB_TOKEN` / `GITHUB_TOKEN`, clones the project over HTTPS into
`workdir` (default `/data/home/src`), then makes the same checkout, host session and agent as on
the laptop. With `per_task`, a task gets one sandbox, tagged with the task's id and found by it:
all its workspaces on that profile share it (a rename keeps it; its name is fixed when it is
created), and it is deleted with the task's last workspace there. tmux is required on every
machine. Task names are unique across all machines.
InstaBox pauses an idle machine itself (memory kept, so tmux and the agent survive); attaching
or `fleet machine shell` wakes it. Fleet never pauses or stops a machine on its own.

**Credentials (defined once, any provider).** Name each credential once, with where fleet
reads it on this computer (`cmd`, `file` or `from_env`) and where it goes on a machine: a
variable (`env`), a home-relative file (`path`) and/or the git hosts it answers for (`git`). A
profile lists the ones its machines get:

```lua
credentials = {
  instabox = { cmd = "security find-generic-password -s fleet-instabox -w" },   -- the provider key (api_key)
  gitlab   = { cmd = "security find-generic-password -s fleet-gitlab -w", env = "GITLAB_TOKEN", git = "gitlab.com" },
  github   = { cmd = "gh auth token", env = "GITHUB_TOKEN", git = "github.com" },
  opencode = { file = "~/.local/share/opencode/auth.json", strip_refresh = true },  -- same path on the machine
  mcp      = { file = "~/.local/share/opencode/mcp-auth.json", strip_refresh = true },
},
```

| Key | Kind | What it does |
|---|---|---|
| `cmd` | source | a command run on this computer; its output is the value (30 s limit, so it must not prompt) |
| `file` | source | a file on this computer (`~` allowed) |
| `from_env` | source | a variable in fleet's own environment |
| `env` | target | exported in every shell on the machine |
| `path` | target | a file in the machine's home (a `file` source under `~` defaults to the same path) |
| `git` | target | a host or a list (`"gitlab.example.com"`): git over HTTPS to it uses this token |
| `git_user` | option | the user name sent with it (default `x-access-token` on GitHub, `x-token-auth` on Bitbucket, `oauth2` elsewhere) |
| `strip_refresh` | option | empties OAuth refresh tokens (the key stays: opencode ignores a login without it), so only this computer renews the login |

The two keychain items are made once with `security add-generic-password -a "$USER" -s
fleet-gitlab -w` (paste at the prompt). Use a GitLab personal access token (`api`,
`write_repository`) for `gitlab`, not glab's OAuth token: that expires in about 2 h and only
your laptop can refresh it. For a long unattended run, give the agent an API key rather than an
OAuth login (`anthropic = { cmd = "…", env = "ANTHROPIC_API_KEY" }`). Sources run on this
computer only; the machine never calls back, so the laptop can sleep.

When it pushes:

- a task, review or workspace starts on a cloud machine: before the clone. A credential that fails to read
  stops the start before a machine is created.
- you attach (CLI or TUI): a failure is a warning, the attach goes on.
- the fleet server runs (the TUI starts one): every `server.credentials_secs` (5 min) it re-reads
  the credentials of running cloud machines, checks each machine (one command) and pushes where
  they differ, so a login your laptop renewed reaches the agents without an attach, and values
  another fleet process overwrote (an app or TUI from an older build) are repaired within one
  pass. Paused machines are never woken; their
  next attach pushes. Failures show in the TUI's status line.
- `fleet machine snapshot`: to the build machine before the clone (a private repo needs the
  forge token); they are removed again, links and git helpers too, before the snapshot is saved.
- by hand: `fleet creds push [MACHINE]` (default: every running machine whose profile lists
  credentials), or `Space P` on a machine row in the TUI.

Values go through the machine interface into memory only: `/dev/shm/fleet/creds/` (0700, files
0600; never on disk or in a snapshot, kept across a pause). Login files are symlinked to their
usual path (an existing file is kept once as `*.fleet-bak`), variables are exported by an `env.sh`
every shell sources, and each `git` host gets a credential helper that reads the token file on
every call, so a rotated token reaches running agents. A repeated push with nothing changed
writes nothing; if something on the machine changed a pushed file, link or helper, the next push
repairs it. `fleet creds ls` shows each credential, its source, targets, the profiles using it,
whether it reads now and when a login expires (`⚠` within 30 min), never the value.

`api_key = "<credential>"` makes a profile's provider key a credential too: fleet reads it once
per process (no `export` needed, and the TUI and server get it wherever they start) and reads it
again once after a `401`, so a rotated key needs no restart. Don't push that key to machines: it
controls every machine of the InstaBox workspace, so any agent could create or delete all of
them (fleet warns). To let machines publish their agents' state, push a separate key made for it
(InstaBox → API keys → Restricted, `machines:write`), ideally in a workspace used only for
agents: `instabox_publish = { cmd = "…", env = "INSTABOX_API_KEY" }`.

Refused at load: an undefined name, a pushed credential with no target, two credentials writing
the same file, variable or git host, a credential and an InstaBox `files` entry for the same
file, and a credential exporting a variable that is also a proxy secret in `secrets` (the pushed
value would replace the placeholder, so the agent would see the token).

**InstaBox secrets (optional).** A profile can still name InstaBox secrets you create in
InstaBox (Settings → Secrets): `secrets = { "GITLAB_TOKEN" }` (proxied, the agent never sees
the value) and `files = { [".local/share/opencode/auth.json"] = "OPENCODE_AUTH" }`. Nothing
refreshes a pasted value, so paste long-lived ones:

| Secret | Paste | Not |
|---|---|---|
| `GITLAB_TOKEN` (proxy) | a GitLab personal/project access token (`api`, `write_repository`) | glab's OAuth token (expires in ~2 h) |
| `OPENCODE_AUTH` (file) | an `auth.json` with API keys only, e.g. `{"anthropic":{"type":"api","key":"sk-ant-…"}}` | your laptop's OAuth `auth.json` (access token < 8 h; a refresh token there can sign your laptop out) |

To use an OAuth subscription anyway, `fleet creds sync --profile instabox` uploads the laptop file
with refresh tokens removed; re-run it at least every 8 h. Without `api_key`, the InstaBox API key
comes from `INSTABOX_API_KEY` in your shell (`api_key_env`), never from the config.

`fleet machine ls | create PROFILE | pause | resume | stop | start | rm | keep M [1h] | release |
idle M 10m|off | max-run M 4h|off | shell M [--print] [-- CMD…] | doctor M | url M PORT`.
Attach uses the system `ssh` (or `mosh`) with a short-lived certificate fleet requests for its
own key in `~/.local/share/fleet/instabox/`, and checks the gateway's host CA strictly.
Every verb works on cloud workspaces too. Each machine publishes the state of its workspaces
(agent activity, the last screen line, which terminals run, a rename asked inside it) into its
InstaBox metadata, so the TUI and the app show them without running anything on the machine or
waking a paused one (their state is shown frozen, `⏸`). `fleet task rename` run by an agent inside
a sandbox is applied by the laptop's server.

Plan pages and chat on a machine open through a private port link. An InstaBox machine holds at
most 16, and each agent run listens on a new port, so when a machine is full fleet unpublishes
the links nothing on it listens on any more and tries again. That includes links you published
yourself (`fleet machine url`, or `instabox port publish`) whose port has nothing listening at
that moment; the machine's app links are left alone. A link in use is never removed.

`fleet machine snapshot PROFILE` builds the profile's snapshot (tmux, fleet, the repo clone,
the agent config, `setup` commands). The build machine gets the profile's credentials for the
clone and setup, and fleet removes them (values and links) before saving, so the snapshot
never contains them. It copies
`~/.config/opencode` (no auth files, no `node_modules`) and `~/.agents/skills` with symlinks
resolved; plugins given as a path on this computer are left out of the machine's
`opencode.json` (logged), and the template's own MCP servers stay. A bare template has none of
your plugins: without the one that provides your model's login, opencode quietly picks another
provider it has a login for (a pushed `GITLAB_TOKEN` is enough for GitLab Duo).

Two checks make a cloud agent start like a laptop one. **Skills:** each start copies the task's
skill folders (links resolved) into the harness's skill folder on the machine
(`~/.config/opencode/skills/<name>`), so an edited skill is current. **Plans:** cloud agents start with `PLANNOTATOR_PORT=0`, so each plan gets its own port (the machine looks like an ssh session to Plannotator, which would put every plan on port 19432). **Model:** before an
opencode agent starts there, fleet lists `opencode models` on the machine and refuses a model it
doesn't offer, naming the providers it does.
`fleet creds sync [--profile P] [--watch]` (InstaBox only) copies the laptop's login files into
InstaBox secrets with refresh tokens stripped.

### The opencode plugin (`fleet setup`)

opencode's database never records a pending permission prompt ("allow this bash command?"), so without help such an agent looks like `WORKING`. `fleet setup` installs a ~60-line plugin into `~/.config/opencode/plugins/fleet.ts` that writes `~/.local/share/fleet/agents/<pid>.json` on permission/session events. With it, fleet shows `! WAIT:perm` plus the prompt text, and knows each process's exact session. Sessions started before the install keep the old behaviour until restarted (`fleet setup --check` counts them). `fleet setup --remove` uninstalls.

The plugin also opens a small control endpoint on `127.0.0.1` (random port, random bearer token, both in the state file, mode 0600). `fleet agent send` uses it: every message goes through opencode's session API into the session you last worked in, so a plain message and one with `--mode`/`--model` always land in the same session. A plain message keeps the session's agent and model; an override applies to that one turn (the TUI's own selector is unchanged; a toast says so). This works for any opencode process with the plugin, including ones you started by hand. opencode agents without it get tmux keystrokes and can't switch mode or model.

### Modes and models

Three modes everywhere: `plan` (read-only), `build` (edits in the worktree; the harness asks
before risky steps), `yolo` (no prompts at all, full access — opencode `--agent build`, Claude
`--permission-mode bypassPermissions`, Codex `--sandbox danger-full-access --ask-for-approval
never`). How a mode maps to a harness's switches is adapter code, not config. opencode also
offers its own primary agents as extra modes (`fleet agent choices`).

Models are set per agent in the harness's own naming (`agents.opencode.model =
"anthropic/claude-opus-5-5"`, `agents.claude.model = "opus"`); unset = the harness's default.
`fleet agent choices [--repo P] [--agent A]` lists what a harness offers in a project
(opencode: agents + models with credentials; claude/codex: plan/build/yolo, any model name
passed through). Cached 5 minutes.


### Agent chat

In the app every agent is a chat, the same whatever runs it: your messages, its replies, its
tool calls folded into "N steps" (open one for its input and output), its todo list, and cards
for its permission prompts and questions that you answer right there (for opencode, those of
its subagents too). A chip shows the agent's mode: plan in violet, build in green. **Stop** ends
the current turn. The agent's own TUI keeps running underneath: **Chat | Harness** switches to it, and `fleet
attach` and the TUI still open it.

| | opencode | Claude Code | Codex |
|---|---|---|---|
| history and live updates | its HTTP API and event stream (word by word) | its session log (per message) | its app-server (word by word) |
| send, Stop | yes | typed into its TUI | yes (a message during a turn steers it) |
| permission prompts, questions | answered in the chat | answered in the chat while it is open; with no chat open, or once a terminal shows the agent, Claude's own dialog asks at once | answered in the harness |
| plans | the Plan tab (Plannotator) | the Plan tab | the Plan tab |

What it needs: an opencode agent started by fleet (it listens on its `--port`); `fleet setup` run
once for Claude (it installs the hooks that hold prompts for the chat); for Codex, a `codex` on
your `PATH` recent enough for `app-server` and `--remote`: fleet starts each Codex agent's TUI on
its own app-server, which the chat shares (an older `codex` starts its plain TUI, without the
chat). An agent started before this release shows its harness; restart it through fleet to
chat with it.

On a cloud machine, an opencode agent's chat works too: the server reaches its port through
the machine's private link (InstaBox: the same kind of link `fleet machine url` prints, kept
and reused; opening the chat wakes a paused machine). Claude Code and Codex agents on cloud
machines still show their harness.

Any client can do the same over the API: `GET /v1/addresses/{address}/chat` and its event
stream `…/chat/events`, `POST …/interrupt`, `…/permissions/{id}`, `…/questions/{id}`, and
`…/messages` to send. A new harness joins by implementing one interface
(`fleet_core::agents::chat::ChatAdapter`: load, watch, send, interrupt, answer).

## Commands

```
fleet [--project NAME] [--server URL]  the TUI (default scope: the project containing the cwd, else all); `fleet attach` / `fleet a` = the same
fleet new [PRESET] [PROMPT…] [-p PRESET] [-m TEXT|-f FILE] [--name N] [--context TEXT] [--agent A] [--model M] [--mode M] [--machine P] [--base B] [--skill PATH…|--no-skills] [--no-attach]
fleet new review ID|URL                 a review task on that MR/PR (re-review when it exists; a parked one gets a new review workspace)
fleet ls [TASK] [--agents|--workspaces|--host] [-j] · fleet show ADDRESS
fleet attach ADDRESS [--print]          view an agent or a terminal
fleet send ADDRESS TEXT [--mode M] [--model M]           (for that message only)
fleet model ADDRESS MODEL | --list      change the model: the agent resumes its conversation on it
fleet stop ADDRESS · fleet restart ADDRESS [--mode M]    end what runs, keep everything · start it again
fleet close ADDRESS [--force] [--yes] [--json]           remove a terminal, a workspace or a task (plan first)
fleet diff ADDRESS · fleet pull ADDRESS [--from ADDRESS] · fleet push ADDRESS
fleet agent add TASK [--name N] [--agent A] [--model M] [--mode M] [--machine P] [--prompt TEXT]
fleet term add ADDRESS [--mine] [--machine P] [--name N] [--cmd CMD]
fleet task edit TASK [--title T] [--context C] | rename OLD NEW | reopen TASK [--mine] | gc [--yes] | adopt PATH
fleet review list [--source S]
fleet server start [--foreground] [--bind HOST:PORT] | kill | status [--json] | token
fleet status [--short|--json]          one-shot snapshot (tmux status bar / scripts)
fleet machine ls | create | pause | resume | stop | start | rm | keep | release | idle | max-run | shell | snapshot | doctor | url
fleet creds ls [--json] | push [MACHINE] | sync [--profile P] [--watch]
fleet project list | project add [PATH] [--name N] [--reviews S] [--worktrees DIR] [--base B]
fleet setup [--remove|--check] | config [--init|--default|--effective|--check] | keys [--project P]
```

`fleet new` treats its first word as a preset only when it is exactly a preset's name (`-p`
forces it): `fleet new "fix the limiter"` uses `defaults.preset`, `fleet new bugfix …` the
`bugfix` preset. With no prompt it opens `$EDITOR`; in a terminal it attaches. `--project`
scopes every list command.

The 0.3 commands still work and print the new one:

| 0.3 | 0.4 |
|---|---|
| `fleet task PRESET [name] …`, `fleet start [name] …`, `fleet agent start [name] …` | `fleet new PRESET --name NAME …` |
| `fleet review start ID` | `fleet new review ID` (both work) |
| `fleet agent list` / `fleet worktree list` / `fleet tmux list` | `fleet ls --agents` / `--workspaces` / `--host` |
| `fleet agent attach\|send\|stop\|diff NAME` | `fleet attach\|send\|stop\|diff ADDRESS` |
| `fleet agent rename OLD NEW` | `fleet task rename OLD NEW` |
| `fleet agent choices` | `fleet model ADDRESS --list` |
| `fleet worktree close X` | `fleet close X` |
| `fleet worktree gc` | `fleet task gc` |

### Start a task

`fleet new -m "Fix the SFS content-type header"` (no name) creates `wip-xxxx`; the agent is told
to pick a name and run `fleet task rename wip-xxxx fix-sfs-content-type`, which renames the
branch (while it is not pushed), moves the checkouts (leaving a symlink at the old path while
the agent is alive), renames the host sessions and updates the registry. A checkout whose
agent is running keeps its folder for now (moving it from under opencode leaves its TUI unable
to answer the next prompt): the new name is a symlink to it, and the folder takes the new name
when the agent next restarts (and only once the old run has stopped; if it could not be
stopped the folder stays put and the next restart tries again). Closing the workspace removes
the folder and both names, on this computer or a cloud machine. A machine that is
offline gets the rename when it is next reachable (`fleet show` lists it as pending). With
`--name`, everything is named up front. Renaming again or back is safe: every old path stays
a symlink straight to the current folder, a name whose folder is taken (say another task's
old symlink) is refused before anything changes, and a rename that fails half way is taken
back.

The line that starts an agent (with its brief and prompt, of any length) is saved to
`~/.local/share/fleet/launch/<task>+<workspace>.sh` on its machine, and only
`eval "$(command cat -- '<that file>')"` is typed into the workspace's shell (a restart does the
same). The file shows exactly what the agent was started with; it is readable by you only (0600,
in a 0700 folder, since it holds your prompt), the next start replaces it, renaming the task
renames it, and closing the workspace removes it.

**A start that fails cleans up after itself.** Whatever it had made is undone (the host session,
the checkout, and the branch if the start created it; never a review's or an existing branch),
and you get one message, also in the TUI as a popup that stays until Esc:

```
fleet: could not start wip-oqi0 (monid-cli)
  failed at:  starting the agent in tmux session wip-oqi0+opencode
  cause:      saving the launch line to …/launch/wip-oqi0+opencode.sh: Permission denied
  warning:    could not list opencode modes/models (`opencode models` timed out); not checking
  cleaned up: tmux session wip-oqi0+opencode ✓  worktree ~/…/wip-oqi0 ✓  branch wip/wip-oqi0 ✓
  your prompt is kept. Retry: fleet task reopen wip-oqi0
  details: ~/.local/share/fleet/launch-errors.log
```

A cleanup step that fails says `✗` and why, with the command that finishes it by hand. The
log keeps every failure with the full cause, warnings and how long each step took. `fleet task
reopen` of a task whose branch was never pushed starts the branch again from the base (only
when the forge answers that the branch is absent; a forge that can't be reached is an error),
and a reopen that fails closes the task again (its name stays free). A start whose tmux session
name another open task already uses (`v1.2` and `v1_2` both make `v1_2+opencode`) is refused
before anything is touched; a session nobody owns is a leftover and is replaced. A failed review
start suggests `fleet review start <id> --repo <project>`.

Before an opencode agent starts, its mode and model are checked against what `opencode agent
list` and `opencode models` offer in the project. fleet reads their output from a file, since
opencode can exit before writing all of a long output into a pipe; an agent list that is still
cut off is not used (the start goes ahead with the `not checking` warning above), so a partial
list never refuses a mode such as `plan`.

A review task is named `review-<id>`. When another project's review already has that name, the
new one is `review-<project>-<id>` (PR #349 of `monid` next to MR !349 of `monid-services`:
`review-monid-349`).

An opencode agent listens on a port of its own (`--port`). Before every start and restart
fleet checks it: a leftover run of the same agent still holding it is stopped first, and a
port taken by another program is swapped for a free one.

A second agent on the same task: `fleet agent add fix-sfs --name tester --agent claude`. It gets
its own checkout (on this machine, a local branch `fix/sfs+tester`; `--machine instabox` puts it
in the task's sandbox), the brief, and a note to the other agent. Plain `git push`/`git pull`
work in every workspace; `fleet pull fix-sfs --from fix-sfs/tester` takes the tester's commits
into the first workspace (asking first when the target's agent is working, and offering to push
a workspace on another machine). `fleet term add fix-sfs --mine` opens your own terminal in your
own workspace.

In the TUI (`Space t s`) the prompt box takes multi-line text: paste as much as you like (bracketed
paste, every line kept; the title shows the line count), type Enter for a new line, `C-e` to
write it in `$EDITOR`, `C-s` to start. `-f FILE` (`-` = stdin) does the same on the CLI.
The `machine` field (next to `model`, ← → to change) picks where it runs; it starts on the
preset's own machine. Starting a review in the TUI asks which machine first when more than one
profile is configured.

### Stop and close

`fleet stop ADDRESS` ends what runs at an address (an agent, a terminal, or everything of a task)
and keeps every record, checkout and conversation; `fleet restart` starts them again on the same
conversations (opencode `--session`, Claude `--resume`). An agent that crashed shows as
`exited`; `Space R` / `fleet restart` brings it back. `fleet send` to a stopped agent restarts
it with the message. After a reboot tmux may restore the sessions while every agent is
stopped: `Enter` on such a task or workspace (or `fleet attach`) still goes to its session, at
the agent's place. If the session on this computer is gone too, both say so and name the
`fleet restart` to run (`tmux session fix-a+opencode is gone; restart it with
fleet restart fix-a`). A cloud workspace's session lives on its machine and is reached through
it; it is never reported as gone from here.

Fleet never stops an agent by itself, however long it has been idle: only you do (`fleet stop`,
the TUI, closing). Each agent process keeps the memory it once used, 1 GB and more, even while
idle; `fleet ls --agents` shows how much, so you can stop the ones you no longer need. An agent
stopped by fleet 0.4.0 while it waited reads `stopped · plan` (`· question`, `· permission`):
its review page ended with the process, so a restart tells it to submit the plan (ask the
question) again, and opening its plan in the TUI does that and opens the new page when it is
ready.

`fleet ls --agents` and the TUI's agent cell show each local agent's memory (on macOS the
footprint Activity Monitor shows, swapped memory included).

`fleet close ADDRESS` (`Space x` in the TUI) removes: a terminal; a workspace (its agent,
terminals, checkout and local `+` branch); or a task (every workspace, then the local task
branch; remote branches are never touched). It shows the plan first. Closing a task's last
workspace **parks** the task: it keeps its name and branch, and `fleet task reopen` gives it a new
workspace. It works on any worktree too, fleet-started or not: a folder name, branch or path.

It **refuses** (exit 1, nothing changed) and lists exactly what would be lost when:
- a checkout has uncommitted or untracked files;
- the branch is **not merged**: it has commits that are neither in the base branch (`main`:
  local, `origin/main`, or the live remote tip) nor in a merged MR/PR of this branch, nor held
  by another workspace that stays open. Squash merges are recognised by asking the forge
  (`glab`/`gh`), and only when the PR's head commit is really on this branch, so an old merged PR
  of a reused branch name does not count. A commit added after the merge still blocks. Pushed is
  not enough;
- an agent in it is **busy** (working, or waiting on a plan, question or permission). An
  **idle** agent is just stopped;
- it is locked (`git worktree lock`).

A detached checkout (review tasks make them that way) has no branch: it only blocks for commits
that exist on no remote branch, tag or other local branch. `--force` closes anyway (TUI: `F`
shows in red what will be lost, a second `F` closes; `Enter` does not). The main clone is never
closed. Without `--yes` it asks; without a terminal it is a dry run.

Leftovers close too: when a checkout folder is already gone (deleted by hand, or a close
interrupted half-way), `fleet close <folder name | branch | session>` finds what is left (the
branch, host sessions in the vanished folder, the registry rows) and removes it.

All-or-nothing: if a step fails, the steps already done are undone in reverse (task reopened,
symlink re-created, checkout re-added from its branch, branch re-created at its old commit) and
fleet says what it could not restore: a stopped agent (`fleet restart` resumes its
conversation), killed host sessions, and with `--force` the uncommitted files. Ignored files
(build output) go with the folder. Run inside the task's own session (or by its own agent),
fleet ends that session last.

`fleet task gc` (TUI `Space g`) lists the tasks that can be cleaned and closes them in one go
(`--yes`, or `Enter` in the popup): merged MR/PR, `in base` with no agent, folder missing,
stale detached checkouts, review gone, plus host sessions in deleted folders and rows left
behind. Before applying, gc plans again and skips an item that changed since the dry run. An
agent you started by hand in a checkout shows as **untracked**; `fleet task adopt PATH` makes it
a task.

### Upgrading from 0.3

- The first 0.4 command migrates the registry in one transaction: it stops a running 0.3 server,
  copies the database to `~/.local/share/fleet/fleet.db.bak-0.3`, and turns every 0.3 task into a
  task with one workspace, agent and terminal (the old table stays, renamed `task_v03`). Running
  agents and tmux sessions keep running; old two-pane sessions are read as `term-1` and `agent`.
- **TUI number keys changed:** `1` Tasks, `2` Agents, `3` Machines, `4` Reviews (0.3: `1`
  Agents, `3` Worktrees). The Worktrees tab is gone; `tab.worktrees` and `goto.worktree` in your
  keys still work and open Tasks (`g t`).
- `tasks` in your config is now `presets`; `tasks` is read as an alias for this release.
  `left_pane` is now `defaults.terminal` (the old name still works).
- `views.json` gets `tasks` settings, copied from your `worktrees` ones.
- **Downgrade:** 0.3 does not read the new tables. Run by itself it sees no fleet-started
  tasks (it still shows agents, worktrees and reviews it discovers). To go back, stop fleet and
  copy `fleet.db.bak-0.3` over `fleet.db`: tasks started under 0.4 are then unknown to 0.3, their
  checkouts and `+` branches stay on disk (`git worktree list`), and the pre-push hook fleet
  installed in each clone stays (it only refuses `+` branches and force pushes;
  `FLEET_ALLOW_FORCE=1` overrides it).

### tmux status bar and a key to reach fleet

```tmux
set -g status-interval 15
set -g status-right '#(fleet status --short) | %H:%M'

# prefix f from any session: a dedicated `fleet` session running the TUI (created on first
# use, kept between visits). Enter on a row switches to that agent's session; prefix f comes back.
# `fleet:` is the session-only target form: a bare name can match a pane that runs fleet instead.
bind-key f run-shell 'tmux has-session -t fleet: 2>/dev/null || tmux new-session -d -s fleet -c ~ fleet; tmux switch-client -t fleet:'
```

## TUI

Four tabs: **Tasks** (project section → task → workspace with its agent and terminals,
default), **Agents** (project section → agent), **Machines** (provider → machine → session →
panes), **Reviews** (project section → MR/PR → agents, plus local worktrees with no agent). A
level hides only when the scope pins it (a project scope hides project sections; a machine scope
hides providers and machines), never because of the data. Parked tasks show `parked`; agents
started by hand show `untracked`. Every tab is a tree: `j/k` walk every visible node, `l`/`h`
unfold/fold the selected parent or step into/out of it, `z o`/`z c` all. `Enter` acts on the
selected node: view an agent or terminal (on its machine, waking it if paused), a shell for a
machine or a worktree with no agent, unfold a review with local worktrees, start a review agent
for one without. The detail panel describes the selected node.

**State:** one icon and one colour per meaning in every tab: `●` running/working (cyan), `◌` in
progress (dim cyan), `◆` plan / `?` question / `!` permission = needs you (yellow), `○` idle
(grey), `⏸` paused (blue; an agent on a paused machine shows `⏸` then its last state, dimmed),
`■` stopped/gone, `✕` failed (red), `✓` done/good (green). Type icons (laptop, cloud, terminal,
branch, pull request) need a [Nerd Font](https://www.nerdfonts.com) in the terminal.

**Machines:** `]m`/`[m` cycle the machine scope `all → each provider → all`; `M` pins the
selected row's machine.

**Projects:** `]p`/`[p` cycle `project1 → project2 → all`; under `all`, Tasks and Reviews get one
foldable section per project plus "outside projects". `*` scopes to the row's project;
`:project [name|all]` and `--project` set it.

**Tasks and status:** `]t`/`[t` scope Tasks and Agents to one open task (`task1 → … → all`, within
the project and machine scope); `]s`/`[s` cycle the status filter of the current tab
(`all → needs you → working → idle → ready → failed → merged`).

**Filter picker:** `Space v f` lists every project, task, machine (and provider) and status;
type to narrow (`task fix`, `lap`), `Enter` sets it, the "all …" entry of a kind clears it.

The header always shows every scope and filter with the key that changes it, active ones
highlighted: `project: all ]p  task: fix-a ]t  machine: all ]m  status: working ]s`.

### Organising views

Tasks, Agents and Reviews can each be organised your way. How a view is grouped, sorted,
filtered and folded belongs to the window that shows it: filtering the desktop app never
changes the TUI, and two TUIs never fight. The TUI remembers its settings (and project scope)
in `~/.local/state/fleet/tui.json`, the desktop app in its own storage. On first start both
take them from the old shared `~/.local/share/fleet/views.json`, which fleet no longer writes.

- **group** by project (default), status (needs you, working, idle, ready, failed, merged),
  machine, or not at all: `Space v g` cycles it;
- **sort** by status (needs you first, default), updated, created (newest task first) or name: `S`;
- **status filter**: show only one status, `]s`/`[s` (or `Space v s`) cycle all → needs you → …
  → merged;
- **projects**: `Space v p` pins the row's project (★, always first), `Space v K` / `Space v J`
  move it up or down; folded sections stay folded (`g a`/`g w`/`g v` show the target's section
  without unfolding it for good); `Space v r` resets the tab.

Project pins and order are different: they say something about your projects, not about one
window, so they are kept by fleet (in its registry) and every client shows them. The server
lists them at `GET /v1/projects`. A `tui.json` that does not parse is reported, and the
defaults are used until you change a setting.

The header shows the current `group: … sort: … status: …`.

A Vim user should be able to drive fleet blind. Motions are Vim's; `Space` is the **leader**
and opens a menu for the selected row showing only what applies to it; `Space t` opens the
presets menu. Every key below comes from the config (`fleet keys`, `fleet keys --project P`).

| key | |
|---|---|
| `1`–`4`, `Tab`/`S-Tab` | tabs: Tasks, Agents, Machines, Reviews |
| `j`/`k`, `g g`/`G`, `C-u`/`C-d` | move |
| `l`/`h`, `z o`/`z c` | unfold/fold one · all |
| `/` · `f`/`F` · `*` | filter (`Esc` clears) · next/previous match (no filter: next row that needs you) · scope to the row's project |
| `Enter` | attach / shell / unfold / start review (per row) |
| `o`, `y` | open / yank (copy) the plan URL if waiting, else the review URL |
| `i` | detail panel |
| `[p` / `]p` | previous / next project scope |
| `[m` / `]m`, `M` | previous / next machine scope · pin this row's machine |
| `r`, `R`, `S` | refresh now / refresh reviews / cycle sort (status → updated → created → name) |
| `q` · `Space q` | quit (a TUI-forked server follows 10 s later) · detach: quit and keep the server |
| `:` | run any `fleet …` subcommand, or `:project X` |
| `g t/a/m/v` | this row in Tasks / Agents / Machines / Reviews |
| `Space` … agent row | `a` attach · `m` message · `s` stop · `n` rename · `p` open plan · `y` copy plan · `d` diff (any machine) |
| `Space` … task or workspace row | `A` add agent · `R` restart · `M` model · `e` edit context · `S` new terminal · `x` close (plan first) · `u`/`U` push / pull · `o` open review |
| `Space` … review row | `r` review / re-review · `o` open · `y` copy · `w` worktrees · `a` agents · `f` filter preset |
| `Space` … session row | `x` kill session · `n` rename |
| `Space` … machine row | `S` shell · `z` pause · `r` resume · `k` keep awake 1h · `i` idle pause 10m → 30m → off · `s` stop/start · `D` delete · `P` push credentials now |
| `Space` … any row | `g` gc · `c` columns · `q` detach · `t` presets → each preset's `key` (`s` start, `r` review, `e` explain, yours) · `v` view → `g` group · `s` status filter · `p` pin project · `K`/`J` move project · `r` reset |

`?` shows the effective map. A key value that is a chord (`"a s"`) or a modified key (`C-n`) is
a top-level binding, so old-style overrides keep working.

**Start popup** (`Space t s`, or any preset): the title names the preset and its skills; name, repo, agent (opencode/claude/codex), mode (`←`/`→` through that agent's modes), model (`Enter` opens a filterable picker: type `opus` or `gpt 5.4`; for claude/codex type the name; `Backspace` = default), prompt. **Message popup** (`Space m`): `Tab` cycles the mode (`unchanged` → each mode), `C-o` picks a model; both default to unchanged, so a plain `Enter` sends as before.

## How it works

`fleet-core` (no terminal code) runs three collector families concurrently and
joins them local-first:

| family | adapter | reads |
|---|---|---|
| agents | opencode | process table, `~/.local/share/opencode/opencode.db` (read-only; session, activity, model of the last message), the plugin's state files (`agents/<pid>.json`, incl. its control endpoint), the HTTP API of fleet-started agents, a `GET /api/plan` probe on each listening port (Plannotator) |
| reviews | gitlab, github | `glab api` / `gh pr list` + GraphQL threads: open MRs/PRs, approvals, resolved/unresolved threads (cached 60 s, refreshed in the background) |
| worktrees | git | `git worktree list --porcelain`, status, ahead/behind |

plus the process host (tmux today, behind `fleet_core::hosts`: one session per workspace with
windows `agent` and `term-N`, grouped viewer sessions for every view) and the registry of tasks,
workspaces, agents and terminals. The join walks pid → host window → workspace → task → branch
→ review; an agent nobody registered is shown untracked. Every type in `fleet_core::model` is `Serialize`,
so `fleet status --json`, the server's lists and the TUI all render the same
data. The server (`fleet_core::server`) owns the loop and serves the snapshot
as lists (`fleet_core::lists`: `split` a snapshot into lists, `assemble` them
back); the TUI and the CLI fetch the lists and follow `GET /v1/events`
(Server-Sent Events, one `changed` event per tick naming the lists that moved),
falling back to an in-process snapshot when no server answers. The desktop app
reads the same lists and makes its changes through the write routes
(`fleet_core::server::ops`); `fleet_core::filter` filters a list by query, and
`server::openapi` / `openapi_ts` produce the contract and its TypeScript types. Status rules live in `status.rs` and are unit-tested on
fixtures captured from a real machine.

For the whole architecture in pictures (the parts, a state diagram for every lifecycle, and
sequence diagrams of the main flows), with no code knowledge needed, see
[`docs/architecture.md`](docs/architecture.md). `DESIGN.md` holds the original design (screens,
state model, sequence diagrams).

## Status

v0.4, built for one person's workflow (opencode + tmux + GitLab/GitHub). Issues and PRs welcome at
[github.com/FeiyouG/fleet](https://github.com/FeiyouG/fleet).

## License

[MIT](LICENSE)
