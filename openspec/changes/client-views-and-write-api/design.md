# Design: client-owned views, a write API, and reliable agent starts

## Context

fleet runs one server per data directory. It serves read-only lists of the last snapshot
over HTTP, with ETags and an SSE stream naming the lists that changed (`openspec/specs/server`).
Clients are the TUI, the read-only CLI and the desktop app. Writes run in each client's own
process. View settings are shared through `views.json`.

The aim is that fleet behaves like a small distributed system: the server is the only owner
of fleet's state and the only place that changes it; clients are stateless towards each
other; and the contract between them is one machine-readable document that a web or phone
client could be generated from.

## Decisions

### D1. Fleet state versus client state

| Kind | Examples | Owner | Shared |
|---|---|---|---|
| Fleet state | tasks, workspaces, agents, terminals, machines, reviews, project pins and order | server (registry) | every client |
| Client state | group, sort, status filter, folds, project/machine/task scope, text filter, selection, current tab | each client | never |

Rule: a change that only changes what one screen shows never leaves that client. A change to
fleet state is an explicit request to the server. This is the same split as a REST resource
and a browser's query string.

Project pins and order are fleet state because they are about projects ("monid comes
first"), are set deliberately, and the user expects them everywhere. Folds are client state
even though they are saved: folding a section in one window is not a statement about the
project.

Alternatives considered: (a) keep `views.json` shared but separate per client id — still a
shared file with no owner, and a phone cannot read it; (b) store client state on the server
keyed by client — the server would hold state it cannot reason about and that leaks between
sessions; a client that wants to remember its view can do so locally.

### D2. Client view state storage

- TUI: `<state dir>/tui.json` (`$XDG_STATE_HOME/fleet`, or `~/.local/state/fleet`), one
  `ViewPrefs` per tab plus the project and machine scopes, written on change (atomic rename),
  read at start. Two TUIs at once: the last one to change a setting wins the file, and
  neither re-reads it while running, so they never fight on screen.
- Desktop: `localStorage` key `fleet.views.v1`.
- Seeding: when the client's own store is missing, it seeds from `views.json` once if that
  exists, so users keep their setup. fleet never writes `views.json` again.

### D3. Project order in the registry

Table `projects(name TEXT PRIMARY KEY, pinned INTEGER, position INTEGER)`; schema version
bump. On first open, the `projects` block of `views.json` is imported. Served as a list
resource `GET /v1/projects` (name, pinned, position, configured) with an ETag and a `changed`
event, and changed by `PATCH /v1/projects/{name}` `{pinned?, position?}`. Moving a project
renumbers the others in one transaction.

### D4. List filters on the server

Each list route accepts, where they apply:

| Parameter | Meaning |
|---|---|
| `project` | only rows of this project (`-` for rows outside every project) |
| `status` | `needs_you`, `working`, `idle`, `ready`, `failed`, `merged` |
| `machine` | machine name, or `provider:<name>` |
| `task` | task name (old names accepted) |
| `q` | case-insensitive substring of the row's name, title or branch |

Filters are pure functions of the snapshot and the query, so the response is cacheable and the
ETag is the hash of the filtered body. Unknown parameters are ignored; a bad value is `400`.
The TUI and the desktop app keep their own in-memory filtering for instant feedback, using the
same filter function from fleet-core.

### D5. Write routes

Writes run on the server, on a fresh in-process snapshot, through the same fleet-core
functions as the CLI and TUI, then trigger a tick. Long operations still answer when done
(the longest, start, is seconds); none holds a lock across awaits.

| Route | Body → response | Before |
|---|---|---|
| `GET /v1/config` | → `ConfigInfo` | `config_info` |
| `GET /v1/choices?project&agent` | → choices | `choices` |
| `POST /v1/tasks` | `NewTask` → `Created` (201) | `new_task` |
| `PATCH /v1/tasks/{name}` | `{name?, title?, context?}` → `TaskRef` | `rename_task`, `task_edit` |
| `POST /v1/tasks/{name}/agents` | `AgentAdd` → `AddressRef` (201) | `agent_add` |
| `POST /v1/review-agents` | `{review, project?}` → `Message` | `review_start` |
| `POST /v1/addresses/{addr}/terminals` | `TermAdd` → `AddressRef` (201) | `term_add` |
| `POST /v1/addresses/{addr}/messages` | `{text, mode?, model?}` → 204 | `task_send` |
| `POST /v1/addresses/{addr}/stop` | → 204 | `task_stop` |
| `POST /v1/addresses/{addr}/restart` | `{mode?}` → 204 | `task_restart` |
| `PUT /v1/addresses/{addr}/model` | `{model}` → 204 | `task_model` |
| `GET /v1/addresses/{addr}/models` | → `[string]` | `task_models` |
| `POST /v1/addresses/{addr}/push` | → `Message` | `task_push` |
| `POST /v1/addresses/{addr}/pull` | `{from?}` → 204 | `task_pull` |
| `GET /v1/addresses/{addr}/changes` | → `[FileDiff]` | `task_changes` |
| `POST /v1/addresses/{addr}/close-plans` | `{force?}` → `AddrClosePlan` | `task_close_plan` |
| `POST /v1/close-plans` | `{target, force?}` → `ClosePlanView` | `close_plan` |
| `POST /v1/gc-plans` | → `GcPlanView` | `gc_plan` |
| `POST /v1/plans/{id}/apply` | → `Message` | `*_apply` |
| `POST /v1/machines/{name}/{verb}` | → `Message` | `machine_action` |
| `PUT /v1/projects` | `{order, pinned}` → 204 | `views_set_projects` |
| `PATCH /v1/projects/{name}` | `{pinned?, position?}` → 204 | — |

`{addr}` is a fleet address (`fix-a`, `fix-a/opencode/term-2`); it may contain `/`, so the
route is a catch-all whose last segment is the action. Plans are kept in
memory for 10 minutes; applying an expired or unknown id is `404`; a plan is applied at most
once (`409` the second time).

What stays in the desktop process: the terminal PTY (`terminal.rs`), focusing a tmux window,
opening an editor, and reading screen lines for previews (they act on the user's local
desktop session, not on fleet state).

Errors: `application/problem+json` `{type, title, status, detail}` (plus `error`, the same
text, for 0.4 clients); fleet's error chain goes in `detail`. `400` bad input, `404` unknown
task/address/plan, `409` conflict (name taken, plan applied), `422` refused by a guard rail or
failed (unpushed work, a git or machine failure), `500` only for a server bug. fleet's errors
are classified by their message (`ops::classify`); typed errors in `cmd` are a later step.

Idempotency: `POST /v1/tasks`, `/agents` and `/terminals` accept `Idempotency-Key`; the
server remembers key → response for 10 minutes and answers a repeat with the first response.

### D6. OpenAPI and generated types

`schemars` derives JSON Schemas (2020-12, as OpenAPI 3.1 uses) from the Rust request and
response types; `server::openapi` holds the route table next to the routers and builds the
document, served at `GET /v1/openapi.json` (no token, it holds no data) and committed at
`openapi/fleet.json`. `server::openapi_ts` turns its schemas into the desktop app's
`src/api/generated.ts` (fleet-core does it, so no Node tool is needed: `openapi-typescript`
does not run with the TypeScript 7 the app builds with); `types.ts` re-exports from it. Rust
tests fail when either committed file differs from what the code generates;
`FLEET_BLESS=1 cargo test -p fleet-core openapi` rewrites both. Request fields that may be
left out are optional in the schema (`skip_serializing_if`), so clients send only what they
set.

### D7. Agent ports

- `free_port` stays (bind `127.0.0.1:0`), and a new `port_holder(port)` reports the pid that
  listens on a port (`lsof -nP -iTCP:<port> -sTCP:LISTEN -t`, through the machine for remote
  workspaces).
- On start and restart: if the recorded port is free, use it. If it is held by a process that
  belongs to this agent (its cwd is the workspace path and its command line is the agent's
  harness), stop it (TERM, wait up to 5 s, KILL). Otherwise pick a fresh port and record it
  with `set_agent_port`.
- Restart waits until the previous run's process tree has exited (up to 5 s after the reset)
  before sending the new launch line, and fails with a clear message if it does not.

### D8. Safe rename

- The target folder must not exist. An existing symlink at the target is accepted only when it
  is one of this task's own old paths, and it is removed first; anything else fails before
  anything changes, naming the folder.
- The source is canonicalized; paths are stored canonical.
- Every old path of the workspace is re-pointed at the new real folder, so there are no chains.
- Steps run in order branch → folder → symlinks → tmux → registry. When a later step fails,
  the earlier ones are undone in reverse order and the error names the step.
- `apply_pending` runs at the start of every write that reaches a machine and in the server's
  machine refresh; a second rename while one is pending replaces the pending target instead of
  stacking.

## Risks

- **The server now changes state.** It runs as the user with the same rights as the CLI. It
  listens on loopback with a bearer token; that does not change. Binding to a non-loopback
  address is already allowed and is now more powerful: the README warns.
- **Old clients against a new server and the other way round.** Build identity already makes a
  client refuse a server of another build; the desktop app keeps that.
- **Two TUIs saving `tui.json`.** Last writer wins; it is one person's preferences.

## Overlap with portable-credentials

Both changes modify desktop "Actions run like the TUI's". This change's version includes the
credentials verb from portable-credentials (now a server machine action), so archive it after
portable-credentials, or merge the two texts when archiving.

## Migration

- `views.json`: imported into the registry (projects) and the clients' own stores (views) on
  first run, then left untouched.
- No registry migration for tasks.
