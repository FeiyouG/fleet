//! opencode's side of the chat: its HTTP API and event stream on the agent's `--port`, the
//! same server its TUI uses (routes from opencode 1.18.35's own OpenAPI document).

use crate::agents::chat::*;
use crate::model::AgentRow;
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use chrono::{DateTime, TimeZone, Utc};
use futures::StreamExt;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::mpsc;

pub struct OpenCodeChat;

struct Api {
    base: String,
    dir: String,
    session: Option<String>,
    http: reqwest::Client,
    /// Bearer token of a cloud machine's private link to the port.
    token: Option<String>,
}

impl Api {
    fn of(run: &AgentRow) -> Result<Self> {
        let port = run
            .port
            .context("this opencode was not started by fleet with --port; open its harness")?;
        // On a cloud machine opencode listens on the machine's loopback: the server reaches
        // it through the provider's private link to the port (`AgentRow::api`).
        let (base, token) = match (&run.machine, &run.api) {
            (None, _) => (format!("http://127.0.0.1:{port}"), None),
            (Some(_), Some(p)) => (p.base.clone(), Some(p.token.clone())),
            (Some(m), None) => bail!("no link to {m}'s port {port} yet; open its harness"),
        };
        Ok(Self {
            base,
            dir: run.cwd.to_string_lossy().into_owned(),
            session: run.session_id.clone(),
            http: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(if token.is_some() { 10 } else { 2 }))
                // A refused token comes back as a redirect to a sign-in page: an error here.
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            token,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    fn req(&self, m: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let r = self
            .http
            .request(m, self.url(path))
            .query(&[("directory", &self.dir)]);
        match &self.token {
            Some(t) => r.bearer_auth(t),
            None => r,
        }
    }

    async fn get(&self, path: &str) -> Result<Value> {
        let r = self
            .req(reqwest::Method::GET, path)
            // A long conversation is megabytes, slow through a cloud link.
            .timeout(Duration::from_secs(if self.token.is_some() {
                60
            } else {
                10
            }))
            .send()
            .await
            .with_context(|| format!("opencode GET {path}"))?;
        if !r.status().is_success() {
            bail!("opencode GET {path}: {}", r.status());
        }
        Ok(r.json().await?)
    }

    async fn post(&self, path: &str, body: Value) -> Result<()> {
        let r = self
            .req(reqwest::Method::POST, path)
            .timeout(Duration::from_secs(15))
            .json(&body)
            .send()
            .await
            .with_context(|| format!("opencode POST {path}"))?;
        if !r.status().is_success() {
            let s = r.status();
            let t = r.text().await.unwrap_or_default();
            bail!(
                "opencode POST {path}: {s} {}",
                t.chars().take(300).collect::<String>()
            );
        }
        Ok(())
    }

    fn session(&self) -> Result<&str> {
        self.session
            .as_deref()
            .context("opencode has no session yet; send the first message in its harness")
    }
}

/// The conversation a TUI in `dir` shows, from `GET /session`: the most recently updated
/// session started in `dir` without a parent (subagents' sessions have one). `GET /session`
/// lists every session of the repo, so other agents' checkouts of it on the same machine
/// are left out by their directory.
pub fn newest_root(sessions: &Value, dir: &str) -> Option<String> {
    let dir = dir.trim_end_matches('/');
    sessions
        .as_array()?
        .iter()
        .filter(|s| s.get("parentID").is_none_or(Value::is_null))
        .filter(|s| {
            s.get("directory")
                .and_then(Value::as_str)
                .is_some_and(|d| d.trim_end_matches('/') == dir)
        })
        .max_by_key(|s| s.pointer("/time/updated").and_then(Value::as_i64))
        .and_then(|s| s.get("id").and_then(Value::as_str))
        .map(str::to_string)
}

/// The session of an opencode reached through its API (an agent on a cloud machine, whose
/// published state carries no session id).
pub async fn current_session(run: &AgentRow) -> Result<Option<String>> {
    let api = Api::of(run)?;
    Ok(newest_root(&api.get("/session").await?, &api.dir))
}

fn ms(v: Option<&Value>) -> Option<DateTime<Utc>> {
    v.and_then(Value::as_i64)
        .and_then(|m| Utc.timestamp_millis_opt(m).single())
}

/// One opencode message part as a chat item (`None`: nothing to show).
pub fn part_item(role: &str, p: &Value) -> Option<ChatItem> {
    let id = p.get("id")?.as_str()?.to_string();
    let at = ms(p.pointer("/time/start")).or_else(|| ms(p.pointer("/state/time/start")));
    let text = || {
        p.get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let kind = match p.get("type")?.as_str()? {
        "text" if p.get("synthetic").and_then(Value::as_bool) == Some(true) => return None,
        "text" if role == "user" => ChatKind::User { text: text() },
        "text" => ChatKind::Assistant { text: text() },
        "reasoning" => {
            let t = text();
            if t.trim().is_empty() {
                return None;
            }
            ChatKind::Reasoning { text: t }
        }
        "tool" => {
            let name = p.get("tool")?.as_str()?.to_string();
            let st = p.get("state")?;
            let input = st.get("input").cloned().unwrap_or(Value::Null);
            let status = match st.get("status").and_then(Value::as_str) {
                Some("pending") => ToolStatus::Pending,
                Some("running") => ToolStatus::Running,
                Some("completed") => ToolStatus::Done,
                _ => ToolStatus::Error,
            };
            let title = st
                .get("title")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| tool_title(&name, &input));
            let output = st
                .get("output")
                .or_else(|| st.get("error"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            ChatKind::Tool {
                name,
                title,
                status,
                input,
                output,
            }
        }
        _ => return None,
    };
    Some(ChatItem { id, at, kind })
}

fn permission_item(p: &Value, state: PromptState) -> Option<ChatItem> {
    let request = p.get("id")?.as_str()?.to_string();
    let kind = p
        .get("permission")
        .and_then(Value::as_str)
        .unwrap_or("permission");
    let patterns: Vec<&str> = p
        .get("patterns")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    Some(ChatItem {
        id: request.clone(),
        at: None,
        kind: ChatKind::Permission {
            request,
            title: format!("Allow {kind}?"),
            detail: patterns.join("\n"),
            options: vec![
                PromptOption {
                    id: "once".into(),
                    label: "Allow once".into(),
                },
                PromptOption {
                    id: "always".into(),
                    label: "Always allow".into(),
                },
                PromptOption {
                    id: "reject".into(),
                    label: "Deny".into(),
                },
            ],
            state,
        },
    })
}

fn question_item(q: &Value, state: PromptState) -> Option<ChatItem> {
    let request = q.get("id")?.as_str()?.to_string();
    let questions = q
        .get("questions")
        .and_then(Value::as_array)?
        .iter()
        .map(|x| Question {
            header: x.get("header").and_then(Value::as_str).unwrap_or("").into(),
            question: x
                .get("question")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
            multiple: x.get("multiple").and_then(Value::as_bool).unwrap_or(false),
            options: x
                .get("options")
                .and_then(Value::as_array)
                .map(|o| {
                    o.iter()
                        .map(|o| QuestionOption {
                            label: o.get("label").and_then(Value::as_str).unwrap_or("").into(),
                            description: o
                                .get("description")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .into(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect();
    Some(ChatItem {
        id: request.clone(),
        at: None,
        kind: ChatKind::Question {
            request,
            questions,
            state,
        },
    })
}

fn todo_item(todos: &Value) -> Option<ChatItem> {
    let items: Vec<TodoItem> = todos
        .as_array()?
        .iter()
        .map(|t| TodoItem {
            text: t
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
            status: t.get("status").and_then(Value::as_str).unwrap_or("").into(),
        })
        .collect();
    (!items.is_empty()).then(|| ChatItem {
        id: "todo".into(),
        at: None,
        kind: ChatKind::Todo { items },
    })
}

/// A conversation from opencode's answers (messages, open permissions and questions, todos).
pub fn build(
    run: &AgentRow,
    messages: &Value,
    permissions: &Value,
    questions: &Value,
    todos: &Value,
    working: bool,
) -> Conversation {
    let sid = run.session_id.clone();
    let mut c = Conversation {
        address: run.address.clone().unwrap_or_default(),
        harness: "opencode".into(),
        session_id: sid.clone(),
        capabilities: OpenCodeChat.capabilities(run),
        ..Default::default()
    };
    for m in messages.as_array().into_iter().flatten() {
        let role = m
            .pointer("/info/role")
            .and_then(Value::as_str)
            .unwrap_or("");
        for p in m
            .get("parts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(i) = part_item(role, p) {
                c.items.push(i);
            }
        }
    }
    // Every prompt of the process: one raised by a subagent (an explore or general task)
    // blocks the main session just the same, and only the TUI would show it otherwise.
    for p in permissions.as_array().into_iter().flatten() {
        if let Some(i) = permission_item(p, PromptState::Open) {
            c.items.push(i);
        }
    }
    for q in questions.as_array().into_iter().flatten() {
        if let Some(i) = question_item(q, PromptState::Open) {
            c.items.push(i);
        }
    }
    if let Some(t) = todo_item(todos) {
        c.items.push(t);
    }
    c.derive_status(working);
    c
}

/// What one event on opencode's stream means for the chat.
#[derive(Debug, PartialEq)]
pub enum Hint {
    Item(ChatItem),
    /// Append to the text of an item.
    Delta(String, String),
    /// Something else changed: reload.
    Reload,
    Ignore,
}

/// Events about permission prompts and questions, of any session of the process.
const PROMPT_EVENTS: &[&str] = &[
    "permission.asked",
    "permission.updated",
    "permission.replied",
    "question.asked",
    "question.replied",
    "question.rejected",
];

/// Read one event of `GET /event` for session `sid`. `roles` maps message ids to roles.
pub fn hint(ev: &Value, sid: &str, roles: &mut HashMap<String, String>) -> Hint {
    let kind = ev.get("type").and_then(Value::as_str).unwrap_or("");
    // A subagent's prompt waits on the main session too: whatever session asks, show it.
    if PROMPT_EVENTS.contains(&kind) {
        return Hint::Reload;
    }
    let props = ev.get("properties").unwrap_or(&Value::Null);
    let session = props
        .get("sessionID")
        .or_else(|| props.pointer("/part/sessionID"))
        .or_else(|| props.pointer("/info/sessionID"))
        .and_then(Value::as_str);
    if session.is_some_and(|s| s != sid) {
        return Hint::Ignore;
    }
    match kind {
        "message.updated" => {
            if let (Some(id), Some(role)) = (
                props.pointer("/info/id").and_then(Value::as_str),
                props.pointer("/info/role").and_then(Value::as_str),
            ) {
                roles.insert(id.into(), role.into());
            }
            Hint::Ignore
        }
        "message.part.updated" => {
            let Some(p) = props.get("part") else {
                return Hint::Ignore;
            };
            let mid = p.get("messageID").and_then(Value::as_str).unwrap_or("");
            match roles.get(mid) {
                Some(role) => part_item(role, p).map(Hint::Item).unwrap_or(Hint::Ignore),
                None => Hint::Reload,
            }
        }
        "message.part.delta" => match (
            props.get("partID").and_then(Value::as_str),
            props.get("field").and_then(Value::as_str),
            props.get("delta").and_then(Value::as_str),
        ) {
            (Some(id), Some("text"), Some(d)) => Hint::Delta(id.into(), d.into()),
            _ => Hint::Ignore,
        },
        "session.status"
        | "session.idle"
        | "todo.updated"
        | "message.removed"
        | "message.part.removed"
        | "session.error" => Hint::Reload,
        _ => Hint::Ignore,
    }
}

/// Append a network chunk to `buf`. A character split across chunks (CJK, emoji) waits in
/// `rest` for its other bytes instead of becoming U+FFFD.
pub fn push_utf8(rest: &mut Vec<u8>, buf: &mut String, chunk: &[u8]) {
    rest.extend_from_slice(chunk);
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                buf.push_str(s);
                rest.clear();
                return;
            }
            Err(e) => {
                let good = e.valid_up_to();
                buf.push_str(std::str::from_utf8(&rest[..good]).expect("valid prefix"));
                match e.error_len() {
                    // Incomplete at the end: keep it for the next chunk.
                    None => {
                        rest.drain(..good);
                        return;
                    }
                    // Really invalid bytes: replace them, as a lossy decode would.
                    Some(n) => {
                        buf.push('\u{fffd}');
                        rest.drain(..good + n);
                    }
                }
            }
        }
    }
}

/// Parse a text/event-stream chunk buffer: whole `data:` payloads out, the rest kept.
pub fn sse_take(buf: &mut String) -> Vec<String> {
    let mut out = vec![];
    while let Some(end) = buf.find("\n\n") {
        let block: String = buf.drain(..end + 2).collect();
        let data: Vec<&str> = block
            .lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .map(|l| l.strip_prefix(' ').unwrap_or(l))
            .collect();
        if !data.is_empty() {
            out.push(data.join("\n"));
        }
    }
    out
}

#[async_trait]
impl ChatAdapter for OpenCodeChat {
    fn name(&self) -> &'static str {
        "opencode"
    }

    fn capabilities(&self, run: &AgentRow) -> Capabilities {
        // Its API answers: here, or on a cloud machine through the private link.
        let api = run.port.is_some() && (run.machine.is_none() || run.api.is_some());
        Capabilities {
            send: api,
            interrupt: api,
            permissions: api,
            questions: api,
            live_text: api,
        }
    }

    async fn load(&self, run: &AgentRow) -> Result<Conversation> {
        let api = Api::of(run)?;
        let Ok(sid) = api.session() else {
            return Ok(build(
                run,
                &json!([]),
                &json!([]),
                &json!([]),
                &json!([]),
                false,
            ));
        };
        let (mp, tp) = (
            format!("/session/{sid}/message"),
            format!("/session/{sid}/todo"),
        );
        let (m, p, q, t, s) = tokio::join!(
            api.get(&mp),
            api.get("/permission"),
            api.get("/question"),
            api.get(&tp),
            api.get("/session/status"),
        );
        let working = s
            .ok()
            .and_then(|s| s.get(sid).cloned())
            .and_then(|v| v.get("type").and_then(Value::as_str).map(str::to_string))
            .is_some_and(|t| t != "idle");
        let mut c = build(
            run,
            &m?,
            &p.unwrap_or(json!([])),
            &q.unwrap_or(json!([])),
            &t.unwrap_or(json!([])),
            working,
        );
        if run.activity.is_waiting() {
            c.status = ChatStatus::Waiting;
        }
        Ok(c)
    }

    async fn watch(&self, run: &AgentRow, tx: mpsc::Sender<ChatUpdate>) -> Result<()> {
        let api = Api::of(run)?;
        let sid = api.session()?.to_string();
        let mut cur = self.load(run).await?;
        let mut roles: HashMap<String, String> = HashMap::new();
        if let Ok(m) = api.get(&format!("/session/{sid}/message")).await {
            for x in m.as_array().into_iter().flatten() {
                if let (Some(id), Some(r)) = (
                    x.pointer("/info/id").and_then(Value::as_str),
                    x.pointer("/info/role").and_then(Value::as_str),
                ) {
                    roles.insert(id.into(), r.into());
                }
            }
        }
        let r = api
            .req(reqwest::Method::GET, "/event")
            .header("accept", "text/event-stream")
            .send()
            .await
            .context("opencode event stream")?;
        if !r.status().is_success() {
            bail!("opencode event stream: {}", r.status());
        }
        let mut body = r.bytes_stream();
        let mut buf = String::new();
        let mut rest = vec![];
        let mut reload_due: Option<tokio::time::Instant> = None;
        loop {
            let timeout = reload_due
                .map(|d| d.saturating_duration_since(tokio::time::Instant::now()))
                .unwrap_or(Duration::from_secs(30));
            let chunk = tokio::time::timeout(timeout, body.next()).await;
            match chunk {
                Ok(Some(Ok(b))) => push_utf8(&mut rest, &mut buf, &b),
                Ok(Some(Err(e))) => return Err(e.into()),
                Ok(None) => return Ok(()),
                // Quiet for a while. On a cloud machine nothing tells fleet about a new
                // session (`/new`): look, and end the watch so the chat follows it.
                Err(_) if run.api.is_some() && reload_due.is_none() => {
                    if matches!(current_session(run).await, Ok(Some(s)) if s != sid) {
                        return Ok(());
                    }
                }
                Err(_) => {}
            }
            for data in sse_take(&mut buf) {
                let Ok(ev) = serde_json::from_str::<Value>(&data) else {
                    continue;
                };
                match hint(&ev, &sid, &mut roles) {
                    Hint::Item(item) => {
                        if cur.upsert(item.clone())
                            && tx.send(ChatUpdate::Upsert { item }).await.is_err()
                        {
                            return Ok(());
                        }
                        if cur.status == ChatStatus::Idle {
                            cur.status = ChatStatus::Working;
                            let _ = tx.send(ChatUpdate::Status { status: cur.status }).await;
                        }
                    }
                    Hint::Delta(id, d) => {
                        if let Some(it) = cur.items.iter_mut().find(|i| i.id == id) {
                            if !matches!(it.kind, ChatKind::Tool { .. }) && it.kind.append(&d) {
                                let u = ChatUpdate::Append { id, text: d };
                                if tx.send(u).await.is_err() {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    Hint::Reload => {
                        reload_due.get_or_insert(
                            tokio::time::Instant::now() + Duration::from_millis(150),
                        );
                    }
                    Hint::Ignore => {}
                }
            }
            if reload_due.is_some_and(|d| d <= tokio::time::Instant::now()) {
                reload_due = None;
                if let Ok(next) = self.load(run).await {
                    for u in diff(&cur, &next) {
                        if tx.send(u).await.is_err() {
                            return Ok(());
                        }
                    }
                    cur = next;
                }
            }
            if tx.is_closed() {
                return Ok(());
            }
        }
    }

    async fn send(&self, run: &AgentRow, text: &str) -> Result<()> {
        if let (Some(url), Some(tok)) = (&run.control_url, &run.control_token) {
            let msg = crate::agents::SendMsg {
                text: text.into(),
                model: None,
                mode: None,
            };
            return super::http::control_send(url, tok, &msg).await;
        }
        let api = Api::of(run)?;
        let sid = api.session()?;
        api.post(
            &format!("/session/{sid}/prompt_async"),
            json!({ "parts": [{ "type": "text", "text": text }] }),
        )
        .await
    }

    async fn interrupt(&self, run: &AgentRow) -> Result<()> {
        let api = Api::of(run)?;
        let sid = api.session()?;
        api.post(&format!("/session/{sid}/abort"), json!({})).await
    }

    async fn answer_permission(&self, run: &AgentRow, request: &str, option: &str) -> Result<()> {
        if !["once", "always", "reject"].contains(&option) {
            bail!("opencode answers a permission with once, always or reject, not `{option}`");
        }
        Api::of(run)?
            .post(
                &format!("/permission/{request}/reply"),
                json!({ "reply": option }),
            )
            .await
    }

    async fn answer_question(
        &self,
        run: &AgentRow,
        request: &str,
        answers: Vec<Vec<String>>,
    ) -> Result<()> {
        Api::of(run)?
            .post(
                &format!("/question/{request}/reply"),
                json!({ "answers": answers }),
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tui_session_is_the_newest_root() {
        let v = json!([
            {"id": "old", "directory": "/w", "time": {"updated": 1}},
            {"id": "sub", "directory": "/w", "parentID": "root", "time": {"updated": 9}},
            {"id": "root", "directory": "/w/", "parentID": null, "time": {"updated": 5}},
            // Another agent's checkout of the same repo on that machine.
            {"id": "other", "directory": "/w2", "time": {"updated": 7}},
            {"id": "nodir", "time": {"updated": 8}},
        ]);
        assert_eq!(newest_root(&v, "/w").as_deref(), Some("root"));
        assert_eq!(newest_root(&v, "/w2/").as_deref(), Some("other"));
        assert_eq!(newest_root(&v, "/elsewhere"), None);
        assert_eq!(newest_root(&json!([]), "/w"), None);
    }

    #[test]
    fn a_private_link_splits_into_base_and_token() {
        let p =
            crate::model::ApiProxy::from_link("https://4096-a.instabox.app/?_token=ibp_x").unwrap();
        assert_eq!(p.base, "https://4096-a.instabox.app");
        assert_eq!(p.token, "ibp_x");
        assert!(crate::model::ApiProxy::from_link("https://4096-a.instabox.app/").is_none());
        // Through the link: the base, and the token as a bearer token.
        let mut r = run();
        r.machine = Some("ibx".into());
        assert!(Api::of(&r).is_err(), "a cloud run needs its link");
        assert!(!OpenCodeChat.capabilities(&r).send);
        r.api = Some(p);
        let api = Api::of(&r).unwrap();
        assert_eq!(api.url("/event"), "https://4096-a.instabox.app/event");
        assert_eq!(api.token.as_deref(), Some("ibp_x"));
        assert!(OpenCodeChat.capabilities(&r).live_text);
    }

    #[test]
    fn utf8_split_across_chunks_survives() {
        let text = "data: 你好 👋\n\n".as_bytes();
        // Every split point, including inside the 3- and 4-byte characters.
        for i in 0..text.len() {
            let (mut rest, mut buf) = (vec![], String::new());
            push_utf8(&mut rest, &mut buf, &text[..i]);
            push_utf8(&mut rest, &mut buf, &text[i..]);
            assert_eq!(sse_take(&mut buf), vec!["你好 👋"], "split at {i}");
            assert!(rest.is_empty());
        }
        let (mut rest, mut buf) = (vec![], String::new());
        push_utf8(&mut rest, &mut buf, b"a\xffb");
        assert_eq!(buf, "a\u{fffd}b");
    }

    fn run() -> AgentRow {
        serde_json::from_value(json!({
            "machine": null, "adapter": "opencode", "pid": 1, "cwd": "/w/a",
            "session_id": "ses_1", "title": null, "mode": null, "activity": "idle",
            "running_tool": null, "plan_url": null, "plan_title": null, "port": 4096,
            "last_activity": null, "address": "fix-a/opencode"
        }))
        .unwrap()
    }

    #[test]
    fn builds_a_conversation_from_opencode_answers() {
        let messages = json!([
          {"info": {"id": "msg_1", "role": "user", "sessionID": "ses_1"},
           "parts": [{"id": "prt_1", "type": "text", "text": "fix it", "sessionID": "ses_1", "messageID": "msg_1"},
                     {"id": "prt_s", "type": "text", "text": "ctx", "synthetic": true}]},
          {"info": {"id": "msg_2", "role": "assistant", "sessionID": "ses_1"},
           "parts": [{"id": "prt_2", "type": "step-start"},
                     {"id": "prt_3", "type": "reasoning", "text": "thinking", "time": {"start": 1}},
                     {"id": "prt_4", "type": "tool", "tool": "bash", "callID": "c",
                      "state": {"status": "completed", "input": {"command": "ls"}, "output": "a\nb", "title": "List files", "time": {"start": 1, "end": 2}}},
                     {"id": "prt_5", "type": "text", "text": "Done."}]}
        ]);
        let perms = json!([
          {"id": "per_1", "sessionID": "ses_1", "permission": "bash", "patterns": ["rm -rf build"], "metadata": {}, "always": []},
          {"id": "per_x", "sessionID": "ses_subagent", "permission": "external_directory", "patterns": ["/w/b/*"], "metadata": {}, "always": []}
        ]);
        let qs = json!([{"id": "que_1", "sessionID": "ses_1", "questions": [
          {"question": "Which?", "header": "Pick", "options": [{"label": "A", "description": "first"}]}]}]);
        let todos =
            json!([{"content": "write tests", "status": "in_progress", "priority": "high"}]);
        let c = build(&run(), &messages, &perms, &qs, &todos, true);
        let kinds: Vec<&str> = c
            .items
            .iter()
            .map(|i| match &i.kind {
                ChatKind::User { .. } => "user",
                ChatKind::Assistant { .. } => "assistant",
                ChatKind::Reasoning { .. } => "reasoning",
                ChatKind::Tool { .. } => "tool",
                ChatKind::Permission { .. } => "permission",
                ChatKind::Question { .. } => "question",
                ChatKind::Todo { .. } => "todo",
                ChatKind::Notice { .. } => "notice",
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "user",
                "reasoning",
                "tool",
                "assistant",
                "permission",
                "permission",
                "question",
                "todo"
            ]
        );
        assert_eq!(c.status, ChatStatus::Waiting);
        match &c.items[2].kind {
            ChatKind::Tool {
                title,
                status,
                output,
                ..
            } => {
                assert_eq!(title, "List files");
                assert_eq!(*status, ToolStatus::Done);
                assert_eq!(output, "a\nb");
            }
            k => panic!("{k:?}"),
        }
    }

    #[test]
    fn reads_the_event_stream() {
        let mut buf = String::from(
            "data: {\"type\":\"message.part.delta\",\"properties\":{\"sessionID\":\"ses_1\",\"messageID\":\"msg_2\",\"partID\":\"prt_5\",\"field\":\"text\",\"delta\":\" more\"}}\n\ndata: {\"type\":\"permission.asked\"",
        );
        let got = sse_take(&mut buf);
        assert_eq!(got.len(), 1);
        assert!(buf.starts_with("data: {\"type\":\"permission"));
        let mut roles = HashMap::new();
        let ev: Value = serde_json::from_str(&got[0]).unwrap();
        assert_eq!(
            hint(&ev, "ses_1", &mut roles),
            Hint::Delta("prt_5".into(), " more".into())
        );
        assert_eq!(hint(&ev, "ses_other", &mut roles), Hint::Ignore);
        let upd = json!({"type": "message.updated", "properties": {"sessionID": "ses_1", "info": {"id": "msg_2", "role": "assistant", "sessionID": "ses_1"}}});
        assert_eq!(hint(&upd, "ses_1", &mut roles), Hint::Ignore);
        let part = json!({"type": "message.part.updated", "properties": {"sessionID": "ses_1", "time": 1,
            "part": {"id": "prt_9", "messageID": "msg_2", "sessionID": "ses_1", "type": "text", "text": "hi"}}});
        assert!(matches!(hint(&part, "ses_1", &mut roles), Hint::Item(_)));
        let asked = json!({"type": "permission.asked", "properties": {"id": "per_1", "sessionID": "ses_1"}});
        assert_eq!(hint(&asked, "ses_1", &mut roles), Hint::Reload);
        // a subagent's prompt blocks the main session too
        assert_eq!(hint(&asked, "ses_main", &mut roles), Hint::Reload);
    }
}

/// Read-only check against a live opencode: `FLEET_LIVE_OPENCODE=<port>:<session>:<cwd>
/// cargo test -p fleet-core live_opencode -- --ignored --nocapture`.
#[cfg(test)]
mod live {
    use super::*;

    #[tokio::test]
    #[ignore]
    async fn live_opencode() {
        let Ok(spec) = std::env::var("FLEET_LIVE_OPENCODE") else {
            return;
        };
        let mut it = spec.splitn(3, ':');
        let (port, sid, cwd) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
        let run: AgentRow = serde_json::from_value(json!({
            "machine": null, "adapter": "opencode", "pid": 1, "cwd": cwd,
            "session_id": sid, "title": null, "mode": null, "activity": "idle",
            "running_tool": null, "plan_url": null, "plan_title": null,
            "port": port.parse::<u16>().unwrap(), "last_activity": null
        }))
        .unwrap();
        let c = OpenCodeChat.load(&run).await.unwrap();
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for i in &c.items {
            *counts
                .entry(match &i.kind {
                    ChatKind::User { .. } => "user",
                    ChatKind::Assistant { .. } => "assistant",
                    ChatKind::Reasoning { .. } => "reasoning",
                    ChatKind::Tool { .. } => "tool",
                    ChatKind::Permission { .. } => "permission",
                    ChatKind::Question { .. } => "question",
                    ChatKind::Todo { .. } => "todo",
                    ChatKind::Notice { .. } => "notice",
                })
                .or_default() += 1;
        }
        println!("status {:?}, {} items: {counts:?}", c.status, c.items.len());
        let (tx, mut rx) = mpsc::channel(64);
        let w = tokio::spawn(async move { OpenCodeChat.watch(&run, tx).await });
        let got = tokio::time::timeout(Duration::from_secs(4), rx.recv()).await;
        println!(
            "watch after 4 s: {}",
            if got.is_ok() {
                "an update"
            } else {
                "quiet (connected, no change)"
            }
        );
        assert!(
            !w.is_finished() || got.is_ok(),
            "the event stream stayed open"
        );
        w.abort();
    }
}
