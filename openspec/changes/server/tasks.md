## 0. Setup

- [x] 0.1 Measure a tick on the author's machine (10 warm ticks); record in design.md Q5
- [x] 0.2 Worktree + branch `feat/server`; `openspec new change server`
- [x] 0.3 Change artifacts (proposal, design, spec, tasks); `openspec validate --all --strict`

## 1. Server core (`crates/fleet-core/src/server`)

- [x] 1.1 `mod.rs`: `Opts`, `Server`, `run()`: snapshot loop, attached/unattached interval, overrun stretch, `last_snapshot_ms` (forge keeps its normal cache while unattached, see design Q5)
- [x] 1.2 `api.rs`: axum router, bearer token layer, `/v1/health`, `/v1/fleet`, `/v1/events` (SSE, attach counting), `/v1/persist`
- [x] 1.3 `discovery.rs`: `server.json`, `server.token`, stale detection, removal on exit
- [x] 1.4 exit-unattached timer, `persist`, SIGTERM/SIGINT shutdown
- [x] 1.5 `fork()`: `current_exe()` `server start --foreground …`, new process group, `server.log`

## 2. Client (`crates/fleet-core/src/server/client.rs`)

- [x] 2.1 `Client::connect(explicit)`: `--server`/`$FLEET_SERVER` or `server.json`; None on absent, refused, 401, version mismatch (one hint)
- [x] 2.2 `fleet()`, `persist()`, `events()` (SSE parser over `reqwest` byte stream)

## 3. Config

- [x] 3.1 `config/default/server/mod.lua`, `Config.server: ServerConfig`, `validate.rs` TOP + SERVER keys
- [x] 3.2 `defaults.refresh_secs = 5` (measured 3.6 s median tick), comment, test updated
- [x] 3.3 `keys.detach = "q"` under the leader (`D` clashes with `machine.delete`)

## 4. CLI (`crates/fleet/src/cli.rs`)

- [x] 4.1 `fleet server start [--foreground] [--bind] [--exit-unattached]`, `kill`, `status [--json]`, `token`
- [x] 4.2 `fleet attach` / `fleet a` aliases of the TUI; global `--server URL`
- [x] 4.3 Read commands use the client with in-process fallback; `--server` never falls back; writes bail on `--server`

## 5. TUI (`crates/fleet/src/tui`)

- [x] 5.1 Background task: connect, fork on absent (`auto_start`), subscribe, pull on `snapshot` event, reconnect with backoff, in-process fallback
- [x] 5.2 Footer word: `attached` / `no server` / `reconnecting`
- [x] 5.3 `detach` action: `persist()` then exit

## 6. Tests

- [x] 6.1 Unit: SSE parser, interval choice (`next_interval`), config stamp, same config file; integration: token 401, exit-unattached timer, stale `server.json`; e2e: version mismatch
- [x] 6.2 Integration `crates/fleet-core/tests/server.rs`
- [x] 6.3 `scripts/e2e-close.sh` exports `FLEET_NO_SERVER=1`; new `scripts/e2e-server.sh` (48 checks)

## 7. Docs

- [x] 7.1 README: "The server" section (tmux table), Commands, TUI key
- [x] 7.2 `openspec validate --all --strict`; `cargo fmt && cargo test`; clippy; both e2e scripts

## 8. Review fixes (PR #4)

- [x] 8.1 `agent stop` / `agent attach` act on an in-process snapshot (e2e 3b)
- [x] 8.2 `POST /v1/refresh`; TUI `r`, `R` and after-action refresh ask the server while attached; close and gc re-plan on `snapshot(true)` (tests/server.rs, e2e 9)
- [x] 8.3 Config hot reload, `config_error`, `config_path` check; first tick waits for the forge (tests/server.rs, e2e 2)
- [x] 8.4 Build identity (`Health.build`), TUI falls back when `/v1/fleet` fails after connecting (e2e 10)
- [x] 8.5 exit-unattached counts from the last detach (`attach_gen`, tests/server.rs); doc comment on `unattached_refresh_secs`
