//! Codex's side of the chat: its app-server (JSON-RPC over a WebSocket on a unix socket), the
//! same server the agent's TUI is attached to (`codex --remote`, see `Codex::launch`). History
//! from `thread/read`, live items from its notifications, `turn/start` or `turn/steer` to send,
//! `turn/interrupt` to stop. Approval and question requests go to the TUI that owns the turn,
//! so they are answered in the harness.

use crate::agents::chat::*;
use crate::model::AgentRow;
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use chrono::{TimeZone, Utc};
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

pub struct CodexChat;

/// The app-server socket of a fleet agent.
pub fn socket(agent_id: &str) -> PathBuf {
    crate::agents::state_file::dir().join(format!("codex-{agent_id}.sock"))
}

/// One JSON-RPC connection to an app-server.
pub struct Rpc {
    ws: WebSocketStream<UnixStream>,
    next: u64,
    /// Notifications that arrived while waiting for a response.
    queued: VecDeque<Value>,
}

impl Rpc {
    pub async fn connect(path: &std::path::Path) -> Result<Self> {
        let stream = UnixStream::connect(path)
            .await
            .with_context(|| format!("codex app-server at {}", path.display()))?;
        let (ws, _) = tokio_tungstenite::client_async("ws://localhost/", stream)
            .await
            .context("codex app-server handshake")?;
        let mut rpc = Self {
            ws,
            next: 0,
            queued: VecDeque::new(),
        };
        rpc.call(
            "initialize",
            json!({ "clientInfo": { "name": "fleet", "version": crate::server::VERSION },
                    "capabilities": { "experimentalApi": true } }),
        )
        .await?;
        rpc.send(json!({ "method": "initialized" })).await?;
        Ok(rpc)
    }

    async fn send(&mut self, v: Value) -> Result<()> {
        self.ws.send(Message::Text(v.to_string().into())).await?;
        Ok(())
    }

    /// The next message from the server (`None`: closed).
    pub async fn recv(&mut self) -> Result<Option<Value>> {
        if let Some(v) = self.queued.pop_front() {
            return Ok(Some(v));
        }
        loop {
            match self.ws.next().await {
                None => return Ok(None),
                Some(Err(e)) => return Err(e.into()),
                Some(Ok(Message::Text(t))) => return Ok(Some(serde_json::from_str(&t)?)),
                Some(Ok(Message::Close(_))) => return Ok(None),
                Some(Ok(_)) => continue,
            }
        }
    }

    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next += 1;
        let id = self.next;
        self.send(json!({ "id": id, "method": method, "params": params }))
            .await?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            let msg = tokio::time::timeout_at(deadline, async {
                loop {
                    match self.ws.next().await {
                        None => return Ok::<_, anyhow::Error>(None),
                        Some(Err(e)) => return Err(e.into()),
                        Some(Ok(Message::Text(t))) => {
                            return Ok(Some(serde_json::from_str::<Value>(&t)?))
                        }
                        Some(Ok(Message::Close(_))) => return Ok(None),
                        Some(Ok(_)) => continue,
                    }
                }
            })
            .await
            .with_context(|| format!("codex {method}: no answer"))??;
            let Some(m) = msg else {
                bail!("codex app-server closed the connection during {method}");
            };
            if m.get("id").and_then(Value::as_u64) == Some(id) && m.get("method").is_none() {
                if let Some(e) = m.get("error") {
                    bail!(
                        "codex {method}: {}",
                        e.get("message").and_then(Value::as_str).unwrap_or("error")
                    );
                }
                return Ok(m.get("result").cloned().unwrap_or(Value::Null));
            }
            self.queued.push_back(m);
        }
    }
}

fn text_of_input(content: &Value) -> String {
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}

fn status_of(s: Option<&str>) -> ToolStatus {
    match s {
        Some("inProgress") => ToolStatus::Running,
        Some("completed") => ToolStatus::Done,
        Some("failed") | Some("declined") => ToolStatus::Error,
        _ => ToolStatus::Pending,
    }
}

/// One Codex thread item as a chat item (`None`: nothing to show).
pub fn item(v: &Value) -> Option<ChatItem> {
    let id = v.get("id")?.as_str()?.to_string();
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let kind = match v.get("type")?.as_str()? {
        "userMessage" => {
            let t = text_of_input(v.get("content")?);
            if t.trim().is_empty() {
                return None;
            }
            ChatKind::User { text: t }
        }
        "agentMessage" => ChatKind::Assistant { text: s("text") },
        "plan" => ChatKind::Assistant { text: s("text") },
        "reasoning" => {
            let parts: Vec<&str> = ["summary", "content"]
                .iter()
                .flat_map(|k| v.get(*k).and_then(Value::as_array).into_iter().flatten())
                .filter_map(Value::as_str)
                .collect();
            if parts.is_empty() {
                return None;
            }
            ChatKind::Reasoning {
                text: parts.join("\n"),
            }
        }
        "commandExecution" => ChatKind::Tool {
            name: "shell".into(),
            title: s("command").lines().next().unwrap_or("").into(),
            status: status_of(v.get("status").and_then(Value::as_str)),
            input: json!({ "command": s("command") }),
            output: s("aggregatedOutput"),
        },
        "fileChange" => {
            let changes = v
                .get("changes")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let paths: Vec<String> = changes
                .iter()
                .filter_map(|c| c.get("path").and_then(Value::as_str).map(str::to_string))
                .collect();
            ChatKind::Tool {
                name: "edit".into(),
                title: paths.join(", "),
                status: status_of(v.get("status").and_then(Value::as_str)),
                input: json!({ "files": paths }),
                output: changes
                    .iter()
                    .filter_map(|c| c.get("diff").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n"),
            }
        }
        "mcpToolCall" => ChatKind::Tool {
            name: format!("{}.{}", s("server"), s("tool")),
            title: s("tool"),
            status: status_of(v.get("status").and_then(Value::as_str)),
            input: v.get("arguments").cloned().unwrap_or(Value::Null),
            output: v
                .get("result")
                .or_else(|| v.get("error"))
                .filter(|x| !x.is_null())
                .map(|x| x.to_string())
                .unwrap_or_default(),
        },
        "webSearch" => ChatKind::Tool {
            name: "web_search".into(),
            title: s("query"),
            status: ToolStatus::Done,
            input: json!({ "query": s("query") }),
            output: String::new(),
        },
        _ => return None,
    };
    Some(ChatItem { id, at: None, kind })
}

/// A conversation from `thread/read` (turns with their items).
pub fn from_thread(run: &AgentRow, thread: &Value) -> (Conversation, Option<String>) {
    let mut c = Conversation {
        address: run.address.clone().unwrap_or_default(),
        harness: "codex".into(),
        session_id: run.session_id.clone(),
        capabilities: CodexChat.capabilities(run),
        ..Default::default()
    };
    let mut active = None;
    for t in thread
        .get("turns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let at = t
            .get("startedAt")
            .and_then(Value::as_i64)
            .and_then(|x| Utc.timestamp_opt(x, 0).single());
        if t.get("status").and_then(Value::as_str) == Some("inProgress") {
            active = t.get("id").and_then(Value::as_str).map(str::to_string);
        }
        for i in t
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(mut it) = item(i) {
                it.at = at;
                c.items.push(it);
            }
        }
    }
    c.derive_status(active.is_some());
    (c, active)
}

fn thread_id(run: &AgentRow) -> Result<&str> {
    run.session_id
        .as_deref()
        .context("Codex has no thread yet; send the first message in its harness")
}

async fn rpc(run: &AgentRow) -> Result<Rpc> {
    if run.machine.is_some() {
        bail!("the chat of an agent on a cloud machine is not available yet; open its harness");
    }
    let id = run
        .agent_id
        .as_deref()
        .context("this Codex was not started by fleet; open its harness")?;
    let path = socket(id);
    if !path.exists() {
        bail!("this Codex runs without fleet's app-server (started before 0.5); restart it through fleet to chat with it");
    }
    Rpc::connect(&path).await
}

async fn read(r: &mut Rpc, run: &AgentRow) -> Result<(Conversation, Option<String>)> {
    let tid = thread_id(run)?;
    let v = r
        .call(
            "thread/read",
            json!({ "threadId": tid, "includeTurns": true }),
        )
        .await?;
    Ok(from_thread(run, v.get("thread").unwrap_or(&Value::Null)))
}

#[async_trait]
impl ChatAdapter for CodexChat {
    fn name(&self) -> &'static str {
        "codex"
    }

    fn capabilities(&self, run: &AgentRow) -> Capabilities {
        let ok = run.machine.is_none()
            && run
                .agent_id
                .as_deref()
                .is_some_and(|id| socket(id).exists());
        Capabilities {
            send: ok,
            interrupt: ok,
            permissions: false,
            questions: false,
            live_text: ok,
        }
    }

    async fn load(&self, run: &AgentRow) -> Result<Conversation> {
        let mut r = rpc(run).await?;
        let (mut c, _) = read(&mut r, run).await?;
        if run.activity.is_waiting() {
            c.status = ChatStatus::Waiting;
        }
        Ok(c)
    }

    async fn watch(&self, run: &AgentRow, tx: mpsc::Sender<ChatUpdate>) -> Result<()> {
        let mut r = rpc(run).await?;
        let tid = thread_id(run)?.to_string();
        let (mut cur, _) = read(&mut r, run).await?;
        // Subscribe to the thread's events (it is already loaded by the TUI).
        r.call("thread/resume", json!({ "threadId": tid }))
            .await
            .ok();
        loop {
            let Some(m) = r.recv().await? else {
                return Ok(());
            };
            if tx.is_closed() {
                return Ok(());
            }
            let p = m.get("params").cloned().unwrap_or(Value::Null);
            if p.get("threadId")
                .and_then(Value::as_str)
                .is_some_and(|t| t != tid)
            {
                continue;
            }
            let mut out: Vec<ChatUpdate> = vec![];
            match m.get("method").and_then(Value::as_str).unwrap_or("") {
                "item/started" | "item/completed" => {
                    if let Some(it) = p.get("item").and_then(item) {
                        if cur.upsert(it.clone()) {
                            out.push(ChatUpdate::Upsert { item: it });
                        }
                    }
                }
                "item/agentMessage/delta" => {
                    let (Some(id), Some(d)) = (
                        p.get("itemId").and_then(Value::as_str),
                        p.get("delta").and_then(Value::as_str),
                    ) else {
                        continue;
                    };
                    match cur.items.iter_mut().find(|i| i.id == id) {
                        Some(i) => {
                            if let ChatKind::Assistant { text } = &mut i.kind {
                                text.push_str(d);
                                out.push(ChatUpdate::Append {
                                    id: id.into(),
                                    text: d.into(),
                                });
                            }
                        }
                        None => {
                            let it = ChatItem {
                                id: id.into(),
                                at: None,
                                kind: ChatKind::Assistant { text: d.into() },
                            };
                            cur.items.push(it.clone());
                            out.push(ChatUpdate::Upsert { item: it });
                        }
                    }
                }
                "item/commandExecution/outputDelta" => {
                    let (Some(id), Some(d)) = (
                        p.get("itemId").and_then(Value::as_str),
                        p.get("delta").and_then(Value::as_str),
                    ) else {
                        continue;
                    };
                    if let Some(i) = cur.items.iter_mut().find(|i| i.id == id) {
                        if let ChatKind::Tool { output, .. } = &mut i.kind {
                            output.push_str(d);
                            out.push(ChatUpdate::Append {
                                id: id.into(),
                                text: d.into(),
                            });
                        }
                    }
                }
                "turn/started" => {
                    cur.status = ChatStatus::Working;
                    out.push(ChatUpdate::Status { status: cur.status });
                }
                "turn/completed" => {
                    cur.status = ChatStatus::Idle;
                    out.push(ChatUpdate::Status { status: cur.status });
                }
                _ => {}
            }
            for u in out {
                if tx.send(u).await.is_err() {
                    return Ok(());
                }
            }
        }
    }

    async fn send(&self, run: &AgentRow, text: &str) -> Result<()> {
        let mut r = rpc(run).await?;
        let tid = thread_id(run)?.to_string();
        let (_, active) = read(&mut r, run).await?;
        let input = json!([{ "type": "text", "text": text }]);
        match active {
            Some(turn) => r
                .call(
                    "turn/steer",
                    json!({ "threadId": tid, "expectedTurnId": turn, "input": input }),
                )
                .await
                .map(|_| ()),
            None => r
                .call("turn/start", json!({ "threadId": tid, "input": input }))
                .await
                .map(|_| ()),
        }
    }

    async fn interrupt(&self, run: &AgentRow) -> Result<()> {
        let mut r = rpc(run).await?;
        let tid = thread_id(run)?.to_string();
        let (_, active) = read(&mut r, run).await?;
        let Some(turn) = active else {
            bail!("Codex is not working on a turn");
        };
        r.call("turn/interrupt", json!({ "threadId": tid, "turnId": turn }))
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> AgentRow {
        serde_json::from_value(json!({
            "machine": null, "adapter": "codex", "pid": 1, "cwd": "/w",
            "session_id": "th_1", "title": null, "mode": null, "activity": "idle",
            "running_tool": null, "plan_url": null, "plan_title": null, "port": null,
            "last_activity": null, "agent_id": "a_nosock", "address": "fix-a/codex"
        }))
        .unwrap()
    }

    #[test]
    fn maps_thread_items() {
        let thread = json!({ "turns": [
          { "id": "t1", "status": "completed", "startedAt": 1765000000, "items": [
            { "type": "userMessage", "id": "i1", "content": [{ "type": "text", "text": "fix it" }] },
            { "type": "reasoning", "id": "i2", "summary": ["look"], "content": [] },
            { "type": "commandExecution", "id": "i3", "command": "cargo test", "status": "failed",
              "aggregatedOutput": "1 failed", "cwd": "/w" },
            { "type": "fileChange", "id": "i4", "status": "completed",
              "changes": [{ "path": "src/a.rs", "kind": { "type": "update" }, "diff": "+x" }] },
            { "type": "agentMessage", "id": "i5", "text": "Done." },
            { "type": "contextCompaction", "id": "i6" }
          ]},
          { "id": "t2", "status": "inProgress", "items": [] }
        ]});
        let (c, active) = from_thread(&run(), &thread);
        assert_eq!(active.as_deref(), Some("t2"));
        assert_eq!(c.status, ChatStatus::Working);
        let kinds: Vec<String> = c
            .items
            .iter()
            .map(|i| match &i.kind {
                ChatKind::Tool {
                    name,
                    status,
                    title,
                    ..
                } => format!("{name}:{status:?}:{title}"),
                ChatKind::User { text } => format!("user:{text}"),
                ChatKind::Assistant { text } => format!("assistant:{text}"),
                ChatKind::Reasoning { .. } => "reasoning".into(),
                k => format!("{k:?}"),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "user:fix it",
                "reasoning",
                "shell:Error:cargo test",
                "edit:Done:src/a.rs",
                "assistant:Done."
            ]
        );
        assert!(!c.capabilities.send, "no socket: no chat");
    }

    /// The real app-server, with a scratch CODEX_HOME and no model request:
    /// `FLEET_LIVE_CODEX=<path to codex> cargo test -p fleet-core live_codex -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn live_codex() {
        let Ok(bin) = std::env::var("FLEET_LIVE_CODEX") else {
            return;
        };
        let d = tempfile::tempdir().unwrap();
        let sock = d.path().join("s.sock");
        std::fs::create_dir_all(d.path().join("home")).unwrap();
        let mut child = tokio::process::Command::new(&bin)
            .args([
                "app-server",
                "--listen",
                &format!("unix://{}", sock.display()),
            ])
            .env("CODEX_HOME", d.path().join("home"))
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut r = None;
        let mut last = String::new();
        for _ in 0..150 {
            match Rpc::connect(&sock).await {
                Ok(c) => {
                    r = Some(c);
                    break;
                }
                Err(e) => last = format!("{e:#}"),
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let mut r = r.unwrap_or_else(|| panic!("app-server did not answer within 15 s: {last}"));
        let list = r.call("thread/list", json!({})).await.unwrap();
        println!(
            "thread/list: {}",
            list.to_string().chars().take(200).collect::<String>()
        );
        let e = r
            .call(
                "thread/read",
                json!({ "threadId": "00000000-0000-0000-0000-000000000000" }),
            )
            .await
            .unwrap_err();
        println!("thread/read of an unknown thread: {e:#}");
        child.kill().await.ok();
    }
}
