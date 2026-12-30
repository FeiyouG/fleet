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
use crate::cmd::remote_task;
use crate::config::Config;
use crate::model::{AgentRow, ApiProxy, Fleet};
use anyhow::{bail, Context, Result};
use axum::http::StatusCode;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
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

// ───────────────────────── cloud machines ─────────────────────────

/// Private links to harness ports on cloud machines, by (machine, port). Making one rotates
/// its token, so it is made once and kept until a request through it fails.
fn proxies() -> &'static Mutex<HashMap<(String, u16), ApiProxy>> {
    static P: OnceLock<Mutex<HashMap<(String, u16), ApiProxy>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

fn proxy_key(run: &AgentRow) -> Option<(String, u16)> {
    Some((run.machine.clone()?, run.port?))
}

/// One lock per (machine, port), held while its link is made: requests opening the chat at
/// once wait for the one making it and reuse its link instead of each rotating the token.
fn making(key: &(String, u16)) -> Arc<tokio::sync::Mutex<()>> {
    static M: OnceLock<Mutex<HashMap<(String, u16), Arc<tokio::sync::Mutex<()>>>>> =
        OnceLock::new();
    M.get_or_init(Default::default)
        .lock()
        .expect("making")
        .entry(key.clone())
        .or_default()
        .clone()
}

/// Drop the link a failed request used: the next attempt makes a new one. Only that link:
/// a newer one another request already made stays.
fn forget(run: &AgentRow) {
    let (Some(k), Some(used)) = (proxy_key(run), &run.api) else {
        return;
    };
    let mut p = proxies().lock().expect("proxies");
    if p.get(&k) == Some(used) {
        p.remove(&k);
    }
}

/// The kept link to `key`, or a new one made (and kept) while no other request makes it.
async fn link(cfg: Option<&Config>, address: &str, key: &(String, u16)) -> Result<ApiProxy> {
    let cached = || proxies().lock().expect("proxies").get(key).cloned();
    if let Some(p) = cached() {
        return Ok(p);
    }
    let lock = making(key);
    let _making = lock.lock().await;
    // Made by the request this one waited for.
    if let Some(p) = cached() {
        return Ok(p);
    }
    let cfg = cfg.context("no config to reach cloud machines with")?;
    let task = remote_task::find(address)?
        .with_context(|| format!("{address} is not an open workspace on a cloud machine"))?;
    let r = remote_task::reach(cfg, task)?;
    r.adapter.resume(&r.task.machine_id).await.ok();
    let link = r.adapter.port_url(&r.task.machine_id, key.1).await?;
    let p = ApiProxy::from_link(&link)
        .with_context(|| format!("{}: the link to port {} has no token", key.0, key.1))?;
    proxies()
        .lock()
        .expect("proxies")
        .insert(key.clone(), p.clone());
    Ok(p)
}

/// The run made reachable for the chat. An agent here is used as it is. An opencode on a
/// cloud machine listens on the machine's loopback: it gets the provider's private link to
/// its port (waking the machine, as attaching does) and, since its published state carries
/// none, the session its TUI shows.
pub async fn reach(cfg: Option<&Config>, address: &str, mut run: AgentRow) -> Result<AgentRow> {
    let Some(key) = proxy_key(&run) else {
        return Ok(run);
    };
    if run.adapter != "opencode" {
        bail!(
            "the chat of {} on a cloud machine is not available yet; open its harness",
            run.adapter
        );
    }
    run.api = Some(link(cfg, address, &key).await?);
    if run.session_id.is_none() {
        match crate::agents::opencode::chat::current_session(&run).await {
            Ok(s) => run.session_id = s,
            Err(e) => {
                forget(&run);
                return Err(e);
            }
        }
    }
    Ok(run)
}

/// A conversation now, without subscribing.
pub async fn load(cfg: Option<&Config>, f: &Fleet, address: &str) -> Result<Conversation, Problem> {
    let t = target(f, address).ok_or_else(|| not_found(address))?;
    let a = chat::adapter_for(&t.harness).ok_or_else(|| unsupported(&t.harness))?;
    let Some(run) = t.run.clone() else {
        return Ok(stopped(&t));
    };
    let chat_err =
        |e: anyhow::Error| Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "chat", format!("{e:#}"));
    let run = reach(cfg, &t.address, run).await.map_err(chat_err)?;
    let mut c = a.load(&run).await.map_err(|e| {
        forget(&run);
        chat_err(e)
    })?;
    c.address = t.address.clone();
    Ok(c)
}

/// The live run and adapter for an action, or the problem to answer.
async fn act(
    cfg: Option<&Config>,
    f: &Fleet,
    address: &str,
) -> Result<(AgentRow, Box<dyn ChatAdapter>), Problem> {
    let t = target(f, address).ok_or_else(|| not_found(address))?;
    let a = chat::adapter_for(&t.harness).ok_or_else(|| unsupported(&t.harness))?;
    let run = t.run.ok_or_else(|| {
        Problem::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "stopped",
            format!("{} is stopped; restart it first", t.address),
        )
    })?;
    let run = reach(cfg, &t.address, run).await.map_err(refused)?;
    Ok((run, a))
}

/// A failed action through a cloud link drops the link (its token may have been rotated).
fn failed(run: &AgentRow) -> impl FnOnce(anyhow::Error) -> Problem + '_ {
    move |e| {
        forget(run);
        refused(e)
    }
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

pub async fn interrupt(cfg: Option<&Config>, f: &Fleet, address: &str) -> Result<(), Problem> {
    let (run, a) = act(cfg, f, address).await?;
    if !a.capabilities(&run).interrupt {
        return Err(unsupported_action(a.name(), "interrupt"));
    }
    a.interrupt(&run).await.map_err(failed(&run))
}

pub async fn answer_permission(
    cfg: Option<&Config>,
    f: &Fleet,
    address: &str,
    id: &str,
    ans: &PermissionAnswer,
) -> Result<(), Problem> {
    let (run, a) = act(cfg, f, address).await?;
    if !a.capabilities(&run).permissions {
        return Err(unsupported_action(a.name(), "answer permissions"));
    }
    a.answer_permission(&run, id, &ans.option)
        .await
        .map_err(failed(&run))
}

pub async fn answer_question(
    cfg: Option<&Config>,
    f: &Fleet,
    address: &str,
    id: &str,
    ans: QuestionAnswer,
) -> Result<(), Problem> {
    let (run, a) = act(cfg, f, address).await?;
    if !a.capabilities(&run).questions {
        return Err(unsupported_action(a.name(), "answer questions"));
    }
    a.answer_question(&run, id, ans.answers)
        .await
        .map_err(failed(&run))
}

pub async fn release(cfg: Option<&Config>, f: &Fleet, address: &str) -> Result<(), Problem> {
    // Opening the harness releases held prompts. Nothing is held on a cloud machine (only
    // opencode's chat is served there, and it holds none): don't wake the machine or make
    // its link for nothing.
    if target(f, address)
        .and_then(|t| t.run)
        .is_some_and(|r| r.machine.is_some())
    {
        return Ok(());
    }
    let (run, a) = act(cfg, f, address).await?;
    a.release(&run).await.map_err(failed(&run))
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
        // What the hub follows is the run as the snapshot shows it (a cloud run gets its link
        // and session below, which the snapshot never has).
        let key: RunKey = Some((run.pid, run.session_id.clone()));
        let cfg = st.engine().config.clone();
        let loaded = match reach(Some(&cfg), &t.address, run).await {
            Ok(run) => match adapter.load(&run).await {
                Ok(c) => Ok((run, c)),
                Err(e) => {
                    forget(&run);
                    Err(e)
                }
            },
            Err(e) => Err(e),
        };
        let run = match loaded {
            Ok((run, mut c)) => {
                c.address = t.address.clone();
                // Live updates keep failing: say so instead of looking current.
                if let Some(e) = &watch_err {
                    c.items.push(notice(
                        "watch-error",
                        format!("Live updates stopped ({e}); retrying."),
                    ));
                }
                publish_reset(&hub, c);
                run
            }
            Err(e) => {
                let mut c = stopped(&t);
                c.status = ChatStatus::Idle;
                c.items.push(notice("error", format!("{e:#}")));
                publish_reset(&hub, c);
                wait_for_change(&st, &address, key).await;
                continue;
            }
        };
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
        let c = load(None, &f, "fix-a").await.unwrap();
        assert_eq!(c.status, ChatStatus::Stopped);
        let e = interrupt(None, &f, "fix-a").await.unwrap_err();
        assert_eq!(e.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            load(None, &f, "nope").await.unwrap_err().status,
            StatusCode::NOT_FOUND
        );
    }

    fn cloud_run(adapter: &str) -> AgentRow {
        serde_json::from_value(serde_json::json!({
            "machine": "ibx-1", "adapter": adapter, "pid": 1, "cwd": "/w", "session_id": "s",
            "title": null, "mode": null, "activity": "idle", "running_tool": null,
            "plan_url": null, "plan_title": null, "port": 4096, "last_activity": null
        }))
        .unwrap()
    }

    /// Read-only check against a live agent on a cloud machine:
    /// `FLEET_LIVE_CLOUD_CHAT=<task/workspace> cargo test -p fleet-core live_cloud_chat -- --ignored --nocapture`
    /// (makes or rotates the private link to its port, as opening its plan does).
    #[tokio::test]
    #[ignore]
    async fn live_cloud_chat() {
        let Ok(addr) = std::env::var("FLEET_LIVE_CLOUD_CHAT") else {
            return;
        };
        let cfg = Config::load().unwrap();
        let t = remote_task::find(&addr)
            .unwrap()
            .expect("an open cloud workspace");
        let mut run = cloud_run(&t.agent);
        run.machine = Some(t.machine_id.clone());
        run.port = t.port;
        run.session_id = None;
        run.cwd = t.path.clone();
        let run = reach(Some(&cfg), &addr, run).await.unwrap();
        println!("session {:?}", run.session_id);
        let a = chat::adapter_for(&t.agent).unwrap();
        let c = a.load(&run).await.unwrap();
        println!("{} items, status {:?}", c.items.len(), c.status);
        assert!(!c.items.is_empty());
        let (tx, mut rx) = mpsc::channel(64);
        let w = tokio::spawn(async move { a.watch(&run, tx).await });
        let first = tokio::time::timeout(Duration::from_secs(20), rx.recv()).await;
        println!("first live update: {first:?}");
        if w.is_finished() {
            panic!("the watch ended: {:?}", w.await);
        }
        w.abort();
    }

    #[tokio::test]
    async fn requests_at_once_share_one_new_link() {
        let key = ("ibx-once".to_string(), 4096);
        let p = ApiProxy {
            base: "https://4096-once.instabox.tech".into(),
            token: "ibp_once".into(),
        };
        // One request is making the link...
        let lock = making(&key);
        let held = lock.lock().await;
        let k = key.clone();
        let waiting = tokio::spawn(async move { link(None, "a/b", &k).await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!waiting.is_finished(), "a second request waits for it");
        proxies().lock().unwrap().insert(key.clone(), p.clone());
        drop(held);
        // ...and the waiting one uses it instead of making (rotating) another: with no
        // config here, making one would fail.
        assert_eq!(waiting.await.unwrap().unwrap(), p);
        // A failure through an older link keeps the newer one.
        let mut old = cloud_run("opencode");
        old.machine = Some(key.0.clone());
        old.api = Some(ApiProxy {
            base: p.base.clone(),
            token: "ibp_rotated_away".into(),
        });
        forget(&old);
        assert_eq!(proxies().lock().unwrap().get(&key), Some(&p));
        old.api = Some(p);
        forget(&old);
        assert_eq!(proxies().lock().unwrap().get(&key), None);
    }

    #[tokio::test]
    async fn opening_the_harness_leaves_a_cloud_machine_alone() {
        let mut f = fleet();
        let mut run = cloud_run("opencode");
        run.machine = Some("ibx-harness".into());
        f.task_views[0].workspaces[0].agent.as_mut().unwrap().run = Some(run);
        // No config and no link: reaching the machine would fail, so this did not.
        release(None, &f, "fix-a").await.unwrap();
        assert!(proxies()
            .lock()
            .unwrap()
            .keys()
            .all(|(m, _)| m != "ibx-harness"));
    }

    #[tokio::test]
    async fn cloud_runs_use_a_kept_link() {
        // A local run is used as it is.
        let mut here = cloud_run("opencode");
        here.machine = None;
        assert_eq!(reach(None, "a/b", here.clone()).await.unwrap(), here);
        // Only opencode's chat goes through a link.
        let e = reach(None, "a/b", cloud_run("claude")).await.unwrap_err();
        assert!(e.to_string().contains("not available yet"), "{e}");
        // A kept link is reused without asking the provider (no config here).
        let p = ApiProxy {
            base: "https://4096-x.instabox.tech".into(),
            token: "ibp_t".into(),
        };
        proxies()
            .lock()
            .unwrap()
            .insert(("ibx-1".into(), 4096), p.clone());
        let run = reach(None, "a/b", cloud_run("opencode")).await.unwrap();
        assert_eq!(run.api, Some(p));
        forget(&run);
        let e = reach(None, "a/b", cloud_run("opencode")).await.unwrap_err();
        assert!(e.to_string().contains("no config"), "{e}");
    }
}
