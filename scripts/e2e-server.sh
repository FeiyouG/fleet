#!/usr/bin/env bash
# End-to-end check of the fleet server against a scratch repo, registry and tmux server.
#
# Same isolation as scripts/e2e-close.sh: own repo, own FLEET_CONFIG_DIR / FLEET_DATA_DIR, a
# stub `opencode` (sleeps; no model is called), a stub `gh`, and a scratch tmux server reached
# only through `t` with an explicit socket. The server binds 127.0.0.1:0 so it never collides
# with a real one; clients find it through the scratch data dir's server.json.
#
# Usage: scripts/e2e-server.sh [path/to/fleet]   (default: target/debug/fleet; cargo build first)
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
FLEET=${1:-$ROOT/target/debug/fleet}
[ -x "$FLEET" ] || { echo "no fleet binary at $FLEET (cargo build first)"; exit 2; }
for c in git tmux sqlite3 rustc curl python3; do command -v $c >/dev/null || { echo "needs $c"; exit 2; }; done

T=$(cd "$(mktemp -d /tmp/fleet-e2e.XXXX)" && pwd -P)
unset TMUX TMUX_PANE FLEET_SERVER FLEET_SERVER_TOKEN FLEET_NO_SERVER
export TMUX_TMPDIR=$T/tmux
SOCK=$TMUX_TMPDIR/tmux-$(id -u)/default
t() { tmux -S "$SOCK" "$@"; }
case "$SOCK" in "$T"/*) ;; *) echo "refusing: socket $SOCK is outside $T"; exit 2 ;; esac
export FLEET_CONFIG_DIR=$T/config FLEET_DATA_DIR=$T/data XDG_DATA_HOME=$T/xdg
mkdir -p "$TMUX_TMPDIR" "$FLEET_CONFIG_DIR" "$FLEET_DATA_DIR" "$XDG_DATA_HOME" "$T/bin"
mkdir -p "$(dirname "$SOCK")"
chmod 700 "$TMUX_TMPDIR" "$(dirname "$SOCK")"
cleanup() {
  # The scratch server by pid from its own discovery file, then the scratch tmux by socket.
  if [ -f "$FLEET_DATA_DIR/server.json" ]; then
    pid=$(python3 -c "import json;print(json.load(open('$FLEET_DATA_DIR/server.json'))['pid'])" 2>/dev/null || true)
    [ -n "${pid:-}" ] && kill "$pid" 2>/dev/null || true
  fi
  [ -S "$SOCK" ] && t kill-server 2>/dev/null || true
  rm -rf "$T"
}
trap cleanup EXIT

PASS=0
ok() { PASS=$((PASS + 1)); echo "  ok  $*"; }
die() { echo "  FAIL $*"; echo "--- last output:"; cat "$T/out" 2>/dev/null || true; echo "--- server.log:"; cat "$FLEET_DATA_DIR/server.log" 2>/dev/null || true; exit 1; }
check() { local what=$1; shift; if "$@"; then ok "$what"; else die "$what"; fi; }
nocheck() { local what=$1; shift; if "$@"; then die "$what"; else ok "$what"; fi; }
# A screen or snapshot shows up when the server's next tick lands, and one snapshot can take
# over a second on a busy machine: poll a shell condition for up to 20 s instead of sleeping.
eventually() { for _ in $(seq 1 40); do eval "$1" && return 0; sleep 0.5; done; return 1; }

# ── stubs ──
cat >"$T/stub.rs" <<'RS'
fn main() { loop { std::thread::sleep(std::time::Duration::from_secs(60)); } }
RS
rustc -O -o "$T/bin/opencode" "$T/stub.rs" 2>/dev/null
# gh: `api graphql` only. Open PRs: one, numbered by $T/prnum (none while it is empty).
# Merged lookups (`-F branch=feat/X`): merged when X is listed in $T/merged.txt with its head.
# Every call logs its caller's command line to $T/gh.log.
: >"$T/prnum"; : >"$T/merged.txt"; : >"$T/gh.log"
cat >"$T/bin/gh" <<SH
#!/bin/sh
echo "\$(ps -o command= -p \$PPID)" >>"$T/gh.log"
b=\$(printf '%s\n' "\$@" | sed -n 's/^branch=feat\///p')
if [ -n "\$b" ]; then
  sha=\$(awk -v n="\$b" '\$1==n{print \$2}' "$T/merged.txt")
  if [ -n "\$sha" ]; then
    echo '{"data":{"repository":{"pullRequests":{"nodes":[{"number":70,"title":"m-'\$b'","headRefName":"feat/'\$b'","baseRefName":"main","state":"MERGED","headRefOid":"'\$sha'","url":"http://x/70"}]}}}}'
  else
    echo '{"data":{"repository":{"pullRequests":{"nodes":[]}}}}'
  fi
  exit 0
fi
n=\$(cat "$T/prnum")
if [ -z "\$n" ]; then nodes=''; else
  nodes='{"number":'\$n',"title":"pr'\$n'","headRefName":"b'\$n'","baseRefName":"main","state":"OPEN","url":"http://x/'\$n'"}'
fi
echo '{"data":{"repository":{"pullRequests":{"pageInfo":{"hasNextPage":false},"nodes":['\$nodes']}}}}'
SH
chmod +x "$T/bin/gh"
export PATH=$T/bin:$PATH

# ── repo, config, tmux server ──
REPO=$T/repo WT=$T/wt ORIGIN=$T/origin.git
export GIT_AUTHOR_NAME=e2e GIT_AUTHOR_EMAIL=e2e@x GIT_COMMITTER_NAME=e2e GIT_COMMITTER_EMAIL=e2e@x
git init -q --bare -b main "$ORIGIN"
git init -q -b main "$REPO"
git -C "$REPO" commit -q --allow-empty -m init
git -C "$REPO" remote add origin "$ORIGIN"
git -C "$REPO" push -q -u origin main
cat >"$FLEET_CONFIG_DIR/init.lua" <<EOF
return {
  defaults = { agent = "opencode", nvim_pane = false, notify = false, refresh_secs = 1 },
  agents = { opencode = { enabled = true }, claude = { enabled = false }, codex = { enabled = false } },
  projects = { { name = "demo", repo = "$REPO", worktrees = "$WT", reviews = "github:e2e/demo" } },
  server = { listen = "127.0.0.1:0", exit_unattached_secs = 1, unattached_refresh_secs = 1 },
}
EOF
printf 'set -g base-index 1\nset -g pane-base-index 0\nset -g default-shell /bin/sh\nset -g default-command /bin/sh\n' >"$T/tmux.conf"
t -f "$T/tmux.conf" new-session -d -s keep -c "$T"
[ "$(t display -p '#{socket_path}')" = "$SOCK" ] || die "scratch tmux socket mismatch"

# ── helpers ──
f() { "$FLEET" "$@" >"$T/out" 2>&1; }
out_has() { grep -q -- "$1" "$T/out"; }
url() { python3 -c "import json;print(json.load(open('$FLEET_DATA_DIR/server.json'))['url'])"; }
spid() { python3 -c "import json;print(json.load(open('$FLEET_DATA_DIR/server.json'))['pid'])"; }
served() { curl -s -H "Authorization: Bearer $(cat "$FLEET_DATA_DIR/server.token")" "$(url)/v1/health" | python3 -c 'import sys,json;print(json.load(sys.stdin)["served_requests"])'; }
# Only an agent working inside the scratch dir: a real agent on this computer whose prompt
# happens to contain the name must never be mistaken for the test's (same rule as e2e-close).
agent_pid() {
  local p cwd
  for p in $(pgrep -f "opencode --port" || true); do
    cwd=$(lsof -a -p "$p" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p')
    case "$(cd -P "$cwd" 2>/dev/null && pwd)" in "$T"/*) ;; *) continue ;; esac
    ps -o command= -p "$p" | grep -q -- "$1" && { echo "$p"; return 0; }
  done
  return 0
}
start_agent() {
  f agent start "$1" -m "e2e $1" --repo demo --no-left-pane --no-attach || die "start $1"
  sleep 1
  local pid; pid=$(agent_pid "$1")
  [ -n "$pid" ] || die "no agent for $1"
  local exe; exe=$(lsof -a -p "$pid" -d txt -Fn 2>/dev/null | sed -n 's/^n//p' | head -1)
  [ "$exe" = "$T/bin/opencode" ] || die "agent of $1 runs $exe, not the stub"
}

echo "1. no server: status says so, reads work in-process"
nocheck "server status exits 1" f server status
check "  says how to start" out_has "fleet server start"
check "agent list in-process" f agent list
nocheck "  no server.json written by a read" test -f "$FLEET_DATA_DIR/server.json"

echo "2. fleet server start: persistent, token, 401 without it, discovery file"
echo 5 >"$T/prnum"
check "server start" f server start
check "  prints the URL" out_has "at http://127.0.0.1:"
check "review list right after start" f review list
check "  already has the forge's PR (the first tick waits for it)" out_has "pr5"
check "  server.json exists" test -f "$FLEET_DATA_DIR/server.json"
check "  token is 0600" [ "$(stat -f %Lp "$FLEET_DATA_DIR/server.token")" = 600 ]
code=$(curl -s -o /dev/null -w '%{http_code}' "$(url)/v1/health")
check "  401 without the token (got $code)" [ "$code" = 401 ]
code=$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $(cat "$FLEET_DATA_DIR/server.token")" "$(url)/v1/health")
check "  200 with the token (got $code)" [ "$code" = 200 ]
check "server status" f server status
check "  started by hand, persistent" out_has "started by hand, persistent"
nocheck "second server start refused" f server start
check "  names the running one" out_has "already running"

echo "3. reads go through the server"
start_agent s1
sleep 3   # a tick at refresh_secs = 1
before=$(served)
check "agent list" f agent list
check "  shows the stub agent" out_has "s1"
check "status --json" f status --json
check "  carries the agent row" out_has '"s1"'
after=$(served)
check "  served_requests grew ($before -> $after)" [ "$after" -gt "$before" ]
check "status --short" f status --short
check "  one-line format" out_has " agents"   # counts include every opencode on this machine
check "worktree list" f worktree list
check "  lists s1" out_has "s1"
check "review list" f review list

echo "3b. writes act on a fresh in-process snapshot, never the server's last tick"
start_agent s2   # started after the last tick the server served
before=$(served)
check "agent stop right after start" f agent stop s2
after=$(served)
check "  served_requests unchanged ($before + 1 = $after)" [ "$after" = "$((before + 1))" ]
sleep 1
check "  the agent is gone" [ -z "$(agent_pid s2)" ]

echo "4. --server with a wrong address is an error, not a fallback"
nocheck "agent list --server unreachable" f --server http://127.0.0.1:1 agent list
check "  says not reachable" out_has "not reachable"
nocheck "a write against --server is refused" f --server "$(url)" agent stop s1
check "  says writes are not supported" out_has "not supported"
check "a read against --server works" f --server "$(url)" agent list
check "  shows the stub agent" out_has "s1"

echo "5. FLEET_NO_SERVER=1 never touches the server"
before=$(served)
check "agent list in-process" env FLEET_NO_SERVER=1 "$FLEET" agent list
after=$(served)   # the probe itself is one request
check "  served_requests unchanged ($before + 1 = $after)" [ "$after" = "$((before + 1))" ]

echo "6. kill: gone, reads fall back, server.json removed"
pid=$(spid)
check "server kill" f server kill
nocheck "  process gone" kill -0 "$pid" 2>/dev/null
nocheck "  server.json removed" test -f "$FLEET_DATA_DIR/server.json"
check "agent list falls back in-process" f agent list
check "  still shows the stub agent" out_has "s1"

echo "7. the TUI forks a server and it exits after its last client (exit-unattached)"
t new-session -d -s tui -x 160 -y 40 "env FLEET_CONFIG_DIR=$FLEET_CONFIG_DIR FLEET_DATA_DIR=$FLEET_DATA_DIR XDG_DATA_HOME=$XDG_DATA_HOME PATH=$PATH TMUX_TMPDIR=$TMUX_TMPDIR $FLEET; echo TUI_EXIT=\$?; sleep 60"
for _ in $(seq 1 50); do [ -f "$FLEET_DATA_DIR/server.json" ] && break; sleep 0.2; done
check "server.json appeared" test -f "$FLEET_DATA_DIR/server.json"
sleep 2
check "server status" f server status
check "  forked by fleet TUI, exit-unattached" out_has "forked by fleet TUI"
check "  one attached client" out_has "1 attached"
pid=$(spid)
t send-keys -t tui q
sleep 4
nocheck "server exited after the TUI quit" kill -0 "$pid" 2>/dev/null
nocheck "  server.json removed" test -f "$FLEET_DATA_DIR/server.json"
t kill-session -t tui

echo "8. detach (Space q) keeps the forked server"
t new-session -d -s tui2 -x 160 -y 40 "env FLEET_CONFIG_DIR=$FLEET_CONFIG_DIR FLEET_DATA_DIR=$FLEET_DATA_DIR XDG_DATA_HOME=$XDG_DATA_HOME PATH=$PATH TMUX_TMPDIR=$TMUX_TMPDIR $FLEET; echo TUI_EXIT=\$?; sleep 60"
for _ in $(seq 1 50); do [ -f "$FLEET_DATA_DIR/server.json" ] && break; sleep 0.2; done
sleep 2
pid=$(spid)
t send-keys -t tui2 Space
sleep 0.5
t send-keys -t tui2 q
sleep 4
check "server still running after detach" kill -0 "$pid" 2>/dev/null
check "server status" f server status
check "  kept by detach, persistent" out_has "kept by detach"
check "server kill" f server kill
t kill-session -t tui2

echo "9. attached TUI: R refreshes on the server, gc applies merged worktrees"
merged_wt() {   # a branch worktree whose PR the stub forge reports merged
  git -C "$REPO" worktree add -q -b "feat/$1" "$WT/$1" origin/main
  git -C "$WT/$1" commit -q --allow-empty -m "$1"
  echo "$1 $(git -C "$WT/$1" rev-parse HEAD)" >>"$T/merged.txt"
}
merged_wt g1; merged_wt g2
echo 1 >"$T/prnum"
screen() { t capture-pane -p -t tui3; }
t new-session -d -s tui3 -x 200 -y 40 "env FLEET_CONFIG_DIR=$FLEET_CONFIG_DIR FLEET_DATA_DIR=$FLEET_DATA_DIR XDG_DATA_HOME=$XDG_DATA_HOME PATH=$PATH TMUX_TMPDIR=$TMUX_TMPDIR $FLEET; sleep 60"
for _ in $(seq 1 50); do [ -f "$FLEET_DATA_DIR/server.json" ] && break; sleep 0.2; done
# Keys sent while the TUI is still starting can be lost: retry until the tab is active.
tab() { for _ in $(seq 1 20); do t send-keys -t tui3 "$1"; sleep 0.5; screen | grep -qF "[$1 $2]" && return 0; done; return 1; }
for _ in $(seq 1 50); do screen | grep -q attached && break; sleep 0.2; done
check "TUI attached to the forked server" eval 'screen | grep -q attached'
check "reviews tab" tab 4 Reviews
check "reviews tab shows pr1" eventually 'screen | grep -q pr1'
echo 2 >"$T/prnum"; : >"$T/gh.log"
t send-keys -t tui3 R
# Well under the 60 s the server's review cache would keep pr1 without R.
check "  after R it shows pr2" eventually 'screen | grep -q pr2'
nocheck "  and pr1 did not come back" eval 'screen | grep -q pr1'
check "  only the server asked the forge" eval '[ -s "$T/gh.log" ] && ! grep -v "server start" "$T/gh.log"'
check "tasks tab (gc works from any row)" tab 1 Tasks
# The forge's merged answers for g1 and g2 arrive in the background, so a gc planned on the
# first snapshot can still say "nothing to clean": close the dry run and open it again.
gc_lists_both() {
  for _ in $(seq 1 10); do
    t send-keys -t tui3 Space; sleep 0.5; t send-keys -t tui3 g
    eventually 'screen | grep -q "worktree gc"' || return 1
    sleep 1
    screen | grep -q "close g1" && screen | grep -q "close g2" && return 0
    t send-keys -t tui3 Escape; sleep 2
  done
  return 1
}
check "gc dry run lists both merged worktrees" gc_lists_both
t send-keys -t tui3 Enter
for _ in $(seq 1 40); do [ -d "$WT/g1" ] || [ -d "$WT/g2" ] || break; sleep 0.5; done
nocheck "  gc removed g1 and g2" eval '[ -d "$WT/g1" ] || [ -d "$WT/g2" ]'
t send-keys -t tui3 q; sleep 1
t kill-session -t tui3
sleep 3   # the forked server follows exit_unattached_secs = 1

echo "10. another build of fleet: not trusted, reads fall back in-process"
check "server start" f server start
build=$(curl -s -H "Authorization: Bearer $(cat "$FLEET_DATA_DIR/server.token")" "$(url)/v1/health" | python3 -c 'import sys,json;print(json.load(sys.stdin)["build"])')
cp "$FLEET" "$T/bin/fleet-copy"; touch "$T/bin/fleet-copy"   # a rebuild: same version, new mtime
check "agent list from a rebuilt binary" sh -c "'$T/bin/fleet-copy' agent list >'$T/out' 2>&1"
check "  says the server is another build" out_has "another build of fleet"
check "  still lists s1 (in-process)" out_has "s1"
nocheck "server status from the rebuilt binary" sh -c "'$T/bin/fleet-copy' server status >'$T/out' 2>&1"
check "  names the mismatch" out_has "another build of fleet"
check "server kill" f server kill
# A server of this very build whose lists this binary cannot parse: the TUI must not stay
# empty reconnecting forever.
cat >"$T/fake.py" <<'PY'
import json, os, sys, time
from http.server import ThreadingHTTPServer, BaseHTTPRequestHandler
build, data = sys.argv[1], sys.argv[2]
version = build.split("+")[0]
H = {"version": version, "build": build, "pid": os.getpid(), "url": "x",
     "started_at": "2026-12-02T00:00:00Z", "started_by": "hand", "exit_unattached_secs": None,
     "persist": True, "config_loaded_at": "2026-12-02T00:00:00Z", "last_snapshot_at": None,
     "last_snapshot_ms": 5, "refresh_secs": 1, "unattached_refresh_secs": 1, "attached": 0,
     "served_requests": 0}
class R(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        try:
            if self.path == "/v1/events":
                self.send_response(200); self.send_header("content-type", "text/event-stream"); self.end_headers()
                while True:
                    self.wfile.write(b'event: changed\ndata: {"taken_at":null,"resources":["agents"]}\n\n'); self.wfile.flush(); time.sleep(1)
            b = json.dumps(H).encode() if self.path == "/v1/health" else b'{"items": "a shape from another build"}'
            self.send_response(200); self.send_header("content-type", "application/json")
            self.send_header("content-length", str(len(b))); self.end_headers(); self.wfile.write(b)
        except (BrokenPipeError, ConnectionResetError):
            pass
s = ThreadingHTTPServer(("127.0.0.1", 0), R)
json.dump({"url": "http://127.0.0.1:%d" % s.server_port, "pid": os.getpid(), "version": version,
           "build": build, "started_by": "hand", "started_at": "2026-12-02T00:00:00Z"},
          open(data + "/server.json", "w"))
s.serve_forever()
PY
python3 "$T/fake.py" "$build" "$FLEET_DATA_DIR" & FAKE=$!
for _ in $(seq 1 25); do [ -f "$FLEET_DATA_DIR/server.json" ] && break; sleep 0.2; done
t new-session -d -s tui4 -x 200 -y 40 "env FLEET_CONFIG_DIR=$FLEET_CONFIG_DIR FLEET_DATA_DIR=$FLEET_DATA_DIR XDG_DATA_HOME=$XDG_DATA_HOME PATH=$PATH TMUX_TMPDIR=$TMUX_TMPDIR $FLEET; sleep 60"
for _ in $(seq 1 40); do t capture-pane -p -t tui4 | grep -q "reading in-process" && break; sleep 0.25; done
check "TUI gives up on it: says reading in-process" eval 't capture-pane -p -t tui4 | grep -q "reading in-process"'
check "  and shows s1 from its own snapshot" eventually 't capture-pane -p -t tui4 | grep -q " s1 "'
t send-keys -t tui4 q; sleep 1; t kill-session -t tui4
kill "$FAKE" 2>/dev/null; wait "$FAKE" 2>/dev/null || true
rm -f "$FLEET_DATA_DIR/server.json"

f agent stop s1 || true
check "the scratch tmux server is the only one touched (keep session alive)" t has-session -t =keep
echo "all $PASS checks passed"
