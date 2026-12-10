# server Specification

## Purpose
Run the snapshot loop in one long-lived process per machine (the fleet server), let the TUI
and the read-only CLI read from it, and give that server a tmux-style lifecycle: forked by
the first client, detachable, killable, listable. Behaviour visible to the user stays the
same.

## Requirements

### Requirement: One server per data directory
Fleet SHALL run at most one server per data directory. The server SHALL write
`<data dir>/server.json` (`url`, `pid`, `version`, `started_by`, `started_at`, mode 0600)
when it binds and remove it on clean exit. A second server that fails to bind MUST exit
with status 1 and a message naming the running server's pid and how it was started.

#### Scenario: Second start refused
- **WHEN** a server is listening and the user runs `fleet server start`
- **THEN** the command prints that a server is already running (pid, started by) and exits 1

#### Scenario: Stale discovery file
- **WHEN** `server.json` exists but `GET /v1/health` at its URL fails
- **THEN** clients treat the file as absent and a new server overwrites it

### Requirement: HTTP API with a bearer token
The server SHALL serve `GET /v1/health`, `GET /v1/events`, `POST /v1/persist`,
`POST /v1/refresh`, the lists `GET /v1/meta`, `/v1/agents`, `/v1/panes`, `/v1/worktrees`,
`/v1/reviews`, `/v1/machines`, `/v1/tasks`, and `GET /v1/reviews/{key}` over HTTP/1.1 on
`server.listen` (shipped `127.0.0.1:7788`). Every route MUST require
`Authorization: Bearer <token>` where the token is the content of `<data dir>/server.token`
(created on first start, 32 random bytes as hex, mode 0600). Each list SHALL be built from the
last snapshot, hold every row once, and point at rows of other lists by key; joined back, the
lists MUST equal the snapshot `fleet status --json` prints. Each list response SHALL carry an
ETag, and a request whose `If-None-Match` matches it MUST get `304` with no body. Responses
SHALL be gzip-compressed when the client accepts it, except the event stream.
`GET /v1/events` MUST be a `text/event-stream` that emits one `changed` event per tick
naming the lists whose ETag changed (every list, to a client that fell behind and missed
events), and a comment ping at least every 15 seconds.
`POST /v1/refresh` with a JSON body `{"reviews": bool, "machines": bool}` (both optional) MUST
answer 202, drop the named caches and run a tick at once. The server SHALL keep only the
newest snapshot and its lists.

#### Scenario: Missing token
- **WHEN** a request arrives without a valid bearer token
- **THEN** the server answers 401 with a JSON error that names the token file

#### Scenario: Refresh
- **WHEN** a client posts `{"reviews": true}` to `/v1/refresh` while the server sleeps in the unattached interval
- **THEN** the server asks the forge again and a tick runs within seconds, not after the interval

#### Scenario: Unchanged list
- **WHEN** a client asks for `/v1/agents` with the ETag it got last and no agent changed
- **THEN** the server answers 304 with no body

#### Scenario: One agent changes
- **WHEN** an agent goes from working to waiting on a plan
- **THEN** the next `changed` event names `agents` and `worktrees` but not `reviews` or `machines`

#### Scenario: Snapshot equality
- **WHEN** a client fetches every list after one tick and joins them by key
- **THEN** the result equals the `Fleet` of that tick, and `GET /v1/fleet` (removed) answers 404

### Requirement: Snapshot loop with attached and unattached intervals
The server SHALL run `Engine::snapshot` in a loop. While at least one client holds
`GET /v1/events` open the interval SHALL be `defaults.refresh_secs` (shipped 5). While no
client is attached the interval SHALL be `server.unattached_refresh_secs` (shipped 30); the
forge keeps its normal cache (`defaults.review_ttl_secs`), so one-shot reads such as
`fleet review list`, which do not attach, still see reviews. When a tick lasts longer than the interval, the next sleep
SHALL be stretched to twice the tick's duration and a warning logged. `Health` SHALL report
`last_snapshot_at` and `last_snapshot_ms`.

#### Scenario: First tick waits for the forge
- **WHEN** a server has just started (or reloaded its config) and runs its first tick
- **THEN** that tick waits for the review list, so `fleet review list` right after `fleet server start` shows the open reviews

#### Scenario: First attach after idling
- **WHEN** a client opens `/v1/events` while the server is in the unattached interval
- **THEN** a tick runs at once and the interval returns to `defaults.refresh_secs`

#### Scenario: Overrun
- **WHEN** a tick takes 8 s and the interval is 5 s
- **THEN** the next sleep is 16 s and the log contains a warning with the tick duration

### Requirement: Config hot reload
A server started from a config file SHALL compare, before every tick, the path, modification
time and size of every file under that file's folder (hidden entries skipped) and reload the
config when they changed. A config that loads SHALL replace the running one (a new Engine) and
move `Health.config_loaded_at`. A config that fails to load MUST leave the running config in
place and SHALL be reported in `Health.config_error` (and by `fleet server status` when the
client's own config loads). A changed
`server.listen` SHALL be logged as needing a restart.

#### Scenario: Edit applied
- **WHEN** a persistent server runs and the user adds a project to `init.lua`
- **THEN** within one tick `fleet project list` and the TUI show the project's worktrees

#### Scenario: Broken edit
- **WHEN** the user saves an `init.lua` that does not load
- **THEN** the server keeps the previous config and `GET /v1/health` reports the error in `config_error`

### Requirement: Build identity
`Health` and `server.json` SHALL carry `build`: the version plus the server executable's
modification time. A client SHALL use a server it found through `server.json` only when the
build equals its own, and a server named with `--server` / `$FLEET_SERVER` only when the
version equals its own.

#### Scenario: Rebuilt binary
- **WHEN** fleet was rebuilt while a server from the previous build runs
- **THEN** read commands print `fleet: the server runs another build of fleet (X, this is Y); run: fleet server kill` once and snapshot in-process

### Requirement: tmux-style lifecycle
`fleet` (the TUI) SHALL connect to the running server or, when `server.auto_start` is true
and none runs, fork `fleet server start --foreground --exit-unattached <secs>` into its own
process group and connect to it. A server started with `--exit-unattached` SHALL exit that
many seconds after its last attached client disconnects unless a client attaches again or
`POST /v1/persist` was called. `fleet server start` (without `--foreground`) SHALL fork a
persistent server. `fleet server kill` SHALL terminate the running server. `fleet server
status` SHALL print pid, URL, how it was started, attached client count, last snapshot age
and duration, and the counts of the last snapshot. `fleet attach` and `fleet a` SHALL be
aliases of the TUI.

#### Scenario: Quit the last TUI
- **WHEN** a TUI-forked server has one attached client and that client quits
- **THEN** the server exits after `exit_unattached_secs` and removes `server.json`

#### Scenario: Re-attach in time
- **WHEN** a client attaches before `exit_unattached_secs` elapsed
- **THEN** the server keeps running

#### Scenario: Detach
- **WHEN** the user presses the `detach` key (shipped `Space q`) in the TUI
- **THEN** the TUI calls `POST /v1/persist`, exits, and the server keeps running

#### Scenario: Kill
- **WHEN** the user runs `fleet server kill`
- **THEN** the server process ends within 5 s and `fleet server status` reports no server

### Requirement: Clients fall back in-process
The TUI and the read-only commands (`status`, `agent list`, `review list`, `tmux list`,
`worktree list`, `project list`) SHALL read the snapshot from the server when
`server.enabled` is true, `FLEET_NO_SERVER` is unset, and a server with the same version
answers and reads the same config file. Otherwise they SHALL compute the snapshot in-process
exactly as before this change, and the TUI SHALL show `no server` in its footer. When the
server is another build the client SHALL print one hint naming both builds; when it reads
another config file, one hint naming both paths. When reading the lists fails right after the TUI
connects, the TUI SHALL say so and snapshot in-process for the rest of the session. Write
commands (including `agent stop`, `agent attach`, and close and gc from the TUI) SHALL act on an
in-process snapshot in every case. While attached, the TUI SHALL ask the server for a new
snapshot (`POST /v1/refresh`) instead of snapshotting with its own caches.

#### Scenario: Server absent, auto-start off
- **WHEN** `server.auto_start = false` and no server runs
- **THEN** `fleet` and `fleet agent list` produce the same output as before this change

#### Scenario: FLEET_NO_SERVER
- **WHEN** `FLEET_NO_SERVER=1` is set
- **THEN** no client reads `server.json`, connects, or forks a server

#### Scenario: Version mismatch
- **WHEN** the server reports a different build than the client binary
- **THEN** the client prints `fleet: the server runs another build of fleet (X, this is Y); run: fleet server kill` once and continues in-process

#### Scenario: Stop right after start
- **WHEN** a persistent server runs and the user runs `fleet agent start s1` then `fleet agent stop s1`
- **THEN** the agent stops, whatever the server's last tick contains

#### Scenario: gc from an attached TUI
- **WHEN** the gc dry run lists worktrees whose reviews are merged and the user applies it
- **THEN** those worktrees are closed, not skipped as changed since the dry run

#### Scenario: Another config file
- **WHEN** a server reads `~/.config/fleet/init.lua` and the user runs `fleet --config other.lua agent list`
- **THEN** the command prints one hint and snapshots in-process

### Requirement: Explicit server URL
`fleet --server URL` (or `$FLEET_SERVER`) SHALL make read commands and the TUI use that
server, with the token from `$FLEET_SERVER_TOKEN` or `<data dir>/server.token`. When that
server is unreachable the command MUST fail instead of falling back. Write commands MUST
fail with a message that writes against a remote server are not supported.

#### Scenario: Remote through a tunnel
- **WHEN** `ssh -L 7788:127.0.0.1:7788 box` is open and the user runs
  `FLEET_SERVER_TOKEN=<box token> fleet --server http://127.0.0.1:7788 agent list`
- **THEN** the table shows the box's agents

### Requirement: Server config table
Config SHALL accept a `server` table with `enabled` (bool, shipped true), `auto_start`
(bool, true), `exit_unattached_secs` (integer, 10), `unattached_refresh_secs` (integer,
30) and `listen` (string, `127.0.0.1:7788`). Unknown keys under `server` MUST be reported
by config validation. `keys.detach` SHALL exist (shipped `q` under the leader).

#### Scenario: Non-loopback listen
- **WHEN** `server.listen` is not a loopback address
- **THEN** the server starts and prints a warning that traffic is unencrypted and the token is required

### Requirement: Review detail
`GET /v1/reviews/{key}` (`{key}` = `<source>!<id>`, e.g. `gitlab:group%2Fproject!514`) SHALL
return the review with its description, CI jobs, threads with their comments and file path and
line (on GitHub, the PR's conversation comments too), and changed files with their diffs,
fetched from the forge with the CLI login fleet uses for reviews. Files and threads SHALL be
read up to 500 each and the detail marked truncated past that. A file's diff SHALL be cut at
2,000 lines and marked truncated. Details SHALL be
cached for `defaults.review_ttl_secs`, at most `server.review_detail_cache` (shipped 50)
entries, the oldest dropped first. An unknown source or key MUST answer 404; a forge failure
MUST answer 502 with the forge's message.

#### Scenario: Unknown source
- **WHEN** a client asks for `/v1/reviews/gitlab:nobody%2Fnothing!1` and no project uses that source
- **THEN** the server answers 404 with a JSON error

#### Scenario: Cached detail
- **WHEN** two clients open the same MR within `review_ttl_secs`
- **THEN** the forge is asked once
