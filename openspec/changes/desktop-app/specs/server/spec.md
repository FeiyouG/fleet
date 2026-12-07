## MODIFIED Requirements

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

## ADDED Requirements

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
