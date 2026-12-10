//! Prompts held for the chat (spec: agent-chat, "Claude prompts answerable in one place at a
//! time"). A harness whose TUI cannot be driven by an API (Claude Code) runs fleet's hook
//! synchronously on a permission prompt or a question. A blocking hook stops the harness's
//! dialog from showing, so the hook holds a prompt only where the user is: while a chat is
//! open for the agent (`watching`, kept fresh by the server's chat hub) and no terminal shows
//! the agent's tmux window. Otherwise it returns at once and the harness asks in its own
//! dialog. A held prompt is recorded here; the chat answers by writing `<id>.answer` and the
//! harness goes on without its dialog. The hold ends, and the dialog shows, as soon as the
//! chat closes, a terminal shows the agent, the desktop releases it, or the time limit passes.
//!
//! Files, per agent process: `<data dir>/agents/requests/<pid>/<id>.json` (the request),
//! `<id>.answer` (the chat's answer), `release` (touched to hand prompts to the TUI),
//! `watching` (touched by the chat hub while someone watches the chat). The folder goes at
//! the session's end ([`forget`]); folders of processes that no longer run are swept when a
//! session starts ([`sweep`]).

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// The longest a prompt waits for an open chat before the harness shows its own dialog.
pub const HOLD: Duration = Duration::from_secs(300);

/// A `watching` mark older than this is stale (the server died or the hub stopped).
pub const WATCH_FRESH: Duration = Duration::from_secs(6);

/// How often a holding hook re-checks where the user is.
const RECHECK: Duration = Duration::from_millis(1000);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeldState {
    Open,
    /// Handed to the harness's own dialog.
    Released,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldRequest {
    pub id: String,
    /// `PermissionRequest` or `PreToolUse`.
    pub event: String,
    pub tool_name: String,
    pub tool_input: Value,
    pub created: DateTime<Utc>,
    pub state: HeldState,
}

/// The chat's answer to a held request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Answer {
    Allow,
    Deny,
    /// One list of chosen labels per question, in order.
    Questions {
        answers: Vec<Vec<String>>,
    },
}

#[cfg(test)]
static TEST_ROOT: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
/// Tests that set [`TEST_ROOT`] hold this, so they do not swap it under each other.
#[cfg(test)]
static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn root() -> PathBuf {
    #[cfg(test)]
    if let Some(r) = TEST_ROOT.lock().unwrap().clone() {
        return r;
    }
    super::state_file::dir().join("requests")
}

pub fn dir(pid: u32) -> PathBuf {
    root().join(pid.to_string())
}

fn write_json(path: &std::path::Path, v: &impl Serialize) -> Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(v)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// The requests of an agent process, oldest first.
pub fn list(pid: u32) -> Vec<HeldRequest> {
    let mut v: Vec<HeldRequest> = std::fs::read_dir(dir(pid))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
        .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok())
        .collect();
    v.sort_by_key(|r| r.created);
    v
}

/// Answer a request (the hook picks it up within a fraction of a second).
pub fn answer(pid: u32, id: &str, a: &Answer) -> Result<()> {
    let d = dir(pid);
    let req = d.join(format!("{id}.json"));
    let r: HeldRequest = serde_json::from_slice(
        &std::fs::read(&req).with_context(|| format!("no prompt {id} waiting"))?,
    )?;
    if r.state != HeldState::Open {
        anyhow::bail!("prompt {id} was handed to the harness; answer it there");
    }
    write_json(&d.join(format!("{id}.answer")), a)
}

/// Hand every waiting prompt of `pid` to the harness's own dialog.
pub fn release(pid: u32) -> Result<()> {
    let d = dir(pid);
    std::fs::create_dir_all(&d)?;
    std::fs::write(d.join("release"), b"")?;
    Ok(())
}

/// Mark that someone watches the chat of `pid` (the chat hub calls this every few seconds).
pub fn watch(pid: u32) -> Result<()> {
    let d = dir(pid);
    std::fs::create_dir_all(&d)?;
    std::fs::write(d.join("watching"), b"")?;
    Ok(())
}

/// Nobody watches the chat of `pid` any more: a holding hook lets the harness ask.
pub fn unwatch(pid: u32) {
    std::fs::remove_file(dir(pid).join("watching")).ok();
}

/// Is a chat open for `pid` right now (a fresh `watching` mark)?
pub fn watched(pid: u32) -> bool {
    std::fs::metadata(dir(pid).join("watching"))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| SystemTime::now().duration_since(m).ok())
        .is_some_and(|age| age < WATCH_FRESH)
}

/// Was `pid` released (the harness opened) within the last `WATCH_FRESH`?
fn released_recently(pid: u32) -> bool {
    std::fs::metadata(dir(pid).join("release"))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| SystemTime::now().duration_since(m).ok())
        .is_some_and(|age| age < WATCH_FRESH)
}

/// Does a tmux client show the window holding `pane` (`$TMUX_PANE`, e.g. `%12`)? Then the
/// user is at the harness's own screen and its dialog is the place to answer.
pub fn pane_in_view(pane: &str) -> bool {
    let out = |args: &[&str]| {
        std::process::Command::new("tmux")
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let Some(win) = out(&["display-message", "-p", "-t", pane, "#{window_id}"]) else {
        return false;
    };
    out(&["list-clients", "-F", "#{window_id}"]).is_some_and(|c| shown(win.trim(), &c))
}

/// `clients`: one window id per attached client (`list-clients -F '#{window_id}'`).
fn shown(window: &str, clients: &str) -> bool {
    !window.is_empty() && clients.lines().any(|l| l.trim() == window)
}

/// Where the user is, for the hook: is the agent's own screen in front of them?
pub fn terminal_in_view() -> bool {
    std::env::var("TMUX_PANE").is_ok_and(|p| pane_in_view(&p))
}

/// Forget requests that are over: called on the harness's later events.
pub fn clear(pid: u32, also_open: bool) {
    for r in list(pid) {
        if also_open || r.state == HeldState::Released {
            let d = dir(pid);
            std::fs::remove_file(d.join(format!("{}.json", r.id))).ok();
            std::fs::remove_file(d.join(format!("{}.answer", r.id))).ok();
        }
    }
}

/// Everything of `pid`: its session ended.
pub fn forget(pid: u32) {
    std::fs::remove_dir_all(dir(pid)).ok();
}

/// Remove the folders of agent processes that no longer run (a crash, a kill, a session that
/// ended without its hook). Cheap: one directory listing and one `kill(pid, 0)` each.
pub fn sweep() {
    let Ok(entries) = std::fs::read_dir(root()) else {
        return;
    };
    for e in entries.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        if !alive(pid) {
            std::fs::remove_dir_all(e.path()).ok();
        }
    }
}

/// Does process `pid` exist? (`EPERM` means it does, owned by someone else.)
fn alive(pid: u32) -> bool {
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    // SAFETY: kill with signal 0 only checks the process exists.
    let r = unsafe { libc::kill(pid as i32, 0) };
    r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Is this hook event one fleet holds? Permission prompts, and questions; plans stay with
/// Plannotator.
pub fn holds(event: &Value) -> bool {
    let name = event.get("hook_event_name").and_then(Value::as_str);
    let tool = event.get("tool_name").and_then(Value::as_str).unwrap_or("");
    match name {
        Some("PermissionRequest") => tool != "ExitPlanMode" && tool != "AskUserQuestion",
        Some("PreToolUse") => tool == "AskUserQuestion",
        _ => false,
    }
}

/// What the hook prints for an answer.
pub fn output(event: &str, tool_input: &Value, a: &Answer) -> Value {
    match (event, a) {
        ("PreToolUse", Answer::Questions { answers }) => {
            let mut map = serde_json::Map::new();
            for (q, labels) in tool_input
                .get("questions")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .zip(answers)
            {
                if let Some(text) = q.get("question").and_then(Value::as_str) {
                    map.insert(text.into(), Value::String(labels.join(", ")));
                }
            }
            let mut input = tool_input.clone();
            if let Some(o) = input.as_object_mut() {
                o.insert("answers".into(), Value::Object(map));
            }
            json!({ "hookSpecificOutput": { "hookEventName": "PreToolUse",
                "permissionDecision": "allow", "updatedInput": input } })
        }
        ("PreToolUse", Answer::Deny) => json!({ "hookSpecificOutput": {
            "hookEventName": "PreToolUse", "permissionDecision": "deny",
            "permissionDecisionReason": "Declined in fleet" } }),
        ("PreToolUse", _) => json!({ "hookSpecificOutput": {
            "hookEventName": "PreToolUse", "permissionDecision": "allow" } }),
        (_, Answer::Deny) => json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest",
            "decision": { "behavior": "deny", "message": "Denied in fleet" } } }),
        _ => json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest",
            "decision": { "behavior": "allow" } } }),
    }
}

/// Run by the synchronous hook: record the request and, only while a chat is open for `pid`
/// and `terminal()` says no terminal shows the agent, wait for the chat's answer. The wait
/// ends early when either changes, on a release, or at `limit`. `Some(output)` to print;
/// `None` lets the harness ask in its own dialog (straight away when nobody watches the chat).
pub fn hold(
    pid: u32,
    event: &Value,
    limit: Duration,
    terminal: impl Fn() -> bool,
) -> Result<Option<Value>> {
    if !holds(event) {
        return Ok(None);
    }
    // The user is not at a chat, or is at the harness: its dialog shows now. The prompt is
    // still listed (as "answer in the harness") for a chat opened later.
    // A release just before the prompt (the desktop switched to the harness) counts too.
    let hold_it = watched(pid) && !terminal() && !released_recently(pid);
    let name = event
        .get("hook_event_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let id = event
        .get("tool_use_id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            format!(
                "req_{:x}{:04x}",
                Utc::now().timestamp_millis(),
                rand::random::<u16>()
            )
        });
    let d = dir(pid);
    std::fs::create_dir_all(&d)?;
    let created = Utc::now();
    let mut req = HeldRequest {
        id: id.clone(),
        event: name.clone(),
        tool_name: event
            .get("tool_name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .into(),
        tool_input: event.get("tool_input").cloned().unwrap_or(Value::Null),
        created,
        state: if hold_it {
            HeldState::Open
        } else {
            HeldState::Released
        },
    };
    let req_path = d.join(format!("{id}.json"));
    let ans_path = d.join(format!("{id}.answer"));
    write_json(&req_path, &req)?;
    if !hold_it {
        return Ok(None);
    }
    let start = SystemTime::now();
    let released = |p: &PathBuf| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .is_ok_and(|m| m >= start)
    };
    let mut checked = std::time::Instant::now();
    loop {
        if let Ok(b) = std::fs::read(&ans_path) {
            let a: Answer = serde_json::from_slice(&b)?;
            std::fs::remove_file(&ans_path).ok();
            std::fs::remove_file(&req_path).ok();
            return Ok(Some(output(&name, &req.tool_input, &a)));
        }
        let mut gone = released(&d.join("release")) || start.elapsed().unwrap_or_default() >= limit;
        if !gone && checked.elapsed() >= RECHECK {
            checked = std::time::Instant::now();
            gone = !watched(pid) || terminal();
        }
        if gone {
            req.state = HeldState::Released;
            write_json(&req_path, &req).ok();
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forget_and_sweep_remove_folders() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        *TEST_ROOT.lock().unwrap() = Some(tmp.path().to_path_buf());
        let me = std::process::id();
        // A pid no process has: the highest pid the kernel would never hand out here.
        let dead = 99_999_999;
        for p in [me, dead] {
            release(p).unwrap();
        }
        sweep();
        assert!(dir(me).exists(), "a running process keeps its folder");
        assert!(!dir(dead).exists(), "a gone process loses it");
        forget(me);
        assert!(!dir(me).exists());
        *TEST_ROOT.lock().unwrap() = None;
    }

    #[test]
    fn holds_only_permissions_and_questions() {
        let e = |n: &str, t: &str| json!({"hook_event_name": n, "tool_name": t});
        assert!(holds(&e("PermissionRequest", "Bash")));
        assert!(!holds(&e("PermissionRequest", "ExitPlanMode")));
        assert!(holds(&e("PreToolUse", "AskUserQuestion")));
        assert!(!holds(&e("PreToolUse", "Bash")));
        assert!(!holds(&e("Stop", "")));
    }

    #[test]
    fn outputs() {
        let input = json!({"questions": [{"question": "Which db?", "options": []}, {"question": "Tests?"}]});
        let o = output(
            "PreToolUse",
            &input,
            &Answer::Questions {
                answers: vec![vec!["Postgres".into()], vec!["unit".into(), "e2e".into()]],
            },
        );
        assert_eq!(
            o["hookSpecificOutput"]["updatedInput"]["answers"],
            json!({"Which db?": "Postgres", "Tests?": "unit, e2e"})
        );
        assert_eq!(o["hookSpecificOutput"]["permissionDecision"], "allow");
        let d = output("PermissionRequest", &json!({}), &Answer::Deny);
        assert_eq!(d["hookSpecificOutput"]["decision"]["behavior"], "deny");
    }

    #[test]
    fn shown_compares_window_ids() {
        assert!(shown("@3", "@1\n@3\n"));
        assert!(!shown("@3", "@1\n@30\n"));
        assert!(!shown("", "\n"));
        assert!(!shown("@3", ""));
    }

    /// The whole hold: answered, released, timed out, and not held at all when nobody watches
    /// the chat or a terminal shows the agent. Uses a scratch data dir.
    #[test]
    fn hold_answer_release_timeout() {
        let _g = super::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let data = tempfile::tempdir().unwrap();
        *super::TEST_ROOT.lock().unwrap() = Some(data.path().to_path_buf());
        let pid = 4242;
        let ev = json!({"hook_event_name": "PermissionRequest", "tool_name": "Bash",
            "tool_input": {"command": "rm -rf build"}});
        let away = || false;
        // Nobody watches the chat: no wait, the harness asks, the prompt is listed as elsewhere.
        let t0 = std::time::Instant::now();
        assert_eq!(hold(pid, &ev, Duration::from_secs(5), away).unwrap(), None);
        assert!(t0.elapsed() < Duration::from_millis(500));
        assert_eq!(list(pid)[0].state, HeldState::Released);
        clear(pid, true);
        // A chat is open but a terminal shows the agent: no wait either.
        watch(pid).unwrap();
        assert!(watched(pid));
        let t0 = std::time::Instant::now();
        assert_eq!(
            hold(pid, &ev, Duration::from_secs(5), || true).unwrap(),
            None
        );
        assert!(t0.elapsed() < Duration::from_millis(500));
        clear(pid, true);
        watch(pid).unwrap();
        // Answered from another thread.
        let t = std::thread::spawn(move || {
            for _ in 0..50 {
                if let Some(r) = list(pid).first() {
                    answer(pid, &r.id, &Answer::Allow).unwrap();
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let out = hold(pid, &ev, Duration::from_secs(5), away)
            .unwrap()
            .unwrap();
        t.join().unwrap();
        assert_eq!(out["hookSpecificOutput"]["decision"]["behavior"], "allow");
        assert!(list(pid).is_empty());
        watch(pid).unwrap();
        // Released: no output, the request stays marked released until cleared.
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            release(pid).unwrap();
        });
        assert_eq!(hold(pid, &ev, Duration::from_secs(5), away).unwrap(), None);
        t.join().unwrap();
        let l = list(pid);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].state, HeldState::Released);
        assert!(answer(pid, &l[0].id, &Answer::Allow).is_err());
        clear(pid, false);
        assert!(list(pid).is_empty());
        // Just released (the harness is open): the next prompt is not held either.
        watch(pid).unwrap();
        let t0 = std::time::Instant::now();
        assert_eq!(hold(pid, &ev, Duration::from_secs(5), away).unwrap(), None);
        assert!(t0.elapsed() < Duration::from_millis(500));
        clear(pid, true);
        std::fs::remove_file(dir(pid).join("release")).unwrap();
        watch(pid).unwrap();
        // Timed out.
        assert_eq!(
            hold(pid, &ev, Duration::from_millis(250), away).unwrap(),
            None
        );
        clear(pid, true);
        watch(pid).unwrap();
        // The chat closes while a prompt waits: the harness asks within about a second.
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            unwatch(pid);
        });
        let t0 = std::time::Instant::now();
        assert_eq!(hold(pid, &ev, Duration::from_secs(10), away).unwrap(), None);
        assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
        t.join().unwrap();
        clear(pid, true);
        // The user opens the agent in a terminal while a prompt waits: same.
        watch(pid).unwrap();
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let f2 = flag.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            f2.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        let t0 = std::time::Instant::now();
        let seen = move || flag.load(std::sync::atomic::Ordering::SeqCst);
        // `terminal()` is false at the start (so the prompt is held), true 200 ms later.
        assert_eq!(hold(pid, &ev, Duration::from_secs(10), seen).unwrap(), None);
        assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
        t.join().unwrap();
        clear(pid, true);
        unwatch(pid);
        assert!(!watched(pid));
        assert!(list(pid).is_empty());
    }
}
