//! One conversation for every agent, whatever harness runs it (spec: agent-chat).
//!
//! A [`Conversation`] is a list of [`ChatItem`]s keyed by a stable id (your messages, the
//! agent's text and reasoning, tool calls, todos, permission prompts, questions), a status,
//! and the [`Capabilities`] the harness offers. Changes travel as [`ChatUpdate`]s: an item is
//! replaced whole when it changes, so a harness that streams deltas and one that is polled
//! produce the same updates.
//!
//! A harness plugs in by implementing [`ChatAdapter`]. Its own TUI keeps running beside the
//! chat; the adapter only reads the same live session and acts on it.

use crate::model::AgentRow;
use anyhow::{bail, Result};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tokio::sync::mpsc;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ChatStatus {
    #[default]
    Idle,
    Working,
    /// A permission prompt or a question waits for you.
    Waiting,
    /// No run: the agent is stopped (restart it to talk to it).
    Stopped,
}

/// What a harness lets the chat do. The app hides what is off.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct Capabilities {
    pub send: bool,
    pub interrupt: bool,
    pub permissions: bool,
    pub questions: bool,
    /// Text arrives while the agent writes it (else per finished message).
    pub live_text: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Pending,
    Running,
    Done,
    Error,
}

/// Where a prompt stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PromptState {
    /// Waiting for an answer here.
    Open,
    Answered,
    /// To be answered in the harness's own TUI (released to it, or this chat cannot).
    Elsewhere,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PromptOption {
    /// What to send back to answer with this option.
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Question {
    #[serde(default)]
    pub header: String,
    pub question: String,
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub multiple: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TodoItem {
    pub text: String,
    /// `pending`, `in_progress`, `completed`, `cancelled`.
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatKind {
    User {
        text: String,
    },
    Assistant {
        text: String,
    },
    Reasoning {
        text: String,
    },
    Tool {
        name: String,
        /// One line saying what it did (`ls -la`, `src/main.rs`).
        title: String,
        status: ToolStatus,
        /// The call's input, as the harness gave it.
        input: serde_json::Value,
        #[serde(default)]
        output: String,
    },
    Permission {
        /// The harness's id for the request.
        request: String,
        title: String,
        #[serde(default)]
        detail: String,
        options: Vec<PromptOption>,
        state: PromptState,
    },
    Question {
        request: String,
        questions: Vec<Question>,
        state: PromptState,
    },
    Todo {
        items: Vec<TodoItem>,
    },
    Notice {
        text: String,
    },
}

impl ChatKind {
    /// Add streamed text: to a message's or reasoning's text, or a tool's output. `false`
    /// for an item that has no such text.
    pub fn append(&mut self, more: &str) -> bool {
        match self {
            ChatKind::User { text }
            | ChatKind::Assistant { text }
            | ChatKind::Reasoning { text } => text.push_str(more),
            ChatKind::Tool { output, .. } => output.push_str(more),
            _ => return false,
        }
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ChatItem {
    pub id: String,
    pub at: Option<DateTime<Utc>>,
    #[serde(flatten)]
    pub kind: ChatKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Conversation {
    pub address: String,
    pub harness: String,
    pub session_id: Option<String>,
    pub status: ChatStatus,
    pub capabilities: Capabilities,
    pub items: Vec<ChatItem>,
}

impl Conversation {
    pub fn upsert(&mut self, item: ChatItem) -> bool {
        match self.items.iter_mut().find(|i| i.id == item.id) {
            Some(cur) if *cur == item => false,
            Some(cur) => {
                *cur = item;
                true
            }
            None => {
                self.items.push(item);
                true
            }
        }
    }

    pub fn apply(&mut self, u: &ChatUpdate) {
        match u {
            ChatUpdate::Reset { conversation } => *self = conversation.clone(),
            ChatUpdate::Upsert { item } => {
                self.upsert(item.clone());
            }
            ChatUpdate::Append { id, text } => {
                if let Some(i) = self.items.iter_mut().find(|i| &i.id == id) {
                    i.kind.append(text);
                }
            }
            ChatUpdate::Remove { id } => self.items.retain(|i| &i.id != id),
            ChatUpdate::Status { status } => self.status = *status,
        }
    }

    /// Status from the run fleet sees (waiting on a plan, a question or a permission) as well.
    pub fn status_from_run(&mut self, run: &AgentRow) {
        self.derive_status(run.activity == crate::model::Activity::Working);
        if run.activity.is_waiting() {
            self.status = ChatStatus::Waiting;
        }
    }

    /// Status from the open prompts and whether the agent works.
    pub fn derive_status(&mut self, working: bool) {
        let waiting = self.items.iter().any(|i| {
            matches!(
                &i.kind,
                ChatKind::Permission {
                    state: PromptState::Open,
                    ..
                } | ChatKind::Question {
                    state: PromptState::Open,
                    ..
                }
            )
        });
        self.status = if waiting {
            ChatStatus::Waiting
        } else if working {
            ChatStatus::Working
        } else {
            ChatStatus::Idle
        };
    }
}

/// A change to a conversation, as the server streams it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatUpdate {
    Reset {
        conversation: Conversation,
    },
    Upsert {
        item: ChatItem,
    },
    /// Text added to an item that exists: a message's or reasoning's `text`, a tool's
    /// `output`. Streaming sends these instead of the whole item for every token.
    Append {
        id: String,
        text: String,
    },
    Remove {
        id: String,
    },
    Status {
        status: ChatStatus,
    },
}

/// The updates that turn `old` into `new` (items by id, order of `new`; then the status).
pub fn diff(old: &Conversation, new: &Conversation) -> Vec<ChatUpdate> {
    if old.session_id != new.session_id || old.capabilities != new.capabilities {
        return vec![ChatUpdate::Reset {
            conversation: new.clone(),
        }];
    }
    let before: HashMap<&str, &ChatItem> = old.items.iter().map(|i| (i.id.as_str(), i)).collect();
    let mut out: Vec<ChatUpdate> = new
        .items
        .iter()
        .filter(|i| before.get(i.id.as_str()) != Some(i))
        .map(|i| ChatUpdate::Upsert { item: i.clone() })
        .collect();
    let now: std::collections::HashSet<&str> = new.items.iter().map(|i| i.id.as_str()).collect();
    out.extend(
        old.items
            .iter()
            .filter(|i| !now.contains(i.id.as_str()))
            .map(|i| ChatUpdate::Remove { id: i.id.clone() }),
    );
    if old.status != new.status {
        out.push(ChatUpdate::Status { status: new.status });
    }
    out
}

/// One harness's side of the chat. `run` is the agent's live process as the snapshot found it.
#[async_trait]
pub trait ChatAdapter: Send + Sync {
    fn capabilities(&self, run: &AgentRow) -> Capabilities;

    /// The whole conversation now.
    async fn load(&self, run: &AgentRow) -> Result<Conversation>;

    /// Send updates until the run ends or `tx` closes. Default: reload every 700 ms and send
    /// what changed (fine for harnesses read from files).
    async fn watch(&self, run: &AgentRow, tx: mpsc::Sender<ChatUpdate>) -> Result<()> {
        let mut cur = self.load(run).await?;
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(700)).await;
            if tx.is_closed() {
                return Ok(());
            }
            let Ok(next) = self.load(run).await else {
                continue;
            };
            for u in diff(&cur, &next) {
                if tx.send(u).await.is_err() {
                    return Ok(());
                }
            }
            cur = next;
        }
    }

    async fn send(&self, run: &AgentRow, text: &str) -> Result<()>;

    async fn interrupt(&self, _run: &AgentRow) -> Result<()> {
        bail!("{} cannot be interrupted from the chat", self.name())
    }

    async fn answer_permission(
        &self,
        _run: &AgentRow,
        _request: &str,
        _option: &str,
    ) -> Result<()> {
        bail!("{} permission prompts are answered in its TUI", self.name())
    }

    /// One answer per question: the chosen labels (a free answer is a label too).
    async fn answer_question(
        &self,
        _run: &AgentRow,
        _request: &str,
        _answers: Vec<Vec<String>>,
    ) -> Result<()> {
        bail!("{} questions are answered in its TUI", self.name())
    }

    /// Hand held prompts back to the harness's own TUI (the user is about to look at it).
    async fn release(&self, _run: &AgentRow) -> Result<()> {
        Ok(())
    }

    /// Someone watches this agent's chat (`true`, repeated every few seconds while it lasts)
    /// or nobody does any more (`false`). A harness that holds prompts for the chat holds them
    /// only while it is watched.
    fn watching(&self, _run: &AgentRow, _on: bool) {}

    fn name(&self) -> &'static str;
}

/// The chat adapter of a harness (`None`: no chat for it yet).
pub fn adapter_for(harness: &str) -> Option<Box<dyn ChatAdapter>> {
    match harness {
        "opencode" => Some(Box::new(super::opencode::chat::OpenCodeChat)),
        "claude" => Some(Box::new(super::claude::chat::ClaudeChat)),
        "codex" => Some(Box::new(super::codex::chat::CodexChat)),
        _ => None,
    }
}

/// Short one-line title for a tool call from its input.
pub fn tool_title(name: &str, input: &serde_json::Value) -> String {
    let s = |k: &str| input.get(k).and_then(|v| v.as_str()).map(str::to_string);
    let t = s("command")
        .or_else(|| s("description"))
        .or_else(|| s("filePath"))
        .or_else(|| s("file_path"))
        .or_else(|| s("path"))
        .or_else(|| s("pattern"))
        .or_else(|| s("url"))
        .or_else(|| s("query"))
        .unwrap_or_default();
    let t = t.lines().next().unwrap_or("").to_string();
    if t.is_empty() {
        name.to_string()
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, text: &str) -> ChatItem {
        ChatItem {
            id: id.into(),
            at: None,
            kind: ChatKind::Assistant { text: text.into() },
        }
    }

    #[test]
    fn append_adds_to_text_and_output() {
        let mut c = Conversation {
            items: vec![item("a", "Hel")],
            ..Default::default()
        };
        c.apply(&ChatUpdate::Append {
            id: "a".into(),
            text: "lo".into(),
        });
        assert_eq!(c.items[0], item("a", "Hello"));
        c.apply(&ChatUpdate::Append {
            id: "nope".into(),
            text: "x".into(),
        });
        assert_eq!(c.items.len(), 1);
        let json = serde_json::to_value(ChatUpdate::Append {
            id: "a".into(),
            text: "x".into(),
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({"type": "append", "id": "a", "text": "x"})
        );
    }

    #[test]
    fn diff_upserts_removes_and_status() {
        let a = Conversation {
            items: vec![item("1", "a"), item("2", "b")],
            ..Default::default()
        };
        let mut b = a.clone();
        b.items[1] = item("2", "bc");
        b.items.push(item("3", "c"));
        b.items.remove(0);
        b.status = ChatStatus::Working;
        let d = diff(&a, &b);
        assert_eq!(d.len(), 4, "{d:?}");
        let mut c = a.clone();
        for u in &d {
            c.apply(u);
        }
        let ids: Vec<&str> = c.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["2", "3"]);
        assert_eq!(c.status, ChatStatus::Working);
        // A new session resets.
        b.session_id = Some("s2".into());
        assert!(matches!(diff(&a, &b)[0], ChatUpdate::Reset { .. }));
    }

    #[test]
    fn status_from_prompts() {
        let mut c = Conversation {
            items: vec![ChatItem {
                id: "p".into(),
                at: None,
                kind: ChatKind::Permission {
                    request: "per_1".into(),
                    title: "bash".into(),
                    detail: String::new(),
                    options: vec![],
                    state: PromptState::Open,
                },
            }],
            ..Default::default()
        };
        c.derive_status(true);
        assert_eq!(c.status, ChatStatus::Waiting);
    }

    #[test]
    fn titles() {
        assert_eq!(
            tool_title("bash", &serde_json::json!({"command": "ls -la\nmore"})),
            "ls -la"
        );
        assert_eq!(tool_title("todowrite", &serde_json::json!({})), "todowrite");
    }
}
