#!/usr/bin/env bash
# A scratch fleet to try the desktop app on, without touching your real tasks, tmux or forge.
#
# Same isolation as scripts/e2e-server.sh: its own repo, FLEET_CONFIG_DIR / FLEET_DATA_DIR, a
# stub `opencode` (sleeps; no model is called; serves a Plannotator-like plan page when
# $T/plans/<worktree>.md exists), a stub `gh` (one open PR with a description, CI checks,
# threads, one of them review-bot HTML, and a diff), and a scratch tmux server reached only
# through an explicit socket. The server binds 127.0.0.1:0, so it never collides with yours.
#
# Usage: scripts/desktop-demo.sh [path/to/fleet] [path/to/fleet.app/Contents/MacOS/fleet-desktop]
#   Leaves everything running and prints how to stop it (`kill` lines and `rm -rf $T`).
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
FLEET=${1:-$ROOT/target/debug/fleet}
APP=${2:-$ROOT/target/debug/bundle/macos/fleet.app/Contents/MacOS/fleet-desktop}
[ -x "$FLEET" ] || { echo "no fleet binary at $FLEET (cargo build first)"; exit 2; }
for c in git tmux rustc python3; do command -v $c >/dev/null || { echo "needs $c"; exit 2; }; done

T=$(cd "$(mktemp -d /tmp/fleet-demo.XXXX)" && pwd -P)
unset TMUX TMUX_PANE FLEET_SERVER FLEET_SERVER_TOKEN FLEET_NO_SERVER
export TMUX_TMPDIR=$T/tmux
SOCK=$TMUX_TMPDIR/tmux-$(id -u)/default
t() { tmux -S "$SOCK" "$@"; }
case "$SOCK" in "$T"/*) ;; *) echo "refusing: socket $SOCK is outside $T"; exit 2 ;; esac
export FLEET_CONFIG_DIR=$T/config FLEET_DATA_DIR=$T/data XDG_DATA_HOME=$T/xdg FLEET_BIN=$FLEET
mkdir -p "$TMUX_TMPDIR" "$FLEET_CONFIG_DIR" "$FLEET_DATA_DIR/agents" "$XDG_DATA_HOME" "$T/bin" "$T/plans"
mkdir -p "$(dirname "$SOCK")"
chmod 700 "$TMUX_TMPDIR" "$(dirname "$SOCK")"

# ── stubs ──
cat >"$T/stub.rs" <<RS
// A stand-in agent: sleeps; once \$T/plans/<its folder>.md exists, serves it the way
// Plannotator does (GET /api/plan -> {"plan": "..."}, GET / -> a page).
use std::io::{Read, Write};
fn main() {
    let dir = std::env::current_dir().unwrap();
    let name = dir.file_name().unwrap().to_string_lossy().to_string();
    let plan = format!("$T/plans/{name}.md");
    loop {
        if let Ok(text) = std::fs::read_to_string(&plan) {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            for s in l.incoming().flatten() {
                let mut s = s;
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let (ct, body) = if req.starts_with("GET /api/plan") {
                    let esc = text.replace('\\\\', "\\\\\\\\").replace('"', "\\\\\"").replace('\n', "\\\\n");
                    ("application/json", format!("{{\"plan\":\"{esc}\"}}"))
                } else {
                    let html: String = text.lines().map(|l| {
                        if let Some(h) = l.strip_prefix("# ") { format!("<h1>{h}</h1>") }
                        else if let Some(h) = l.strip_prefix("## ") { format!("<h2>{h}</h2>") }
                        else if let Some(i) = l.strip_prefix("- ") { format!("<li>{i}</li>") }
                        else { format!("<p>{l}</p>") }
                    }).collect();
                    ("text/html", format!("<html><body style='font-family:-apple-system;max-width:720px;margin:24px auto;color:#18181b'><div style='background:#fef3c7;padding:8px 12px;border-radius:8px'>Plan review (stub Plannotator): <button>Approve</button> <button>Request changes</button></div>{html}</body></html>"))
                };
                let _ = write!(s, "HTTP/1.1 200 OK\r\ncontent-type: {ct}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}
RS
rustc -O -o "$T/bin/opencode" "$T/stub.rs"
cat >"$T/bin/gh" <<'PY'
#!/usr/bin/env python3
# Stub gh: one open PR (#12, branch fix/login-redirect) and its details. No network.
import json, sys
args = " ".join(sys.argv[1:])
pr = {"number": 12, "title": "Fix the login redirect loop", "url": "https://github.com/e2e/demo/pull/12",
      "updatedAt": "2026-12-06T10:00:00Z", "state": "OPEN", "isDraft": False, "mergeable": "MERGEABLE",
      "headRefName": "fix/login-redirect", "baseRefName": "main", "headRefOid": "0123456789abcdef",
      "author": {"login": "alice"}, "latestReviews": {"nodes": [{"state": "APPROVED", "author": {"login": "bob"}}]},
      "reviewThreads": {"totalCount": 3, "nodes": [{"isResolved": False}, {"isResolved": False}, {"isResolved": True}]},
      "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "FAILURE"}}}]}}
if "files" in args:
    print(json.dumps([
        {"filename": "src/auth.ts", "status": "modified", "additions": 3, "deletions": 1, "changes": 4,
         "patch": "@@ -40,4 +40,6 @@ export function login() {\n   const t = token()\n-  redirect('/home')\n+  if (!expired(t)) {\n+    redirect('/home')\n+  }\n   return t"},
        {"filename": "src/redirect.test.ts", "status": "added", "additions": 2, "deletions": 0, "changes": 2,
         "patch": "@@ -0,0 +1,2 @@\n+test('no loop on expired token', () => {})\n+test('redirects once', () => {})"}]))
elif "pullRequest(number" in args:
    node = dict(pr, body="Fixes the redirect loop when the session token expired.\n\n- [x] unit tests\n- [ ] e2e",
                detailThreads={"nodes": [
                    {"isResolved": False, "path": "src/auth.ts", "line": 42, "comments": {"nodes": [
                        {"author": {"login": "bob"}, "body": "Should this also handle a **revoked** token?", "createdAt": "2026-12-06T09:00:00Z"},
                        {"author": {"login": "alice"}, "body": "Good point, adding it.", "createdAt": "2026-12-06T09:20:00Z"}]}},
                    {"isResolved": False, "path": "src/auth.ts", "line": 44, "comments": {"nodes": [
                        {"author": {"login": "coderabbitai"}, "createdAt": "2026-12-06T09:30:00Z", "body":
                         "<!-- coderabbit-ai-generated:v1 -->\n\n**Minor** · **Functional Correctness** · **Quick win**\n\n"
                         "**Clear the stale session before redirecting.**\n\nAn expired token stays in `localStorage`, so the next load "
                         "reads it again and the loop comes back after a refresh. Remove it in the same branch as the redirect.\n\n"
                         "<details>\n<summary>Prompt for AI Agents</summary>\n\n```\nVerify each finding against the current code.\n```\n\n</details>"}]}},
                    {"isResolved": True, "path": None, "line": None, "comments": {"nodes": [
                        {"author": {"login": "carol"}, "body": "LGTM once CI is green.", "createdAt": "2026-12-06T09:40:00Z"}]}}]},
                checks={"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": [
                    {"__typename": "CheckRun", "name": "lint", "status": "COMPLETED", "conclusion": "SUCCESS", "detailsUrl": "https://example.invalid/1", "checkSuite": {"workflowRun": {"workflow": {"name": "CI"}}}},
                    {"__typename": "CheckRun", "name": "unit", "status": "COMPLETED", "conclusion": "FAILURE", "detailsUrl": "https://example.invalid/2", "checkSuite": {"workflowRun": {"workflow": {"name": "CI"}}}},
                    {"__typename": "CheckRun", "name": "e2e", "status": "IN_PROGRESS", "conclusion": None, "detailsUrl": None, "checkSuite": {"workflowRun": {"workflow": {"name": "CI"}}}}]}}}}]})
    print(json.dumps({"data": {"repository": {"pullRequest": node}}}))
elif "states:MERGED" in args:
    print(json.dumps({"data": {"repository": {"pullRequests": {"nodes": []}}}}))
else:
    print(json.dumps({"data": {"repository": {"pullRequests": {"pageInfo": {"hasNextPage": False}, "nodes": [pr]}}}}))
PY
chmod +x "$T/bin/gh"
export PATH=$T/bin:$PATH

# ── repo, config, tmux server ──
REPO=$T/repo WT=$T/wt ORIGIN=$T/origin.git
export GIT_AUTHOR_NAME=demo GIT_AUTHOR_EMAIL=demo@x GIT_COMMITTER_NAME=demo GIT_COMMITTER_EMAIL=demo@x
git init -q --bare -b main "$ORIGIN"
git init -q -b main "$REPO"
git -C "$REPO" commit -q --allow-empty -m init
git -C "$REPO" remote add origin "$ORIGIN"
git -C "$REPO" push -q -u origin main
cat >"$FLEET_CONFIG_DIR/init.lua" <<EOF
return {
  defaults = { agent = "opencode", nvim_pane = false, notify = false, refresh_secs = 2 },
  agents = { opencode = { enabled = true }, claude = { enabled = false }, codex = { enabled = false } },
  projects = { { name = "demo", repo = "$REPO", worktrees = "$WT", reviews = "github:e2e/demo" } },
  server = { listen = "127.0.0.1:0" },
}
EOF
printf 'set -g base-index 1\nset -g pane-base-index 0\nset -g default-shell /bin/sh\nset -g default-command /bin/sh\n' >"$T/tmux.conf"
t -f "$T/tmux.conf" new-session -d -s keep -c "$T"
[ "$(t display -p '#{socket_path}')" = "$SOCK" ] || { echo "scratch tmux socket mismatch"; exit 1; }

"$FLEET" server start >/dev/null
printf '# Plan: fix the login redirect loop\n\n## Steps\n- Check the token expiry before redirecting\n- Add a unit test for an expired token\n- Keep the redirect for valid sessions\n' >"$T/plans/fix-login-redirect.md"
for n in fix-login-redirect bump-axum add-sso-docs; do
  "$FLEET" new "demo $n" --name "$n" --project demo --no-attach >/dev/null 2>&1
done
# A second agent on the first task (its own checkout on fix/login-redirect+tester), a
# terminal of your own next to it, and a parked task (its only workspace closed).
"$FLEET" agent add fix-login-redirect --name tester -m "test what the builder pushed" --no-attach >/dev/null 2>&1
"$FLEET" term add fix-login-redirect --mine >/dev/null 2>&1
"$FLEET" new "demo parked" --name explore-cache --project demo --no-attach >/dev/null 2>&1
"$FLEET" close explore-cache/opencode --yes --force >/dev/null 2>&1
sleep 1
# Agent states, the way the opencode plugin writes them.
for n in bump-axum add-sso-docs; do
  # The agent of a workspace: the process in its host session's `agent` window.
  sh=$(t display -p -t "=$n+opencode:=agent" '#{pane_pid}' 2>/dev/null || true)
  pid=$({ [ -n "$sh" ] && ps -o command= -p "$sh" | grep -q opencode && echo "$sh"; [ -n "$sh" ] && pgrep -P "$sh" opencode; } | head -1 || true)
  status=busy; [ "$n" = add-sso-docs ] && status=idle
  [ -n "$pid" ] && printf '{"pid":%s,"agent":"opencode","directory":"%s","current_session":"ses_%s","sessions":{"ses_%s":{"status":"%s","title":"%s"}},"updated_at":%s000}\n' \
    "$pid" "$WT/$n" "$n" "$n" "$status" "Demo: $n" "$(date +%s)" >"$FLEET_DATA_DIR/agents/$pid.json"
done

echo "scratch fleet at $T"
echo "  server: $(python3 -c "import json;print(json.load(open('$FLEET_DATA_DIR/server.json'))['url'])")"
if [ -x "$APP" ]; then
  "$APP" >"$T/app.log" 2>&1 &
  echo "  app pid $! (log $T/app.log)"
fi
cat <<EOF
stop it with:
  kill \$(python3 -c "import json;print(json.load(open('$FLEET_DATA_DIR/server.json'))['pid'])"); pkill -f "$T/bin/opencode"; tmux -S "$SOCK" kill-server; rm -rf "$T"
EOF
