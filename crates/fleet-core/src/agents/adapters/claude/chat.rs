//! Claude Code's side of the chat. Its TUI keeps running in tmux; the chat reads the
//! session log Claude writes as it goes (`~/.claude/projects/<slug>/<session>.jsonl`, an
//! internal format read leniently), shows prompts fleet's hook holds (`agents::held`) and
//! answers them, and types messages and Escape into the TUI.

use crate::agents::chat::*;
use crate::agents::held::{self, Answer, HeldState};
use crate::model::AgentRow;
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;

pub struct ClaudeChat;

fn log_path(run: &AgentRow) -> Option<PathBuf> {
    let sid = run
        .session_id
        .clone()
        .or_else(|| super::fallback_for(&run.cwd).session_id)?;
    Some(
        super::claude_dir()
            .join("projects")
            .join(super::project_slug(&run.cwd))
            .join(format!("{sid}.jsonl")),
    )
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Text Claude adds to the user's turn that is not what they typed.
fn is_machine_text(t: &str) -> bool {
    let t = t.trim_start();
    t.is_empty()
        || t.starts_with("<command-")
        || t.starts_with("<local-command")
        || t.starts_with("<system-reminder>")
        || t.starts_with("Caveat:")
        || t.starts_with("[Request interrupted")
}

/// The conversation in a session log (one JSON record per line).
pub fn parse_log(text: &str) -> Vec<ChatItem> {
    let mut items: Vec<ChatItem> = vec![];
    let mut tools: HashMap<String, usize> = HashMap::new();
    for line in text.lines() {
        let Ok(r) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if r.get("isSidechain").and_then(Value::as_bool) == Some(true)
            || r.get("isMeta").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        let kind = r.get("type").and_then(Value::as_str).unwrap_or("");
        if kind != "user" && kind != "assistant" {
            continue;
        }
        let uuid = r
            .get("uuid")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let at: Option<DateTime<Utc>> = r
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(|t| t.parse().ok());
        let content = r
            .pointer("/message/content")
            .cloned()
            .unwrap_or(Value::Null);
        let blocks: Vec<Value> = match content {
            Value::String(s) => vec![serde_json::json!({"type": "text", "text": s})],
            Value::Array(a) => a,
            _ => continue,
        };
        for (i, b) in blocks.iter().enumerate() {
            let id = format!("{uuid}:{i}");
            match (kind, b.get("type").and_then(Value::as_str).unwrap_or("")) {
                ("user", "text") => {
                    let t = text_of(b.get("text").unwrap_or(&Value::Null));
                    if !is_machine_text(&t) {
                        items.push(ChatItem {
                            id,
                            at,
                            kind: ChatKind::User { text: t },
                        });
                    }
                }
                ("user", "tool_result") => {
                    let tid = b.get("tool_use_id").and_then(Value::as_str).unwrap_or("");
                    if let Some(&ix) = tools.get(tid) {
                        if let ChatKind::Tool { status, output, .. } = &mut items[ix].kind {
                            *output = text_of(b.get("content").unwrap_or(&Value::Null));
                            *status = if b.get("is_error").and_then(Value::as_bool) == Some(true) {
                                ToolStatus::Error
                            } else {
                                ToolStatus::Done
                            };
                        }
                    }
                }
                ("assistant", "text") => {
                    let t = text_of(b.get("text").unwrap_or(&Value::Null));
                    if !t.trim().is_empty() {
                        items.push(ChatItem {
                            id,
                            at,
                            kind: ChatKind::Assistant { text: t },
                        });
                    }
                }
                ("assistant", "thinking") => {
                    let t = b.get("thinking").and_then(Value::as_str).unwrap_or("");
                    if !t.trim().is_empty() {
                        items.push(ChatItem {
                            id,
                            at,
                            kind: ChatKind::Reasoning { text: t.into() },
                        });
                    }
                }
                ("assistant", "tool_use") => {
                    let tid = b
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or(&id)
                        .to_string();
                    let name = b.get("name").and_then(Value::as_str).unwrap_or("tool");
                    let input = b.get("input").cloned().unwrap_or(Value::Null);
                    if name == "TodoWrite" {
                        let todos: Vec<TodoItem> = input
                            .get("todos")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                            .map(|t| TodoItem {
                                text: t
                                    .get("content")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .into(),
                                status: t
                                    .get("status")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .into(),
                            })
                            .collect();
                        items.retain(|x| x.id != "todo");
                        items.push(ChatItem {
                            id: "todo".into(),
                            at,
                            kind: ChatKind::Todo { items: todos },
                        });
                        tools = items
                            .iter()
                            .enumerate()
                            .filter(|(_, x)| matches!(x.kind, ChatKind::Tool { .. }))
                            .map(|(i, x)| (x.id.clone(), i))
                            .collect();
                        continue;
                    }
                    tools.insert(tid.clone(), items.len());
                    items.push(ChatItem {
                        id: tid,
                        at,
                        kind: ChatKind::Tool {
                            name: name.into(),
                            title: tool_title(name, &input),
                            status: ToolStatus::Running,
                            input,
                            output: String::new(),
                        },
                    });
                }
                _ => {}
            }
        }
    }
    items
}

/// The prompts fleet's hook holds for `pid`, as chat items.
pub fn held_items(pid: u32) -> Vec<ChatItem> {
    held::list(pid)
        .into_iter()
        .map(|r| {
            let state = match r.state {
                HeldState::Open => PromptState::Open,
                HeldState::Released => PromptState::Elsewhere,
            };
            let kind = if r.tool_name == "AskUserQuestion" {
                ChatKind::Question {
                    request: r.id.clone(),
                    questions: r
                        .tool_input
                        .get("questions")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .map(|q| Question {
                            header: q.get("header").and_then(Value::as_str).unwrap_or("").into(),
                            question: q
                                .get("question")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .into(),
                            multiple: q
                                .get("multiSelect")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            options: q
                                .get("options")
                                .and_then(Value::as_array)
                                .into_iter()
                                .flatten()
                                .map(|o| QuestionOption {
                                    label: o
                                        .get("label")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .into(),
                                    description: o
                                        .get("description")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .into(),
                                })
                                .collect(),
                        })
                        .collect(),
                    state,
                }
            } else {
                ChatKind::Permission {
                    request: r.id.clone(),
                    title: format!("Allow {}?", r.tool_name),
                    detail: tool_title(&r.tool_name, &r.tool_input),
                    options: vec![
                        PromptOption {
                            id: "allow".into(),
                            label: "Allow".into(),
                        },
                        PromptOption {
                            id: "deny".into(),
                            label: "Deny".into(),
                        },
                    ],
                    state,
                }
            };
            ChatItem {
                id: format!("held:{}", r.id),
                at: Some(r.created),
                kind,
            }
        })
        .collect()
}

fn local(run: &AgentRow) -> bool {
    run.machine.is_none()
}

#[async_trait]
impl ChatAdapter for ClaudeChat {
    fn name(&self) -> &'static str {
        "claude"
    }

    fn capabilities(&self, run: &AgentRow) -> Capabilities {
        let l = local(run);
        let pane = l && run.pane_target.is_some();
        Capabilities {
            send: pane,
            interrupt: pane,
            permissions: l,
            questions: l,
            live_text: false,
        }
    }

    async fn load(&self, run: &AgentRow) -> Result<Conversation> {
        if !local(run) {
            bail!("the chat of an agent on a cloud machine is not available yet; open its harness");
        }
        let mut c = Conversation {
            address: run.address.clone().unwrap_or_default(),
            harness: "claude".into(),
            session_id: run.session_id.clone(),
            capabilities: self.capabilities(run),
            ..Default::default()
        };
        if let Some(p) = log_path(run) {
            let text = tokio::fs::read_to_string(&p).await.unwrap_or_default();
            c.items = parse_log(&text);
        }
        c.items.extend(held_items(run.pid));
        c.status_from_run(run);
        Ok(c)
    }

    async fn send(&self, run: &AgentRow, text: &str) -> Result<()> {
        let pane = run
            .pane_target
            .as_deref()
            .context("this Claude agent has no pane to type into")?;
        crate::tmux::send_keys(pane, text).await
    }

    async fn interrupt(&self, run: &AgentRow) -> Result<()> {
        let pane = run
            .pane_target
            .as_deref()
            .context("this Claude agent has no pane to type into")?;
        crate::tmux::press(pane, "Escape").await
    }

    async fn answer_permission(&self, run: &AgentRow, request: &str, option: &str) -> Result<()> {
        let a = match option {
            "allow" => Answer::Allow,
            "deny" => Answer::Deny,
            o => bail!("Claude permission prompts take allow or deny, not `{o}`"),
        };
        held::answer(run.pid, request.trim_start_matches("held:"), &a)
    }

    async fn answer_question(
        &self,
        run: &AgentRow,
        request: &str,
        answers: Vec<Vec<String>>,
    ) -> Result<()> {
        held::answer(
            run.pid,
            request.trim_start_matches("held:"),
            &Answer::Questions { answers },
        )
    }

    async fn release(&self, run: &AgentRow) -> Result<()> {
        held::release(run.pid)
    }

    fn watching(&self, run: &AgentRow, on: bool) {
        if on {
            held::watch(run.pid).ok();
        } else {
            held::unwatch(run.pid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_session_log() {
        let log = [
            r#"{"type":"user","uuid":"u1","timestamp":"2026-12-08T10:00:00Z","message":{"role":"user","content":"fix the build"}}"#,
            r#"{"type":"user","uuid":"u0","isMeta":true,"message":{"content":"<system-reminder>x</system-reminder>"}}"#,
            r#"{"type":"assistant","uuid":"a1","message":{"content":[{"type":"thinking","thinking":"look at logs","signature":"s"}]}}"#,
            r#"{"type":"assistant","uuid":"a2","message":{"content":[{"type":"tool_use","id":"toolu_1","name":"Bash","input":{"command":"cargo build","description":"Build"}}]}}"#,
            r#"{"type":"user","uuid":"u2","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"error[E0308]","is_error":true}]}}"#,
            r#"{"type":"assistant","uuid":"a3","message":{"content":[{"type":"tool_use","id":"toolu_2","name":"TodoWrite","input":{"todos":[{"content":"fix type","status":"in_progress"}]}}]}}"#,
            r#"{"type":"assistant","uuid":"a4","isSidechain":true,"message":{"content":[{"type":"text","text":"subagent"}]}}"#,
            r#"{"type":"assistant","uuid":"a5","message":{"content":[{"type":"text","text":"Fixed."}]}}"#,
            r#"not json"#,
            r#"{"type":"queue-operation"}"#,
        ]
        .join("\n");
        let items = parse_log(&log);
        let kinds: Vec<String> = items
            .iter()
            .map(|i| match &i.kind {
                ChatKind::User { text } => format!("user:{text}"),
                ChatKind::Reasoning { .. } => "reasoning".into(),
                ChatKind::Tool {
                    title,
                    status,
                    output,
                    ..
                } => {
                    format!("tool:{title}:{status:?}:{output}")
                }
                ChatKind::Todo { items } => format!("todo:{}", items.len()),
                ChatKind::Assistant { text } => format!("assistant:{text}"),
                k => format!("{k:?}"),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "user:fix the build",
                "reasoning",
                "tool:cargo build:Error:error[E0308]",
                "todo:1",
                "assistant:Fixed."
            ]
        );
    }
}

/// Read-only check on this machine's newest Claude session logs:
/// `cargo test -p fleet-core live_claude_logs -- --ignored --nocapture`.
#[cfg(test)]
mod live {
    #[test]
    #[ignore]
    fn live_claude_logs() {
        let dir = super::super::claude_dir().join("projects");
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .collect();
        files.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
        for f in files.iter().rev().take(5) {
            let items = super::parse_log(&std::fs::read_to_string(f).unwrap_or_default());
            let tools = items
                .iter()
                .filter(|i| matches!(i.kind, crate::agents::chat::ChatKind::Tool { .. }))
                .count();
            let running = items
                .iter()
                .filter(|i| {
                    matches!(&i.kind, crate::agents::chat::ChatKind::Tool { status, .. }
                    if *status == crate::agents::chat::ToolStatus::Running)
                })
                .count();
            println!(
                "{} items, {tools} tools ({running} without a result yet)",
                items.len()
            );
        }
    }
}
