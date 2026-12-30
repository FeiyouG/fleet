#!/usr/bin/env bash
# End-to-end check of `fleet close` / `fleet worktree close` (and gc on the same engine), and of
# tasks with several workspaces (push/pull guard rails, stop, park, reopen), and review start on
# a parked review task, against a scratch repo.
#
# Isolated from your setup: its own repo + bare origin under /tmp, its own fleet config and
# registry (FLEET_CONFIG_DIR / FLEET_DATA_DIR), an empty agent data dir (XDG_DATA_HOME), a stub
# `opencode` (sleeps; no model is called; when "armed" for its folder it runs one command the
# way an agent's bash tool does) and a stub `gh` (answers "which PR of this branch was merged"
# and "PR N" from files the script writes, and logs every call).
#
# tmux SAFETY: this script is usually run from inside your own tmux, where $TMUX points at
# your server and tmux ignores TMUX_TMPDIR. So the script never calls bare `tmux`: every call
# goes through `t`, which passes an explicit socket inside the scratch dir, and it never runs
# `tmux kill-server` on anything but that socket. fleet itself (which calls plain `tmux`) runs
# with TMUX unset and TMUX_TMPDIR=$T/tmux, so it lands on the same scratch socket.
#
# Usage: scripts/e2e-close.sh [path/to/fleet]   (default: target/debug/fleet; cargo build first)
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
FLEET=${1:-$ROOT/target/debug/fleet}
[ -x "$FLEET" ] || { echo "no fleet binary at $FLEET (cargo build first)"; exit 2; }
for c in git tmux sqlite3 rustc; do command -v $c >/dev/null || { echo "needs $c"; exit 2; }; done

T=$(cd "$(mktemp -d /tmp/fleet-e2e.XXXX)" && pwd -P)
# fleet's own tmux calls: no $TMUX, so tmux uses $TMUX_TMPDIR/tmux-<uid>/default.
unset TMUX TMUX_PANE
export TMUX_TMPDIR=$T/tmux
SOCK=$TMUX_TMPDIR/tmux-$(id -u)/default
t() { tmux -S "$SOCK" "$@"; }
case "$SOCK" in "$T"/*) ;; *) echo "refusing: socket $SOCK is outside $T"; exit 2 ;; esac
export FLEET_CONFIG_DIR=$T/config FLEET_DATA_DIR=$T/data XDG_DATA_HOME=$T/xdg
# This script tests the in-process path; no fleet server is started or read.
export FLEET_NO_SERVER=1
mkdir -p "$TMUX_TMPDIR" "$FLEET_CONFIG_DIR" "$FLEET_DATA_DIR" "$XDG_DATA_HOME" "$T/bin" "$T/merged" "$T/prs"
mkdir -p "$(dirname "$SOCK")"
chmod 700 "$TMUX_TMPDIR" "$(dirname "$SOCK")"
cleanup() {
  # Only the scratch server, by explicit socket; then the scratch dir.
  [ -S "$SOCK" ] && t kill-server 2>/dev/null || true
  rm -rf "$T"
}
trap cleanup EXIT

PASS=0
ok() { PASS=$((PASS + 1)); echo "  ok  $*"; }
die() { echo "  FAIL $*"; echo "--- last output:"; cat "$T/out" 2>/dev/null || true; exit 1; }
check() { local what=$1; shift; if "$@"; then ok "$what"; else die "$what"; fi; }
nocheck() { local what=$1; shift; if "$@"; then die "$what"; else ok "$what"; fi; }

# ── stubs ──
cat >"$T/stub.rs" <<'RS'
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
// `opencode models` / `agent list`: one model (e2e/ok; it hangs while $E2E_ARM/slow-models
// exists) and the two modes; `debug …` fails (fleet falls back). Otherwise an agent: saves its `--prompt` to $E2E_ARM/prompt-<cwd folder
// name>, then sleeps forever. When $E2E_ARM/arm-<folder> exists it first runs $E2E_CMD like
// an agent's bash tool: own process group, output piped back to the agent.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("models") if std::path::Path::new(&format!(
            "{}/slow-models",
            std::env::var("E2E_ARM").unwrap_or_default()
        ))
        .exists() =>
        {
            std::thread::sleep(std::time::Duration::from_secs(15));
            return;
        }
        Some("models") => return println!("e2e/ok"),
        Some("agent") => return println!("build (primary)\nplan (primary)"),
        Some("debug") => std::process::exit(1),
        _ => {}
    }
    let cwd = std::env::current_dir().unwrap();
    let leaf = cwd.file_name().unwrap().to_string_lossy().to_string();
    let arm = std::env::var("E2E_ARM").unwrap_or_default();
    if let Some(i) = args.iter().position(|a| a == "--prompt") {
        if !arm.is_empty() {
            let _ = std::fs::write(format!("{arm}/prompt-{leaf}"), &args[i + 1]);
        }
    }
    let mut _child = None;
    if !arm.is_empty() && std::path::Path::new(&format!("{arm}/arm-{leaf}")).exists() {
        std::thread::sleep(std::time::Duration::from_secs(5));
        _child = Command::new("sh")
            .arg("-c")
            .arg(std::env::var("E2E_CMD").unwrap_or_default())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .ok();
    }
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}
RS
rustc -O -o "$T/bin/opencode" "$T/stub.rs" 2>/dev/null
cat >"$T/bin/gh" <<EOF
#!/bin/sh
# Stub gh: answers fleet's \`gh api graphql\` queries (open PRs: none; merged PRs of a branch).
# A merged PR of branch B exists when $T/merged/<B with / as %> holds "<number> <head sha>".
echo "\$*" >>"$T/gh.log"
branch=""; query=""; id=""
while [ \$# -gt 0 ]; do
  case "\$1" in
    -F) case "\$2" in branch=*) branch=\${2#branch=} ;; id=*) id=\${2#id=} ;; esac; shift ;;
    -f) case "\$2" in query=*) query=\${2#query=} ;; esac; shift ;;
  esac; shift
done
empty='{"data":{"repository":{"pullRequests":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[]}}}}'
case "\$query" in
  *"pullRequest(number"*)
    # An open PR N exists when $T/prs/N holds its head sha.
    f="$T/prs/\$id"
    if [ -f "\$f" ]; then
      read -r sha <"\$f"
      printf '{"data":{"repository":{"pullRequest":{"number":%s,"title":"pr %s","url":"u","updatedAt":"2026-11-01T00:00:00Z","state":"OPEN","isDraft":false,"mergeable":"MERGEABLE","headRefName":"feat/pr%s","baseRefName":"main","headRefOid":"%s","author":{"login":"me"}}}}}\n' "\$id" "\$id" "\$id" "\$sha"
    else
      echo '{"data":{"repository":{"pullRequest":null}}}'
    fi ;;
  *states:MERGED*)
    f="$T/merged/\$(printf %s "\$branch" | tr / %)"
    if [ -f "\$f" ]; then
      read -r n sha <"\$f"
      printf '{"data":{"repository":{"pullRequests":{"nodes":[{"number":%s,"title":"t","url":"u","updatedAt":"2026-11-01T00:00:00Z","state":"MERGED","isDraft":false,"mergeable":"UNKNOWN","headRefName":"%s","baseRefName":"main","headRefOid":"%s","author":{"login":"me"}}]}}}}\n' "\$n" "\$branch" "\$sha"
    else
      echo "\$empty"
    fi ;;
  *) echo "\$empty" ;;
esac
EOF
chmod +x "$T/bin/gh"
export PATH=$T/bin:$PATH
merged_pr() { printf '%s %s\n' "$2" "$3" >"$T/merged/$(printf %s "$1" | tr / %)"; }

# ── repo, origin, config, tmux server ──
REPO=$T/repo WT=$T/wt ORIGIN=$T/origin.git
export GIT_AUTHOR_NAME=e2e GIT_AUTHOR_EMAIL=e2e@x GIT_COMMITTER_NAME=e2e GIT_COMMITTER_EMAIL=e2e@x
git init -q --bare -b main "$ORIGIN"
git init -q -b main "$REPO"
git -C "$REPO" commit -q --allow-empty -m init
git -C "$REPO" remote add origin "$ORIGIN"
git -C "$REPO" push -q -u origin main
cat >"$FLEET_CONFIG_DIR/init.lua" <<EOF
return {
  defaults = { agent = "opencode", nvim_pane = false, notify = false },
  agents = { opencode = { enabled = true }, claude = { enabled = false }, codex = { enabled = false } },
  projects = { { name = "demo", repo = "$REPO", worktrees = "$WT", reviews = "github:e2e/demo" } },
}
EOF
printf 'set -g base-index 1\nset -g pane-base-index 0\nset -g default-shell /bin/sh\nset -g default-command /bin/sh\n' >"$T/tmux.conf"
# Inherited by every pane of the scratch server, so the armed stub agent can run fleet.
export E2E_ARM=$T E2E_FLEET=$FLEET
export E2E_CMD='exec "$E2E_FLEET" close --yes "$(basename "$PWD")" >"$E2E_ARM/self-close.log" 2>&1'
t -f "$T/tmux.conf" new-session -d -s keep -c "$T"
[ "$(t display -p '#{socket_path}')" = "$SOCK" ] || die "scratch tmux socket mismatch"

# ── helpers ──
f() { "$FLEET" "$@" >"$T/out" 2>&1; }
has_wt() { [ -d "$WT/$1" ] && git -C "$REPO" worktree list --porcelain | grep -q "^worktree .*/$1\$"; }
has_branch() { git -C "$REPO" rev-parse -q --verify "refs/heads/$1" >/dev/null; }
has_session() { t has-session -t "=$1" 2>/dev/null; }
# A task's workspace host session: `<task>+<workspace>` (the workspace is named after its agent).
host() { printf '%s+opencode' "$1"; }
task_open() { [ "$(sqlite3 "$FLEET_DATA_DIR/fleet.db" "select count(*) from tasks where name='$1' and closed_at is null")" = 1 ]; }
out_has() { grep -q -- "$1" "$T/out"; }
# The agent of task `$1`: an `opencode --port` process working in its scratch worktree. Only
# this scratch dir counts: a real agent elsewhere whose prompt happens to contain the task name
# ("Agent37" has "t3") must never be taken for the stub.
agent_pid() {
  local want p cwd
  want=$(cd -P "$WT/$1" 2>/dev/null && pwd) || return 0
  for p in $(pgrep -f "opencode --port" || true); do
    cwd=$(lsof -a -p "$p" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p')
    [ -n "$cwd" ] && [ "$(cd -P "$cwd" 2>/dev/null && pwd)" = "$want" ] && { echo "$p"; return 0; }
  done
  return 0
}
start() {
  f agent start "$1" -m "e2e $1" --repo demo --no-left-pane --no-attach || die "start $1"
  sleep 1
  # The agent must be the stub, never a real agent from your PATH.
  local pid; pid=$(agent_pid "$1")
  [ -n "$pid" ] || die "no agent for $1"
  assert_stub "$pid"
}
# Every agent fleet starts must be the stub, never a real agent from your PATH.
assert_stub() {
  local exe; exe=$(lsof -a -p "$1" -d txt -Fn 2>/dev/null | sed -n 's/^n//p' | head -1)
  [ "$exe" = "$T/bin/opencode" ] || die "agent pid $1 runs $exe, not the stub"
}
# The agent of a workspace host session: the process in its `agent` window.
ws_agent() {
  local sh; sh=$(t display -p -t "=$1:=agent" '#{pane_pid}' 2>/dev/null) || return 0
  { ps -o command= -p "$sh" | grep -q opencode && echo "$sh"; pgrep -P "$sh" opencode; } | head -1 || true
}
stub_in() { sleep 1; local pid; pid=$(ws_agent "$1"); [ -n "$pid" ] || die "no agent in $1"; assert_stub "$pid"; }
gone_all() { ! has_wt "$1" && ! has_branch "$2" && ! has_session "$(host "$1")" && ! task_open "$1"; }
# A pending permission prompt in the agent's state file: activity WAIT:perm (busy).
busy() { mkdir -p "$FLEET_DATA_DIR/agents"; printf '{"pid":%s,"agent":"opencode","sessions":{"s":{"pending":[{"id":"p","title":"bash","type":"bash"}]}}}' "$1" >"$FLEET_DATA_DIR/agents/$1.json"; }

echo "1. a busy agent blocks close; nothing changes; once idle, close stops it"
start t1
pid=$(agent_pid t1)
busy "$pid"
nocheck "close t1 refused" f close t1 --yes
check "names the busy agent" out_has "agent busy: opencode"
intact() { has_wt t1 && has_branch feat/t1 && has_session "$(host t1)" && task_open t1 && [ -n "$(agent_pid t1)" ]; }
check "worktree, branch, session, task, agent intact" intact
rm "$FLEET_DATA_DIR/agents/$pid.json"
check "idle agent: close t1" f close t1 --yes
check "  all gone" gone_all t1 feat/t1
nocheck "  agent process gone" kill -0 "$pid" 2>/dev/null

echo "2. stop + rename (symlink), then close removes everything"
start r1
f agent stop r1 || die "stop"
f agent rename r1 t2 || die "rename"
check "rename left a symlink" test -L "$WT/r1"
check "close t2" f close t2 --yes
check "worktree, branch, session, task gone" gone_all t2 feat/t2
nocheck "symlink gone" test -L "$WT/r1"

echo "2b. rename twice, rename back, and a name another task left as a symlink"
# `$1` is a symlink straight to the real folder `$2` (no chain).
links_to() { [ -L "$WT/$1" ] && [ ! -L "$(readlink "$WT/$1")" ] && [ "$(cd -P "$WT/$1" && pwd)" = "$(cd -P "$WT/$2" && pwd)" ]; }
is_folder() { [ -d "$WT/$1" ] && [ ! -L "$WT/$1" ]; }
start r2
f agent stop r2 || die "stop r2"
check "rename r2 -> r2b" f task rename r2 r2b
check "rename r2b -> r2c" f task rename r2b r2c
check "  r2c is the folder" is_folder r2c
check "  r2 links straight to r2c" links_to r2 r2c
check "  r2b links straight to r2c" links_to r2b r2c
check "rename back r2c -> r2b" f task rename r2c r2b
check "  r2b is the folder again" is_folder r2b
check "  git has the worktree at r2b" has_wt r2b
check "  r2c links to r2b" links_to r2c r2b
check "  r2 links to r2b" links_to r2 r2b
start y2
f agent stop y2 || die "stop y2"
nocheck "renaming y2 onto r2's old name r2c is refused" f task rename y2 r2c
check "  names the folder" out_has "r2c"
check "  y2 keeps its folder" is_folder y2
check "  y2 keeps its branch" has_branch feat/y2
check "  y2 keeps its name" task_open y2
nocheck "  nothing moved into r2b" test -e "$WT/r2b/y2"
check "close r2b" f close r2b --yes
check "  all gone" gone_all r2b feat/r2b
nocheck "  old symlinks gone" test -L "$WT/r2c"
check "close y2" f close y2 --yes
# A pending rename step that fails when applied (its target is taken) and a later rename on the
# same, reachable machine: the later rename replaces the step, which is never replayed.
start p2
f agent stop p2 || die "stop p2"
q() { sqlite3 "$FLEET_DATA_DIR/fleet.db" "$1"; }
p2ws=$(q "select w.id||'|'||w.machine_id||'|'||w.path from workspaces w join tasks t on t.id=w.task_id where t.name='p2' and w.closed_at is null")
IFS='|' read -r p2id p2m p2path <<<"$p2ws"
mkdir -p "$WT/p2x" && touch "$WT/p2x/blocker"
q "insert into pending (id, record_id, machine_id, kind, args, attempts, created_at) values ('p_e2e','$p2id','$p2m','rename','{\"from_path\":\"$p2path\",\"to_path\":\"$WT/p2x\",\"from_host\":\"p2+opencode\",\"to_host\":\"p2x+opencode\",\"branch\":null,\"task_branch\":null,\"old_paths\":[]}',0,0)"
# The task was renamed p2 -> p2x while the machine was away: the registry already says p2x.
q "update tasks set name='p2x' where name='p2' and closed_at is null"
check "rename p2x -> p2y over a failing pending step" f task rename p2x p2y
check "  p2y is the folder" is_folder p2y
check "  the pending step is gone" test "$(q "select count(*) from pending where record_id='$p2id'")" = 0
rm -rf "$WT/p2x"
check "close p2y" f close p2y --yes
check "  all gone, nothing replayed" gone_all p2y feat/p2y
nocheck "  nothing at the old pending target" test -e "$WT/p2x"

echo "2c. rename while the agent runs: its folder stays (the new name links to it) until a restart"
# Moving the folder from under a running opencode leaves its TUI unable to answer a prompt.
start k1
pid=$(agent_pid k1)
check "rename k1 -> k1b while the agent runs" f task rename k1 k1b
check "  k1 is still the folder" is_folder k1
check "  k1b links to k1" links_to k1b k1
check "  the same agent runs there" test "$(agent_pid k1b)" = "$pid"
check "  the branch is renamed" has_branch feat/k1b
q "update agents set conversation_id='ses_e2e' where workspace_id in (select id from workspaces where path='$WT/k1b')"
check "restart k1b" f restart k1b --yes
check "  k1b is the folder" is_folder k1b
check "  git has the worktree at k1b" has_wt k1b
check "  k1 links to k1b" links_to k1 k1b
stub_in "$(host k1b)"
check "close k1b" f close k1b --yes
check "  all gone" gone_all k1b feat/k1b
nocheck "  no symlink left" test -L "$WT/k1"
start k2
check "rename k2 -> k2b while the agent runs" f task rename k2 k2b
check "close k2b without a restart" f close k2b --force --yes
check "  all gone" gone_all k2b feat/k2b
nocheck "  no k2 left" test -e "$WT/k2"
nocheck "  no k2b left" test -L "$WT/k2b"

echo "3. dirty: refused listing the file (an idle agent is not a blocker); --force closes"
start t3
pid=$(agent_pid t3)
echo hi >"$WT/t3/scratch.txt"
nocheck "close t3 refused" f close t3 --yes
check "lists the file" out_has "scratch.txt"
nocheck "does not list the idle agent" out_has "agent busy"
check "still there" has_wt t3
check "close --force" f close t3 --force --yes
check "all gone" gone_all t3 feat/t3
nocheck "agent process gone" kill -0 "$pid" 2>/dev/null

echo "4. a commit not merged into main blocks, pushed or not; merged into main it closes"
start t4
f agent stop t4 || die "stop t4"
git -C "$WT/t4" commit -q --allow-empty -m "only-here-t4"
nocheck "close t4 refused" f close t4 --yes
check "lists the commit" out_has "only-here-t4"
git -C "$WT/t4" push -q -u origin feat/t4
nocheck "pushed but not merged: still refused" f close t4 --yes
check "  says not merged" out_has "not merged"
git -C "$REPO" merge -q --no-ff -m "merge t4" feat/t4
git -C "$REPO" push -q origin main
check "merged into main: closes" f close t4 --yes
check "all gone" gone_all t4 feat/t4
remote_kept() { git -C "$ORIGIN" rev-parse -q --verify refs/heads/feat/t4 >/dev/null; }
check "remote branch untouched" remote_kept

echo "5. a failing step rolls back what was done"
start t5
f agent stop t5 || die "stop t5"
f agent rename t5 t5b || die "rename t5"
# rename moved the tmux session along with the task; make sure one exists either way.
t has-session -t "=$(host t5b)" 2>/dev/null || t new-session -d -s "$(host t5b)" -c "$WT/t5b"
# A git hook that refuses exactly one thing: deleting refs/heads/feat/t5b.
mkdir -p "$REPO/.git/hooks"
cat >"$REPO/.git/hooks/reference-transaction" <<'HOOK'
#!/bin/sh
[ "$1" = prepared ] || exit 0
while read -r old new ref; do
  case "$ref" in refs/heads/feat/t5b)
    case "$new" in *[!0]*) ;; *) echo "e2e hook: refusing to delete $ref" >&2; exit 1 ;; esac ;;
  esac
done
exit 0
HOOK
chmod +x "$REPO/.git/hooks/reference-transaction"
nocheck "close fails at delete branch" f close t5b --yes
check "names the failed step" out_has "FAILED: delete branch feat/t5b"
check "reports the rollback" out_has "rolled back"
check "worktree re-created" has_wt t5b
check "branch kept" has_branch feat/t5b
check "task reopened" task_open t5b
check "symlink restored" test -L "$WT/t5"
check "session untouched" has_session "$(host t5b)"
check "  and says nothing was lost" out_has "nothing lost"
rm "$REPO/.git/hooks/reference-transaction"
check "close again" f close t5b --yes
check "all gone" gone_all t5b feat/t5b
nocheck "symlink gone" test -L "$WT/t5"

echo "5b. a close interrupted after the worktree went is finished by a re-run"
start t6
f agent stop t6 || die "stop t6"
git -C "$REPO" worktree remove "$WT/t6"   # what a crash right after the worktree step leaves
check "re-run by name" f close t6 --yes
check "  explains it" out_has "half-way"
check "branch, session, task gone" gone_all t6 feat/t6

echo "6. a plain git worktree (no registry row) closes by path"
git -C "$REPO" worktree add -q -b plain/x "$T/plain" main
check "close by path" f close "$T/plain" --yes
plain_gone() { ! test -d "$T/plain" && ! has_branch plain/x; }
check "folder and branch gone" plain_gone
git -C "$REPO" worktree add -q -b plain/y "$T/plain2" main
"$FLEET" close "$T/plain2" </dev/null >"$T/out" 2>&1 || die "dry run failed"
check "no tty and no --yes is a dry run" out_has "dry run"
check "  that changed nothing" test -d "$T/plain2"
f close "$T/plain2" --yes || die "close plain2"

echo "7. close typed inside the task's own tmux session"
start t7
t new-window -t "=$(host t7)" -n e2e -c "$WT/t7"
t send-keys -t "=$(host t7):=e2e" "'$FLEET' close --force --yes t7 >'$T/t7.log' 2>&1" Enter
for _ in $(seq 1 40); do has_session "$(host t7)" || break; sleep 0.25; done
cp "$T/t7.log" "$T/out" 2>/dev/null || true
check "all gone, own session last" gone_all t7 feat/t7

echo "8. gc uses the same planner: stale detached tmp worktrees"
git -C "$REPO" worktree add -q --detach "$T/gc-clean" main
git -C "$REPO" worktree add -q --detach "$T/gc-local" main
git -C "$T/gc-local" commit -q --allow-empty -m "only-here-gc"
f worktree gc --yes || die "gc"
check "clean one removed" bash -c "! test -d '$T/gc-clean'"
check "one with a local-only commit kept" test -d "$T/gc-local"
check "  and reported blocked" out_has "blocked: gc-local"

echo "9. squash-merged PR whose branch the forge deleted (stale, then pruned, remote ref)"
start t9
f agent stop t9 || die "stop t9"
git -C "$WT/t9" commit -q --allow-empty -m "only-here-t9"
git -C "$WT/t9" push -q -u origin feat/t9
git -C "$ORIGIN" branch -q -D feat/t9            # the forge deletes the branch after merging
stale_ref() { git -C "$REPO" rev-parse -q --verify refs/remotes/origin/feat/t9 >/dev/null; }
check "stale origin/feat/t9 still exists locally" stale_ref
nocheck "not merged anywhere: the stale ref does not make it safe" f close t9 --yes
check "  lists the commit" out_has "only-here-t9"
merged_pr feat/t9 9 "$(git -C "$WT/t9" rev-parse HEAD)"
git -C "$REPO" fetch -q --prune origin
nocheck "remote ref pruned" stale_ref
check "merged on the forge: closes" f close t9 --yes
check "  with a note naming the PR and commit" out_has "#9 is merged and contains"
check "  all gone" gone_all t9 feat/t9

echo "9b. a commit added after the merge still blocks"
start t10
f agent stop t10 || die "stop t10"
git -C "$WT/t10" commit -q --allow-empty -m "in-pr-t10"
merged_pr feat/t10 10 "$(git -C "$WT/t10" rev-parse HEAD)"
git -C "$WT/t10" commit -q --allow-empty -m "after-merge-t10"
nocheck "close t10 refused" f close t10 --yes
check "  lists only the commit after the merge" out_has "after-merge-t10"
nocheck "  not the merged one" out_has "    [0-9a-f]* in-pr-t10"
f close t10 --force --yes || die "force t10"

echo "9c. gc sees the merged PR (merged lookups feed gc_verdict)"
git -C "$REPO" worktree add -q -b feat/gcm "$WT/gcm" main
git -C "$WT/gcm" commit -q --allow-empty -m "only-here-gcm"
merged_pr feat/gcm 11 "$(git -C "$WT/gcm" rev-parse HEAD)"
f worktree list || die "list"
check "worktree list says gc yes: merged" out_has "yes: merged"
f worktree gc --yes || die "gc gcm"
check "gc removed it" bash -c "! test -d '$WT/gcm'"
nocheck "  and deleted the squash-merged branch" has_branch feat/gcm

echo "9d. an old merged PR of a reused branch name does not count"
git -C "$REPO" worktree add -q -b feat/reuse "$WT/reuse" main
git -C "$WT/reuse" commit -q --allow-empty -m "new-work-reuse"
git -C "$WT/reuse" push -q -u origin feat/reuse
t new-session -d -s reuse-nvim -c "$WT/reuse"
merged_pr feat/reuse 3 0123456789abcdef0123456789abcdef01234567
f worktree list || die "list"
nocheck "worktree list does not call it merged" grep -q "^reuse .*merged" "$T/out"
f worktree gc || die "gc dry run"
nocheck "gc does not offer it" out_has "close reuse"
nocheck "close refuses it (not merged)" f close reuse --yes
check "  lists its commit" out_has "new-work-reuse"
check "  session untouched" has_session reuse-nvim
f close reuse --force --yes || die "force reuse"

echo "9e. a one-shot snapshot does not ask the forge once per worktree"
for i in 1 2 3; do git -C "$REPO" worktree add -q -b feat/idle$i "$WT/idle$i" main; done
: >"$T/gh.log"
"$FLEET" status --short >/dev/null 2>&1
check "fleet status: one gh call" test "$(wc -l <"$T/gh.log" | tr -d ' ')" -le 1
for i in 1 2 3; do f close "idle$i" --yes || die "close idle$i"; done

echo "9f. gc applies only what is still true: an agent started after the dry run is not hit"
git -C "$REPO" worktree add -q -b feat/late "$WT/late" main
# gc offers only merged-review work (a branch merely in base is kept on purpose, 7819543).
merged_pr feat/late 11 "$(git -C "$WT/late" rev-parse HEAD)"
# An interactive gc in a scratch pane (a terminal, so it asks [y/N]); the agent starts while
# the dry run is on screen, then the answer is yes.
t new-session -d -s gcrun -c "$T"
t send-keys -t "gcrun:1" "'$FLEET' worktree gc >'$T/gc.log' 2>&1" Enter
for _ in $(seq 1 80); do grep -q "apply" "$T/gc.log" 2>/dev/null && break; sleep 0.25; done
cp "$T/gc.log" "$T/out"
check "dry run offers the merged worktree" out_has "close late (merged)"
t new-session -d -s late -c "$WT/late"
t send-keys -t "late:1" "opencode --port 4999 late" Enter
sleep 1
t send-keys -t "gcrun:1" "y" Enter
for _ in $(seq 1 80); do grep -q "skipped\|ok$" "$T/gc.log" 2>/dev/null && break; sleep 0.25; done
sleep 0.5
cp "$T/gc.log" "$T/out"
check "  the item is skipped" out_has "close late (merged): skipped"
check "  worktree kept" has_wt late
check "  agent alive" test -n "$(agent_pid late)"
t kill-session -t "=gcrun"
t kill-session -t "=late"
sleep 0.5
f close late --yes || die "close late"

echo "10. leftovers: worktree deleted by hand, branch + tmux session remain (no registry row)"
git -C "$REPO" worktree add -q -b refactor/leftover "$WT/leftover" main
t new-session -d -s demo-leftover-update -c "$WT/leftover"
t split-window -t "demo-leftover-update:1" -c "$WT/leftover"
rm -rf "$WT/leftover"
git -C "$REPO" worktree prune
check "close by folder name" f close leftover --yes
check "  notes the branch found by the folder name" out_has "found by the folder name"
nocheck "  branch gone" has_branch refactor/leftover
nocheck "  session gone" has_session demo-leftover-update

git -C "$REPO" worktree add -q -b refactor/left2 "$WT/left2" main
t new-session -d -s demo-left2-update -c "$WT/left2"
rm -rf "$WT/left2"
git -C "$REPO" worktree prune
check "close by session name" f close demo-left2-update --yes
nocheck "  branch gone" has_branch refactor/left2
nocheck "  session gone" has_session demo-left2-update

git -C "$REPO" branch -q refactor/bare main
check "close a bare leftover branch by name" f close refactor/bare --yes
nocheck "  branch gone" has_branch refactor/bare

echo "11. an agent closes its own task (fleet runs as the agent's child, output piped to it)"
touch "$T/arm-t11"
start t11
t new-window -t "=$(host t11)" -c "$WT/t11"     # a shell window in the task's session
for _ in $(seq 1 60); do has_session "$(host t11)" || break; sleep 0.25; done
cp "$T/self-close.log" "$T/out" 2>/dev/null || true
nocheck "session gone (agent stopped last)" has_session "$(host t11)"
check "  worktree, branch, task gone" gone_all t11 feat/t11

echo "12. two agents on one task: + branch, plain push/pull, guard rails, stop keeps a terminal"
f new "e2e m1" --name m1 --project demo --no-attach || die "new m1"
check "prints the address" out_has "m1/opencode"
stub_in "m1+opencode"
f agent add m1 --name tester --no-attach || die "agent add"
check "second workspace m1/tester" out_has "m1/tester"
stub_in "m1+tester"
check "  in its own folder" test -d "$WT/m1+tester"
check "  on a + branch" has_branch "feat/m1+tester"
check "  with its own host session" has_session "m1+tester"
git -C "$WT/m1" commit -q --allow-empty -m "c-builder"
check "plain git push from the first workspace" git -C "$WT/m1" push -q
# grep reads everything (no -q): under pipefail an early exit would SIGPIPE git log.
on_forge() { git -C "$ORIGIN" log --format=%s feat/m1 | grep -x "$1" >/dev/null; }
check "  lands on the task branch" on_forge c-builder
check "plain git pull in the second workspace" git -C "$WT/m1+tester" pull -q --no-rebase
check "  gets it" bash -c "git -C '$WT/m1+tester' log --format=%s | grep -x c-builder >/dev/null"
git -C "$WT/m1+tester" commit -q --allow-empty -m "c-tester"
check "plain git push from the + branch" git -C "$WT/m1+tester" push -q
check "  lands on the task branch, not a + branch" on_forge c-tester
nogone() { ! git -C "$ORIGIN" rev-parse -q --verify "refs/heads/feat/m1+tester" >/dev/null; }
check "  no + branch on the forge" nogone
git -C "$WT/m1+tester" push origin HEAD:refs/heads/feat/m1+tester >"$T/out" 2>&1 && die "pushing a + branch was allowed"
check "pushing a + branch is refused" out_has "workspace branches stay local"
git -C "$WT/m1" commit -q --allow-empty -m "c-diverged"
git -C "$WT/m1" push --force >"$T/out" 2>&1 && die "force push was allowed"
check "force push is refused" out_has "force push to feat/m1 refused"
git -C "$WT/m1" reset -q --hard HEAD~1
f pull m1/opencode || die "fleet pull"
check "fleet pull takes the forge commits" bash -c "git -C '$WT/m1' log --format=%s | grep -x c-tester >/dev/null"
f term add m1/tester --name dev --cmd "sleep 1000" || die "term add"
check "term add prints its address" out_has "m1/tester/dev"
tester_pid=$(ws_agent "m1+tester" | head -1)
[ -n "$tester_pid" ] || die "no agent for m1/tester"
f stop m1/tester || die "stop m1/tester"
sleep 0.5
nocheck "stop ends the agent" kill -0 "$tester_pid" 2>/dev/null
dev_runs() { [ "$(t display -p -t "=m1+tester:=dev" '#{pane_current_command}')" = sleep ]; }
check "  and leaves its terminal running" dev_runs
check "  and its checkout" test -d "$WT/m1+tester"
# As if fleet 0.4.0 had stopped it while its plan waited (its stop_agents_after_hours, since
# removed: such records still exist). The stub never reports a conversation: give it one.
sqlite3 "$FLEET_DATA_DIR/fleet.db" "update agents set stopped_while = 'wait_plan', conversation_id = 'ses_e2e' where name = 'tester'"
f ls --agents || die "ls --agents"
check "a stop while a plan waited reads 'stopped · plan'" out_has "stopped · plan"
f send m1/tester "e2e hello" || die "send to a stopped agent"
check "send to a stopped agent restarts it" out_has "is stopped; restarting it"
sleep 1
tester_pid=$(ws_agent "m1+tester" | head -1)
[ -n "$tester_pid" ] || die "no agent for m1/tester after send"
assert_stub "$tester_pid"
argv_has() { ps -ww -o command= -p "$tester_pid" | grep -q -- "$1"; }
check "  resuming the plan wait" argv_has "submit_plan"
check "  with the message" argv_has "e2e hello"
check "  and the wait is cleared" bash -c "[ -z \"\$(sqlite3 '$FLEET_DATA_DIR/fleet.db' \"select stopped_while from agents where name = 'tester'\")\" ]"
f stop m1/tester || die "stop m1/tester again"
f ls || die "ls"
check "fleet ls lists both workspaces" bash -c "grep -q 'm1/opencode' '$T/out' && grep -q 'm1/tester' '$T/out'"
check "attach to a stopped agent whose session is there" f attach m1/tester --print
check "  views its agent window" out_has "m1+tester:=agent"
t kill-session -t "=m1+tester"
nocheck "attach to a gone session is refused" f attach m1/tester --print
check "  naming the restart" out_has 'tmux session m1+tester is gone; restart it with `fleet restart m1/tester`'
f restart m1/tester || die "restart m1/tester"
check "  restart brings the session back" has_session "m1+tester"
stub_in "m1+tester"
check "  and attach works again" f attach m1/tester --print
f stop m1/tester || die "stop m1/tester after restart"

echo "13. close a workspace, park the task, reopen it, close it"
check "close m1/tester (its work is on the forge)" f close m1/tester --yes
check "  its folder is gone" bash -c "! test -d '$WT/m1+tester'"
nocheck "  its + branch is gone" has_branch "feat/m1+tester"
nocheck "  its host session is gone" has_session "m1+tester"
check "  the task stays open" task_open m1
check "  the other workspace is untouched" has_session "m1+opencode"
git -C "$WT/m1" commit -q --allow-empty -m "c-unpushed"
nocheck "close m1/opencode with an unpushed commit is refused" f close m1/opencode --yes
check "  naming the commit" out_has "c-unpushed"
git -C "$WT/m1" push -q
f stop m1 || die "stop m1"
check "close the last workspace once pushed" f close m1/opencode --yes
check "  says the task is parked" out_has "parked"
check "  the task stays open" task_open m1
f ls m1 || die "ls m1"
check "  fleet ls shows it parked" out_has "parked"
f task reopen m1 --mine || die "reopen"
check "reopen gives it a workspace" out_has "m1/me"
check "  from the forge branch" bash -c "git -C \"\$(sqlite3 '$FLEET_DATA_DIR/fleet.db' \"select path from workspaces where name='me' and closed_at is null\")\" log --format=%s | grep -x c-unpushed >/dev/null"
nocheck "closing the task with unmerged work is refused" f close m1 --yes
check "  says not merged" out_has "not merged"
git -C "$REPO" fetch -q origin
git -C "$REPO" merge -q --no-ff -m "merge m1" origin/feat/m1
git -C "$REPO" push -q origin main
check "merged: close the task" f close m1 --yes
nocheck "  task closed" task_open m1
nocheck "  task branch deleted locally" has_branch feat/m1
forge_has_m1() { git -C "$ORIGIN" rev-parse -q --verify refs/heads/feat/m1 >/dev/null; }
check "  task branch kept on the forge" forge_has_m1

echo "14. unpushed work held by two workspaces blocks closing the task, naming it"
f new "e2e m2" --name m2 --project demo --no-attach || die "new m2"
f agent add m2 --name second --no-attach || die "agent add m2"
stub_in "m2+opencode"; stub_in "m2+second"
f stop m2 || die "stop m2"
git -C "$WT/m2" commit -q --allow-empty -m "c-shared"
git -C "$WT/m2+second" merge -q --ff-only feat/m2
nocheck "close m2 refused" f close m2 --yes
check "  names the commit in m2/opencode" out_has "m2/opencode"
check "  and in m2/second" out_has "m2/second"
check "  the commit" out_has "c-shared"
check "  nothing removed" bash -c "test -d '$WT/m2' && test -d '$WT/m2+second'"
check "close --force" f close m2 --force --yes
nocheck "  task closed" task_open m2
check "  both folders gone" bash -c "! test -d '$WT/m2' && ! test -d '$WT/m2+second'"

echo "15. a 20 KB prompt reaches the agent whole, through its saved launch line"
# tmux refuses one command over about 16 KB: the launch line is saved to a file and run.
{ head -c 10000 /dev/zero | tr '\0' a; printf '\nline two '; head -c 10000 /dev/zero | tr '\0' b; } >"$T/big.txt"
f new --name big --project demo -f "$T/big.txt" --no-attach || die "new with a 20 KB prompt"
stub_in "big+opencode"
# The prompt the agent got ends with the whole 20 KB (the brief comes first).
whole() { tail -c "$(wc -c <"$T/big.txt" | tr -d ' ')" "$T/prompt-big" | cmp -s - "$T/big.txt"; }
check "  the agent got every byte, the newline too" whole
LAUNCH=$FLEET_DATA_DIR/launch/big+opencode.sh
check "  its launch line is kept in a file" test -s "$LAUNCH"
mode() { stat -f %Lp "$1" 2>/dev/null || stat -c %a "$1"; }
check "  readable by you only (it holds the prompt)" test "$(mode "$LAUNCH")" = 600
check "  in a folder only you can open" test "$(mode "$(dirname "$LAUNCH")")" = 700
# A restart that hears the whole brief again (it changed, e.g. after a rename) carries the
# 20 KB prompt too: it must also go through the file.
sqlite3 "$FLEET_DATA_DIR/fleet.db" "update agents set conversation_id = 'ses_big', brief_sha = 'old' where workspace_id = (select id from workspaces where host = 'big+opencode' and closed_at is null)"
rm -f "$T/prompt-big"
check "restart with a line over 16 KB" f restart big --yes
stub_in "big+opencode"
long_resume() { [ "$(wc -c <"$T/prompt-big" | tr -d ' ')" -gt 20000 ] && grep -q "line two" "$T/prompt-big"; }
check "  the agent got the whole brief again" long_resume
check "close big" f close big --force --yes
nocheck "  and its launch file is gone" test -e "$LAUNCH"

echo "16. a failed start undoes itself, says why, and its retry command works"
LOG=$FLEET_DATA_DIR/launch-errors.log
nocheck "a start with a model opencode lacks fails" f new "e2e lf" --name lf --project demo --model e2e/missing --no-attach
check "  names the step" out_has "failed at:  checking mode/model with opencode"
check "  and the cause" out_has "unknown model \`e2e/missing\`"
check "  cleaned up the session" out_has "tmux session lf+opencode ✓"
check "  the worktree" out_has "worktree .*/lf ✓"
LFB=$(sqlite3 "$FLEET_DATA_DIR/fleet.db" "select branch from tasks where name='lf'")
check "  and the branch" out_has "branch $LFB ✓"
check "  gives the retry" out_has "your prompt is kept. Retry: fleet task reopen lf"
check "  and where details are" out_has "details: "
check "nothing is left behind" gone_all lf "$LFB"
check "a log entry with the steps" grep -q "could not start lf (demo)" "$LOG"
check "  and their timings" grep -q "checking mode/model with opencode (" "$LOG"
nocheck "a reopen that fails (no such agent)" f task reopen lf --agent nosuch
nocheck "  closes the task again" task_open lf
check "the retry command from the message works" f task reopen lf
check "  starting it from the base (its branch was never pushed)" out_has "starting it from origin/main"
check "  lf/opencode runs" has_session "lf+opencode"
stub_in "lf+opencode"
check "  on its branch" has_branch "$LFB"
check "  with the saved prompt" grep -q "e2e lf" "$T/prompt-lf"
check "close lf" f close lf --force --yes

echo "16b. a host session another task uses is never taken; a leftover one is replaced"
f new "e2e v12" --name v1.2 --project demo --no-attach || die "new v1.2"
stub_in "v1_2+opencode"
v12_pid=$(ws_agent "v1_2+opencode")
nocheck "v1_2 (same session name as v1.2) is refused" f new "e2e v12b" --name v1_2 --project demo --no-attach
check "  naming who uses it" out_has "tmux session v1_2+opencode is already used by v1.2/opencode"
check "  v1.2's agent still runs" kill -0 "$v12_pid"
check "  v1_2 left nothing" bash -c "! test -d '$WT/v1_2'"
check "close v1.2" f close v1.2 --force --yes
t new-session -d -s "lo+opencode" -c "$T"
check "a start whose session is left over (nobody owns it)" f new "e2e lo" --name lo --project demo --no-attach
check "  replaces it, and says so" out_has "tmux session lo+opencode was left over"
stub_in "lo+opencode"
check "close lo" f close lo --force --yes

echo "16c. a forge that does not answer is an error, never a missing branch"
git -C "$REPO" remote set-url origin "$T/nowhere.git"
nocheck "reopen of a task whose forge is unreachable fails" f task reopen lf
check "  saying so" out_has "could not ask the forge whether"
nocheck "  and does not start the branch again" out_has "starting it from origin/main"
git -C "$REPO" remote set-url origin "$ORIGIN"

echo "17. a model listing that timed out is in the failure (the launch line can't be saved here)"
rm -f "$FLEET_DATA_DIR/cache/opencode-choices.json"
touch "$T/slow-models"
# A plain file where the launch folder goes: fleet can't save there (a read-only folder it
# would make private again with chmod 700, so that is no failure).
mv "$FLEET_DATA_DIR/launch" "$T/launch.keep" 2>/dev/null; : >"$FLEET_DATA_DIR/launch"
nocheck "a start whose launch line can't be saved fails" f new "e2e sl" --name sl --project demo --no-attach
rm -f "$FLEET_DATA_DIR/launch"; mv "$T/launch.keep" "$FLEET_DATA_DIR/launch" 2>/dev/null; rm -f "$T/slow-models"
check "  names the step" out_has "failed at:  starting the agent in tmux session sl+opencode"
check "  shows the timed-out model listing" out_has "warning:    could not list opencode modes/models (.*timed out"
check "  and logs it" grep -q "warning:    could not list opencode modes/models (.*timed out" "$LOG"
check "  nothing is left behind" gone_all sl "$(sqlite3 "$FLEET_DATA_DIR/fleet.db" "select branch from tasks where name='sl'")"

echo "18. review start: a parked review task gets a new review workspace; a failed attach keeps the task"
# PR $1 moves to a new commit on refs/pull/$1/head of the forge, which the stub gh reports.
pr_push() {
  local parent sha
  parent=$(git -C "$ORIGIN" rev-parse -q --verify "refs/pull/$1/head" || git -C "$ORIGIN" rev-parse main)
  sha=$(git -C "$ORIGIN" commit-tree -p "$parent" -m "$2" "main^{tree}")
  git -C "$ORIGIN" update-ref "refs/pull/$1/head" "$sha"
  echo "$sha" >"$T/prs/$1"
}
head_of() { q "select head_sha from tasks where name='$1' and closed_at is null"; }
open_ws() { q "select count(*) from workspaces w join tasks t on t.id=w.task_id where t.name='$1' and t.closed_at is null and w.closed_at is null"; }
ws_path() { q "select w.path from workspaces w join tasks t on t.id=w.task_id where t.name='$1' and t.closed_at is null and w.closed_at is null"; }
pr_push 77 pr77-c1
c1=$(cat "$T/prs/77")
f review start 77 --repo demo --no-attach || die "review start 77"
stub_in "review-77+opencode"
check "  the task records the head" test "$(head_of review-77)" = "$c1"
f stop review-77 || die "stop review-77"
# The PR head is only on refs/pull (not a branch): --force, as for any review checkout.
check "close its only workspace" f close review-77/opencode --force --yes
check "  the task is parked" out_has "parked"
check "  and stays open" task_open review-77
pr_push 77 pr77-c2
c2=$(cat "$T/prs/77")
git -C "$ORIGIN" update-ref -d refs/pull/77/head     # the fetch of the new head fails
nocheck "review start on the parked task fails to fetch" f review start 77 --repo demo --no-attach
check "  the task stays open" task_open review-77
check "  without a workspace" test "$(open_ws review-77)" = 0
check "  and keeps the head it last reviewed" test "$(head_of review-77)" = "$c1"
git -C "$ORIGIN" update-ref refs/pull/77/head "$c2"
check "review start on the parked task" f review start 77 --repo demo --no-attach
check "  says it gives it a new review workspace" out_has "review-77 is parked: a new review workspace"
stub_in "review-77+opencode"
check "  one open workspace" test "$(open_ws review-77)" = 1
check "  detached at the new head" test "$(git -C "$(ws_path review-77)" rev-parse HEAD)" = "$c2"
check "  the task records the new head" test "$(head_of review-77)" = "$c2"
check "  no second task" test "$(q "select count(*) from tasks where name='review-77'")" = 1
# Attaching needs a terminal: with stdin not one, tmux attach fails after the review started.
pr_push 78 pr78-c1
"$FLEET" review start 78 --repo demo </dev/null >"$T/out" 2>&1 && die "attach without a terminal succeeded"
check "a failed attach is reported" out_has "review-78/opencode started, but attaching to it failed"
check "  the task stays open" task_open review-78
check "  with its workspace" test "$(open_ws review-78)" = 1
stub_in "review-78+opencode"
f close review-77 --force --yes || die "close review-77"
f close review-78 --force --yes || die "close review-78"

check "the scratch tmux server is the only one touched (keep session alive)" has_session keep
echo "all $PASS checks passed"
