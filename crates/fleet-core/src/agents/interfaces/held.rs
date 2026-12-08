//! Prompts held for the chat (spec: agent-chat, "Claude prompts answerable in one place at a
//! time"). A harness whose TUI cannot be driven by an API (Claude Code) runs fleet's hook
//! synchronously on a permission prompt or a question: the hook records the request here and
//! waits. The chat answers by writing `<id>.answer`; the hook prints the decision and the
//! harness goes on without showing its dialog. When the user opens the harness (`release`) or
//! the hold times out, the hook prints nothing and the harness shows its own dialog.
//!
//! Files, per agent process: `<data dir>/agents/requests/<pid>/<id>.json` (the request),
//! `<id>.answer` (the chat's answer), `release` (touched to hand prompts to the TUI).

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// How long a prompt waits for the chat before the harness shows its own dialog.
pub const HOLD: Duration = Duration::from_secs(300);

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
    if !d.exists() {
        return Ok(());
    }
    std::fs::write(d.join("release"), b"")?;
    Ok(())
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

/// Run by the synchronous hook: record the request, wait for an answer, a release or the
/// time limit. `Some(output)` to print; `None` lets the harness ask in its own dialog.
pub fn hold(pid: u32, event: &Value, limit: Duration) -> Result<Option<Value>> {
    if !holds(event) {
        return Ok(None);
    }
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
        state: HeldState::Open,
    };
    let req_path = d.join(format!("{id}.json"));
    let ans_path = d.join(format!("{id}.answer"));
    write_json(&req_path, &req)?;
    let start = SystemTime::now();
    let released = |p: &PathBuf| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .is_ok_and(|m| m >= start)
    };
    loop {
        if let Ok(b) = std::fs::read(&ans_path) {
            let a: Answer = serde_json::from_slice(&b)?;
            std::fs::remove_file(&ans_path).ok();
            std::fs::remove_file(&req_path).ok();
            return Ok(Some(output(&name, &req.tool_input, &a)));
        }
        if released(&d.join("release")) || start.elapsed().unwrap_or_default() >= limit {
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

    /// The whole hold: answered, released, timed out. Uses a scratch data dir.
    #[test]
    fn hold_answer_release_timeout() {
        let data = tempfile::tempdir().unwrap();
        *super::TEST_ROOT.lock().unwrap() = Some(data.path().to_path_buf());
        let pid = 4242;
        let ev = json!({"hook_event_name": "PermissionRequest", "tool_name": "Bash",
            "tool_input": {"command": "rm -rf build"}});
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
        let out = hold(pid, &ev, Duration::from_secs(5)).unwrap().unwrap();
        t.join().unwrap();
        assert_eq!(out["hookSpecificOutput"]["decision"]["behavior"], "allow");
        assert!(list(pid).is_empty());
        // Released: no output, the request stays marked released until cleared.
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            release(pid).unwrap();
        });
        assert_eq!(hold(pid, &ev, Duration::from_secs(5)).unwrap(), None);
        t.join().unwrap();
        let l = list(pid);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].state, HeldState::Released);
        assert!(answer(pid, &l[0].id, &Answer::Allow).is_err());
        clear(pid, false);
        assert!(list(pid).is_empty());
        // Timed out.
        assert_eq!(hold(pid, &ev, Duration::from_millis(250)).unwrap(), None);
        clear(pid, true);
        assert!(list(pid).is_empty());
    }
}
