# Design: the fleet server

Approved plan: "Fleet supervisor: can an agent oversee all local agents through fleet, and
how", revision 9 (2026-12-02). This file keeps the decisions and the evidence; the
requirements are in `specs/server/spec.md`.

## Background (terms used below)

- **client**: a `fleet` process that reads from the server: the TUI, a one-shot read command
  (`status`, `agent list`, `review list`, `tmux list`, `worktree list`, `project list`), or
  anything that speaks HTTP.
- **attached client**: a client holding an open `GET /v1/events` stream. The TUI attaches;
  one-shot commands do not.
- **tick**: one `Engine::snapshot`: process table, `lsof`, `tmux list-panes`, `git` per
  worktree, `fleet.db`, state files, `GET /session/status` per opencode agent, the forge
  when its cache expired, joined into one `Fleet`.
- **exit-unattached**: tmux option name, "the server will exit when there are no attached
  clients". **exit-empty**: tmux's default, "exit when there are no active sessions".
- **persist**: the server flag that turns exit-unattached off on a running server.

## Q1. Scope: the split only

Decided. This change moves the loop and caches into a server and makes the TUI and read
commands its clients. Nothing else changes for the user. Automation rules, agent restart,
permission answering, host metrics, a supervisor session, credentials and a hub are later
changes on top of this process.

## Q2. Lifecycle: copy tmux

How tmux does it (`man tmux`, 3.7c): every `tmux` command is a client. It connects to the
server socket (`/tmp/tmux-<uid>/default`); if nothing answers it forks a server into the
background (`tmux -D` keeps it in the foreground) and connects. The server owns the state;
clients draw and send keys. `detach` closes a client and leaves the server; `attach` connects
a new one. The server exits when it has no sessions (`exit-empty on`, default) or, with
`exit-unattached on`, when no client is attached. `kill-server` ends it; `list-clients` shows
who is attached.

| tmux | fleet |
|---|---|
| `tmux` (no server yet) | `fleet`: forks `fleet server start --foreground --exit-unattached N` and attaches |
| `tmux attach` / `tmux a` | `fleet`, `fleet attach`, `fleet a` |
| `tmux start-server` / `tmux new -d` | `fleet server start` (persistent) |
| `tmux -D` | `fleet server start --foreground` |
| `prefix d` | `Space q` in the TUI (`keys.detach`): TUI exits, server stays |
| last client gone with `exit-unattached on` | `q`: a TUI-forked server exits `exit_unattached_secs` later unless someone re-attaches |
| `tmux kill-server` | `fleet server kill` |
| `tmux list-clients` / `info` | `fleet server status` |
| `tmux -L name` / `-S path` | `fleet --server URL` |

Options considered: always-on launchd service (always on, plist, PATH capture, not "only
when I ask"); never auto-start (CLI stays cold until you remember); first TUI is the server
(killing one TUI breaks the others). The tmux model was chosen because it is what the user
asked for and matches the tool they already live in.

When the credential version lands the rule becomes tmux's default `exit-empty`: exit when no
client is attached **and** no agent depends on the server.

### Q2b. Detach key

`Space` is already fleet's leader (`config/default/keys/mod.lua`). Shipped binding:
`keys.detach = "q"` under the leader (`Space q`): `q` quits, `Space q` quits and keeps the
server. tmux-like (`C-b d`), never accidental, overridable in `init.lua` like every key.
The plan said `Space D`; that clashes with `machine.delete = "D"`, which is itself a
leader-menu entry on machine rows, and the keymap rejects same-key same-rows clashes
(`crates/fleet/src/tui/keys.rs`). `Space d` clashes with `agent.diff` on agent rows.

## Q3. Wire protocol: HTTP JSON + SSE over TCP

tmux's protocol is a unix socket with a small binary frame format (`imsg`), local only;
"remote tmux" is `ssh` into the box and run the client there. That cannot do what fleet
needs next: a local UI reading a remote server, web or script clients, and loopback HTTP
routes for agents (model, MCP and git proxies in the credential version).

Decided: HTTP/1.1, JSON bodies, Server-Sent Events for push, a bearer token, bound to
`127.0.0.1:7788` by default. Remote reads: `ssh -L 7788:127.0.0.1:7788 box` and
`fleet --server http://127.0.0.1:7788` with the box's token. `--bind 0.0.0.0` is allowed and
prints an "unencrypted" warning; TLS or Tailscale is a later change. Server: `axum 0.8`.
Client: `reqwest` (already a dependency) with the `stream` feature; SSE is parsed from the
byte stream. Universal (curl, browsers, scripts, agents), remote-capable, same shape as
opencode's own server which fleet already consumes. `ssh -t box fleet` (tmux's own remote
recipe) keeps working for free.

Alternatives rejected: newline-delimited JSON over a unix socket (no browser, no remote,
needs an HTTP adapter later anyway), WebSocket JSON-RPC (no curl, custom framing),
gRPC (generated clients everywhere).

### Routes

```
GET  /v1/health   -> Health { version, pid, started_at, started_by, exit_unattached_secs,
                     persist, last_snapshot_at, last_snapshot_ms, refresh_secs, attached,
                     served_requests, config_loaded_at }
GET  /v1/fleet    -> Fleet (identical to `fleet status --json`)
GET  /v1/events   -> text/event-stream: `event: snapshot` + `data: {"taken_at": ...}` per
                     tick, `: ping` every 15 s. Holding it open = attached.
POST /v1/persist  -> 204, turns exit-unattached off
```

Every route requires `Authorization: Bearer <token>`; otherwise 401 with a JSON error naming
the token file. The `snapshot` event is small on purpose: clients pull `/v1/fleet` after it,
so a slow client never backs up the server.

### Discovery

On bind the server writes `<data dir>/server.json` (`{ url, pid, version, started_by,
started_at }`, mode 0600) and creates `<data dir>/server.token` (32 random bytes, hex, 0600)
if missing. `server.json` is removed on clean exit; a reader treats it as stale when
`GET /v1/health` fails. The data dir honours `$FLEET_DATA_DIR`, so tests get their own
server.

### Version policy

A client whose `CARGO_PKG_VERSION` differs from `Health.version` prints one hint
(`fleet: server is X, this binary is Y, run: fleet server kill`) and falls back in-process.

## Q4. One binary

`fleet server start` forks `current_exe()` with `server start --foreground …` into a new
process group with stdio redirected to `server.log`, exactly as `tmux` forks `tmux`. No
separate `fleetd` binary: one version to install, one name in the docs. `ps` shows the full
argv (`fleet server start --foreground`), and `pgrep -f 'fleet server'` finds it.

## Q5. CPU and memory

The loop moves, it is not added: today's TUI already ticks every `refresh_secs`. The server
replaces one loop per TUI plus one cold rebuild per CLI call with one loop per machine.

Measured on the author's laptop, 2026-12-02, real config (5 projects, 31 overview rows,
33 opencode processes, 70 tmux panes), 10 warm ticks [LOCAL]:

| | min | median | max |
|---|---|---|---|
| `Engine::snapshot(false)` | 3381 ms | 3644 ms | 4711 ms |

Breakdown of one tick: process table 3-8 ms, `tmux list-panes` 6-68 ms, `lsof` over 33 pids
40-100 ms, `git` per project 55-370 ms, except **monid-services with 23 worktrees:
1.7-2.1 s** (23 concurrent `git` processes on a large repo). The git collector is the cost;
the Rust side is milliseconds.

Consequences in this change:

- The shipped attached interval is **5 s** (`defaults.refresh_secs = 5`), not the 3 s the
  plan started from: a 3 s sleep after a 3.6 s tick is a 55 % duty cycle. 5 s gives ~40 %.
  Users with small repos can set 3 or 2 in `init.lua`.
- While nobody is attached the interval is `server.unattached_refresh_secs` (30). The forge
  keeps its normal 60 s cache: the plan said "not polled while unattached", but one-shot reads
  (`fleet review list`) do not attach and would never see a review from a persistent server
  nobody is looking at. At 30 s ticks the forge is asked at most once per `review_ttl_secs`.
- `Health.last_snapshot_ms` and `fleet server status` show the tick duration, so the number
  is visible instead of guessed.
- If a tick takes longer than the interval, the next sleep is stretched to
  `2 * last_snapshot_ms` and a warning is logged; the loop cannot pile up.

Later (collector changes, not this change): `git status` only for worktrees whose mtime
changed; skip `lsof` for agents whose state file carries `server_url`; FSEvents instead of
polling.

## Q6. Fit with the credential version

| The credential version needs | This change provides | Added later |
|---|---|---|
| one always-on local process | `fleet server`, persistent after `fleet server start` or `Space q` | a second timer in the same loop |
| loopback HTTP for agents | axum on `127.0.0.1:7788`, token, `server.json` | routes `/model/*`, `/mcp/*`, `/git/*` on the same router |
| client auth | `server.token` | per-agent grant tokens |
| stay alive while agents depend on it | `exit-unattached` + `persist` | `exit-empty`: attached clients or live grants keep it up |
| config | `server` table | `server.credentials` |
| remote management | `--server URL`, ssh tunnel | TLS or Tailscale |

Nothing in this change has to be undone for that version.

## Later

Credentials on this server; writes over HTTP (`POST /v1/actions`); TLS or Tailscale;
`fleet server install` for launchd; an OpenAPI document; collector optimizations from Q5;
automation rules, agent restart, agent permit, host metrics, supervisor session.
