-- The fleet server: one background process per machine that runs the snapshot loop and
-- serves the result to the TUI, the CLI and anything else that speaks HTTP. It works like
-- the tmux server: `fleet` starts one when none runs and attaches; `q` quits and a server
-- the TUI started exits shortly after its last client; `Space q` detaches and keeps it;
-- `fleet server start` starts a persistent one; `fleet server kill` ends it;
-- `fleet server status` lists it.
return {
  enabled = true,                 -- read from a fleet server when one runs (false = every fleet process snapshots by itself)
  auto_start = true,              -- `fleet` forks a server when none runs, like `tmux` does
  exit_unattached_secs = 10,      -- a TUI-forked server exits this long after its last client leaves (tmux: exit-unattached)
  unattached_refresh_secs = 30,   -- snapshot interval while nobody is attached (the forge keeps its review_ttl_secs cache)
  listen = "127.0.0.1:7788",      -- loopback. "0.0.0.0:7788" accepts LAN clients (unencrypted; prefer an ssh tunnel)
  review_detail_cache = 50,       -- MR/PR details (description, CI jobs, threads, diffs) kept in memory for the app's review screen
  credentials_secs = 300,         -- re-read credentials this often and push changed ones to running cloud machines (0 = off)
  stop_agents_after_hours = 12,   -- stop a local agent idle or waiting on you this long; its conversation stays (0 = never)
}
