## Why

The snapshot loop lives inside the TUI (`crates/fleet/src/tui/app.rs`). When the TUI is
closed nothing observes the agents; every one-shot CLI call (`fleet status`, `fleet agent
list`) rebuilds the whole picture from scratch with cold caches (15.6 s measured for
`--project monid-services` on 2026-11-17); every extra TUI is another loop; and no other
frontend (a web page, a remote machine, an agent) can read fleet's state at all.

The next version needs a background process that polls on a timer and holds credentials for
agents. That process has to exist first, with the same shape, before anything can be built
on it.

## What Changes

- New **fleet server**: the same `fleet` binary run as `fleet server start`. It owns the
  snapshot loop and the Engine caches and serves the latest `Fleet` over HTTP on
  `127.0.0.1:7788` (JSON + Server-Sent Events, bearer token).
- The server's lifecycle copies tmux: the first client (`fleet`) forks a server when none
  runs and attaches; a server forked that way exits shortly after its last client leaves
  (`exit-unattached`); `Space q` in the TUI detaches and keeps it; `fleet server start`
  starts a persistent one; `fleet server kill` ends it; `fleet server status` lists it.
- The TUI and the read-only CLI commands become clients: they read the server's last
  snapshot and fall back to today's in-process snapshot when no server is reachable.
- Write commands (`agent start|send|stop`, `review start`, `close`, `gc`) are unchanged
  and stay in-process.
- `fleet --server URL` (or `$FLEET_SERVER`) talks to a specific server, e.g. one on another
  machine through an ssh tunnel. Reads only.
- Shipped `defaults.refresh_secs` becomes the attached interval; a new `server` config table
  holds the lifecycle and listen settings; a slower interval applies while nobody is
  attached (the forge keeps its normal cache so one-shot reads still see reviews).
- Behaviour visible to the user is otherwise identical: same tabs, same command output,
  same banners.

## Capabilities

### New Capabilities
- `server`: the server process, its HTTP API, discovery file and token, tmux-style
  lifecycle, the client with in-process fallback, and the `server` config table.

### Modified Capabilities
- none: no existing spec in `openspec/specs/` covers the TUI loop or the CLI snapshot path.

## Impact

- `crates/fleet-core`: new `server` module (loop, API, discovery, client). New
  dependencies `axum`, `tokio-stream`; `tokio` gains `net` and `signal`; `reqwest` gains
  `stream`.
- `crates/fleet`: `fleet server …`, `fleet attach` (alias `a`), `--server URL`; the TUI
  subscribes to the server; read commands use the client.
- `config/default/server/mod.lua` (new), `config/default/defaults/mod.lua`
  (`refresh_secs`), `config/default/keys/mod.lua` (`detach`).
- New files in the data dir while a server runs: `server.json`, `server.token`,
  `server.log`.
- README: new section "The server"; `scripts/e2e-server.sh`; `scripts/e2e-close.sh`
  runs with `FLEET_NO_SERVER=1`.
- Not in this change: writes over HTTP, TLS, launchd, credentials, automation rules.
