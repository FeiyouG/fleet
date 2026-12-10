//! Agent chat over the API (spec: agent-chat, "Chat over the API").
//!
//! One hub per agent address, started by its first subscriber: it runs the harness adapter's
//! `watch` (restarting it with the newest run when the run changes or the watch ends), keeps
//! the current conversation, and fans changes out to every client as Server-Sent Events. It
//! stops 30 s after its last subscriber leaves. Every 2 s it tells the adapter whether anyone
//! watches (`ChatAdapter::watching`): Claude holds prompts for the chat only while someone does.
//! It starts over when the agent's process or session changes (`/new`, `/clear`), backs off
//! when the watch keeps ending at once (with a notice in the chat), and sends a client that
//! fell behind the whole conversation again.
//!
//! ```text
//! GET  /v1/addresses/{addr}/chat                 -> Conversation
//! GET  /v1/addresses/{addr}/chat/events          -> SSE `chat`: ChatUpdate (a reset first)
//! POST /v1/addresses/{addr}/interrupt            -> 204
//! POST /v1/addresses/{addr}/permissions/{id}     {option}  -> 204
//! POST /v1/addresses/{addr}/questions/{id}       {answers} -> 204
//! POST /v1/addresses/{addr}/release              -> 204 (held prompts go to the harness)
//! ```

use super::ops::Problem;
use super::State;
use crate::agents::chat::{self, ChatAdapter, ChatStatus, ChatUpdate, Conversation};
use crate::model::{AgentRow, Fleet};
use axum::http::StatusCode;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc};

/// An agent fleet can chat with: its harness and its live run (`None`: stopped).
pub struct Target {
    pub address: String,
    pub harness: String,
    pub run: Option<AgentRow>,
}

/// The agent at `address` in a snapshot: a workspace address, or a task with one agent.
pub fn target(f: &Fleet, address: &str) -> Option<Target> {
    let address = address.trim_matches('/');
    let mut found = vec![];
    for t in &f.task_views {
        for w in &t.workspaces {
            let Some(a) = &w.agent else { continue };
            let hit = w.address == address
                || a.address == address
                || t.name == address
                || t.old_names.iter().any(|o| o == address);
            if hit {
                found.push(Target {
                    address: w.address.clone(),
                    harness: a.harness.clone(),
                    run: a.run.clone(),
                });
            }
        }
    }
    if found.len() == 1 {
        found.pop()
    } else {
        found.into_iter().find(|x| x.address == address)
    }
}

fn not_found(address: &str) -> Problem {
    Problem::new(
        StatusCode::NOT_FOUND,
        "not found",
        format!("no agent at `{address}` (a task with several agents needs task/workspace)"),
    )
}

fn unsupported(harness: &str) -> Problem {
    Problem::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "not supported",
        format!("{harness} has no chat in fleet yet; open its harness"),
    )
}

fn stopped(t: &Target) -> Conversation {
    Conversation {
        address: t.address.clone(),
        harness: t.harness.clone(),
        status: ChatStatus::Stopped,
        ..Default::default()
    }
}

/// A conversation now, without subscribing.
pub async fn load(f: &Fleet, address: &str) -> Result<Conversation, Problem> {
    let t = target(f, address).ok_or_else(|| not_found(address))?;
    let a = chat::adapter_for(&t.harness).ok_or_else(|| unsupported(&t.harness))?;
    let Some(run) = &t.run else {
        return Ok(stopped(&t));
    };
    let mut c = a
        .load(run)
        .await
        .map_err(|e| Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "chat", format!("{e:#}")))?;
    c.address = t.address.clone();
    Ok(c)
}

/// The live run and adapter for an action, or the problem to answer.
fn act(f: &Fleet, address: &str) -> Result<(AgentRow, Box<dyn ChatAdapter>), Problem> {
    let t = target(f, address).ok_or_else(|| not_found(address))?;
    let a = chat::adapter_for(&t.harness).ok_or_else(|| unsupported(&t.harness))?;
    let run = t.run.ok_or_else(|| {
        Problem::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "stopped",
            format!("{} is stopped; restart it first", t.address),
        )
    })?;
    Ok((run, a))
}

fn refused(e: anyhow::Error) -> Problem {
    Problem::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "refused",
        format!("{e:#}"),
    )
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PermissionAnswer {
    /// One of the permission item's option ids.
    pub option: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct QuestionAnswer {
    /// Per question, in order, the chosen labels (a free answer is a label too).
    pub answers: Vec<Vec<String>>,
}

pub async fn interrupt(f: &Fleet, address: &str) -> Result<(), Problem> {
    let (run, a) = act(f, address)?;
    if !a.capabilities(&run).interrupt {
        return Err(unsupported_action(a.name(), "interrupt"));
    }
    a.interrupt(&run).await.map_err(refused)
}

pub async fn answer_permission(
    f: &Fleet,
    address: &str,
    id: &str,
    ans: &PermissionAnswer,
) -> Result<(), Problem> {
    let (run, a) = act(f, address)?;
    if !a.capabilities(&run).permissions {
        return Err(unsupported_action(a.name(), "answer permissions"));
    }
    a.answer_permission(&run, id, &ans.option)
        .await
        .map_err(refused)
}

pub async fn answer_question(
    f: &Fleet,
    address: &str,
    id: &str,
    ans: QuestionAnswer,
) -> Result<(), Problem> {
    let (run, a) = act(f, address)?;
    if !a.capabilities(&run).questions {
        return Err(unsupported_action(a.name(), "answer questions"));
    }
    a.answer_question(&run, id, ans.answers)
        .await
        .map_err(refused)
}

pub async fn release(f: &Fleet, address: &str) -> Result<(), Problem> {
    let (run, a) = act(f, address)?;
    a.release(&run).await.map_err(refused)
}

fn unsupported_action(harness: &str, what: &str) -> Problem {
    Problem::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "not supported",
        format!("{harness} cannot {what} from the chat here; open its harness"),
    )
}

// ───────────────────────── hubs ─────────────────────────

struct Hub {
    conv: Mutex<Conversation>,
    tx: broadcast::Sender<ChatUpdate>,
}

/// Every live hub, by address.
#[derive(Default)]
pub struct Hubs {
    map: Mutex<HashMap<String, Arc<Hub>>>,
}

fn latest(st: &State) -> Option<Arc<Fleet>> {
    st.latest.borrow().clone()
}

/// What a hub follows: the agent's process and its session. A new session in the same
/// process (`/new` in opencode, `/clear` in Claude) is a new conversation.
type RunKey = Option<(u32, Option<String>)>;

fn run_key(st: &State, address: &str) -> RunKey {
    latest(st)
        .and_then(|f| target(&f, address))
        .and_then(|t| t.run.map(|r| (r.pid, r.session_id)))
}

/// The agent process of `address` now, if it runs.
fn run_pid(st: &State, address: &str) -> Option<u32> {
    run_key(st, address).map(|(pid, _)| pid)
}

fn notice(id: &str, text: String) -> chat::ChatItem {
    chat::ChatItem {
        id: id.into(),
        at: None,
        kind: chat::ChatKind::Notice { text },
    }
}

/// How long to wait before following again after `fails` watches in a row ended quickly.
fn backoff(fails: u32) -> Duration {
    Duration::from_millis(500)
        .saturating_mul(1 << fails.min(6))
        .min(Duration::from_secs(30))
}

/// Run a hub until it has had no subscriber for 30 s.
async fn run_hub(st: Arc<State>, address: String, hub: Arc<Hub>) {
    let mut idle_since: Option<tokio::time::Instant> = None;
    // Watches in a row that ended within 5 s, and why the last one ended.
    let mut fails = 0u32;
    let mut watch_err: Option<String> = None;
    loop {
        if hub.tx.receiver_count() == 0 {
            let since = *idle_since.get_or_insert_with(tokio::time::Instant::now);
            if since.elapsed() > Duration::from_secs(30) {
                break;
            }
        } else {
            idle_since = None;
        }
        let Some(f) = latest(&st) else {
            tokio::time::sleep(Duration::from_millis(500)).await;
            continue;
        };
        let Some(t) = target(&f, &address) else {
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        };
        let (Some(run), Some(adapter)) = (t.run.clone(), chat::adapter_for(&t.harness)) else {
            publish_reset(&hub, stopped(&t));
            wait_for_change(&st, &address, None).await;
            continue;
        };
        let key: RunKey = Some((run.pid, run.session_id.clone()));
        match adapter.load(&run).await {
            Ok(mut c) => {
                c.address = t.address.clone();
                // Live updates keep failing: say so instead of looking current.
                if let Some(e) = &watch_err {
                    c.items.push(notice(
                        "watch-error",
                        format!("Live updates stopped ({e}); retrying."),
                    ));
                }
                publish_reset(&hub, c);
            }
            Err(e) => {
                let mut c = stopped(&t);
                c.status = ChatStatus::Idle;
                c.items.push(notice("error", format!("{e:#}")));
                publish_reset(&hub, c);
                wait_for_change(&st, &address, key).await;
                continue;
            }
        }
        let (utx, mut urx) = mpsc::channel::<ChatUpdate>(256);
        // Tells the harness whether anyone watches (Claude holds prompts only then).
        let mark = chat::adapter_for(&t.harness);
        let w = {
            let run = run.clone();
            tokio::spawn(async move { adapter.watch(&run, utx).await })
        };
        let began = tokio::time::Instant::now();
        // Forward updates until the watch ends, the run or its session changes, or nobody
        // listens for 30 s.
        let mut ended = false;
        let mut check = tokio::time::interval(Duration::from_secs(2));
        loop {
            tokio::select! {
                u = urx.recv() => match u {
                    Some(u) => {
                        hub.conv.lock().expect("hub").apply(&u);
                        let _ = hub.tx.send(u);
                    }
                    None => {
                        ended = true;
                        break;
                    }
                },
                _ = check.tick() => {
                    if run_key(&st, &address) != key {
                        break;
                    }
                    let watched = hub.tx.receiver_count() > 0;
                    if let Some(m) = &mark {
                        m.watching(&run, watched);
                    }
                    if !watched {
                        let since = *idle_since.get_or_insert_with(tokio::time::Instant::now);
                        if since.elapsed() > Duration::from_secs(30) {
                            break;
                        }
                    } else {
                        idle_since = None;
                    }
                }
            }
        }
        // A restart with the chat still open (the watch ended, or the session changed in the
        // same process) keeps the mark, kept fresh below while waiting: a prompt held for
        // the chat must not go back to the harness's dialog just because the hub restarts.
        // It goes when nobody watches, or the process is gone.
        let still_watched = hub.tx.receiver_count() > 0 && run_pid(&st, &address) == Some(run.pid);
        if let Some(m) = &mark {
            m.watching(&run, still_watched);
        }
        let mut wait = Duration::from_millis(500);
        if ended {
            // The watch ended by itself: keep its error, and back off when it keeps ending
            // at once (opencode before its first session, a harness that went away).
            let err = match w.await {
                Ok(Ok(())) => None,
                Ok(Err(e)) => Some(format!("{e:#}")),
                Err(e) => Some(e.to_string()),
            };
            if began.elapsed() < Duration::from_secs(5) {
                fails += 1;
                wait = backoff(fails);
            } else {
                fails = 0;
            }
            if let Some(e) = &err {
                tracing::debug!(address, error = %e, "chat watch ended");
            }
            watch_err = err;
        } else {
            w.abort();
            fails = 0;
            watch_err = None;
        }
        // Sleep, but wake early when the run or session changes.
        let until = tokio::time::Instant::now() + wait;
        while tokio::time::Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(500).min(wait)).await;
            if run_key(&st, &address) != key {
                break;
            }
            if let Some(m) = &mark {
                m.watching(&run, still_watched && hub.tx.receiver_count() > 0);
            }
        }
        if let Some(m) = &mark {
            if run_pid(&st, &address) != Some(run.pid) || hub.tx.receiver_count() == 0 {
                m.watching(&run, false);
            }
        }
    }
    st.chats.map.lock().expect("hubs").remove(&address);
}

fn publish_reset(hub: &Hub, c: Conversation) {
    *hub.conv.lock().expect("hub") = c.clone();
    let _ = hub.tx.send(ChatUpdate::Reset { conversation: c });
}

/// Wait until the agent's run or session differs from `key` (or 60 s).
async fn wait_for_change(st: &State, address: &str, key: RunKey) {
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_secs(2)).await;
        if run_key(st, address) != key {
            return;
        }
    }
}

/// `GET …/chat/events`: subscribe (starting the hub when none runs).
pub async fn events(st: Arc<State>, address: String) -> Response {
    let Some(f) = latest(&st) else {
        return Problem::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "no snapshot yet",
            "the server has not finished its first snapshot",
        )
        .into_response();
    };
    let Some(t) = target(&f, &address) else {
        return not_found(&address).into_response();
    };
    if chat::adapter_for(&t.harness).is_none() {
        return unsupported(&t.harness).into_response();
    }
    let address = t.address;
    let hub = {
        let mut m = st.chats.map.lock().expect("hubs");
        if let Some(h) = m.get(&address) {
            h.clone()
        } else {
            let h = Arc::new(Hub {
                conv: Mutex::new(Conversation::default()),
                tx: broadcast::channel(1024).0,
            });
            m.insert(address.clone(), h.clone());
            tokio::spawn(run_hub(st.clone(), address.clone(), h.clone()));
            h
        }
    };
    let rx = hub.tx.subscribe();
    let first = hub.conv.lock().expect("hub").clone();
    let have_first = !first.address.is_empty();
    let head = futures::stream::iter(have_first.then_some(ChatUpdate::Reset {
        conversation: first,
    }));
    use tokio_stream::StreamExt;
    // A client too slow for the stream missed updates: it gets the whole conversation again
    // instead of keeping a wrong copy.
    let hub2 = hub.clone();
    let rest = tokio_stream::wrappers::BroadcastStream::new(rx).map(move |r| match r {
        Ok(u) => u,
        Err(_lagged) => ChatUpdate::Reset {
            conversation: hub2.conv.lock().expect("hub").clone(),
        },
    });
    let stream = head.chain(rest).map(|u| {
        Ok::<_, std::convert::Infallible>(
            SseEvent::default()
                .event("chat")
                .data(serde_json::to_string(&u).unwrap_or_default()),
        )
    });
    Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(15))
                .text("ping"),
        )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AgentView, TaskView, WorkspaceView};

    fn fleet() -> Fleet {
        let ws = |name: &str| -> WorkspaceView {
            serde_json::from_value(serde_json::json!({
                "id": format!("w_{name}"), "task_id": "t_1", "name": name,
                "address": format!("fix-a/{name}"), "machine": "laptop", "machine_id": "laptop",
                "machine_name": "laptop", "remote": false, "path": "/w", "local_branch": null,
                "worktree": null, "terminals": [], "pending": [], "host": "h", "layout": "windows",
                "agent": {"id": format!("a_{name}"), "name": name, "address": format!("fix-a/{name}"),
                  "harness": name, "profile": name, "model": null, "mode": null,
                  "conversation_id": null, "activity": "idle", "stopped": "stopped",
                  "paused": false, "untracked": false, "run": null}
            }))
            .unwrap()
        };
        let _: Option<AgentView> = None;
        let t: TaskView = serde_json::from_value(serde_json::json!({
            "id": "t_1", "name": "fix-a", "old_names": ["wip-x"], "project": "p", "kind": "start",
            "branch": null, "base": null, "title": null, "prompt": null, "context": null,
            "preset": null, "machine": null, "review": null, "state": "idle", "untracked": false,
            "created_at": null, "last_activity": null, "workspaces": []
        }))
        .unwrap();
        let mut one = t.clone();
        one.workspaces = vec![ws("opencode")];
        let mut two = t;
        two.name = "fix-b".into();
        two.old_names = vec![];
        two.workspaces = vec![ws("opencode"), ws("claude")];
        for w in &mut two.workspaces {
            w.address = w.address.replace("fix-a", "fix-b");
        }
        Fleet {
            task_views: vec![one, two],
            ..Default::default()
        }
    }

    #[test]
    fn backoff_grows_to_thirty_seconds() {
        assert_eq!(backoff(1), Duration::from_secs(1));
        assert_eq!(backoff(3), Duration::from_secs(4));
        assert_eq!(backoff(6), Duration::from_secs(30));
        assert_eq!(backoff(40), Duration::from_secs(30));
    }

    #[test]
    fn finds_the_agent_by_address() {
        let f = fleet();
        assert_eq!(target(&f, "fix-a").unwrap().address, "fix-a/opencode");
        assert_eq!(target(&f, "wip-x").unwrap().address, "fix-a/opencode");
        assert_eq!(target(&f, "fix-b/claude").unwrap().harness, "claude");
        assert!(target(&f, "fix-b").is_none(), "two agents: ambiguous");
        assert!(target(&f, "nope").is_none());
    }

    #[tokio::test]
    async fn stopped_agents_load_as_stopped() {
        let f = fleet();
        let c = load(&f, "fix-a").await.unwrap();
        assert_eq!(c.status, ChatStatus::Stopped);
        let e = interrupt(&f, "fix-a").await.unwrap_err();
        assert_eq!(e.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            load(&f, "nope").await.unwrap_err().status,
            StatusCode::NOT_FOUND
        );
    }
}
