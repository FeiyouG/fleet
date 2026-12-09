//! Finding the fleet server and reading from it. The window never talks HTTP itself: the
//! shell holds the token, fetches lists with their ETags, and turns `/v1/events` into window
//! events (`fleet://changed`, `fleet://link`). Same discovery as the TUI (`server.json`,
//! `server.token`); the version must match, like an explicit `--server`.

use anyhow::{anyhow, bail, Context, Result};
use fleet_core::server::{self, client, discovery, Event, Health};
use futures::StreamExt;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Mutex;

#[derive(Default)]
pub struct Link {
    conn: Mutex<Option<Conn>>,
    events_running: AtomicBool,
    /// Open chat subscriptions by the window's id for them.
    chats:
        std::sync::Mutex<std::collections::HashMap<String, tauri::async_runtime::JoinHandle<()>>>,
}

#[derive(Clone)]
struct Conn {
    url: String,
    token: String,
    http: reqwest::Client,
}

#[derive(Serialize)]
pub struct ConnectInfo {
    pub url: String,
    pub server_version: String,
    pub app_version: String,
    /// True when this call started the server.
    pub started: bool,
    pub config_path: Option<PathBuf>,
    pub config_error: Option<String>,
}

#[derive(Serialize)]
pub struct ListBody {
    /// 200 with a body, or 304 (the copy with the sent ETag is current).
    pub status: u16,
    pub etag: String,
    pub body: String,
}

/// macOS starts apps from Finder with a bare PATH (`/usr/bin:/bin:…`), so `fleet`, `tmux`,
/// `git`, `gh` and `glab` would not be found. Take the PATH a login shell has.
pub fn fix_path() {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let out = std::process::Command::new(&shell)
        .args(["-ilc", "printf '__FLEET_PATH__%s' \"$PATH\""])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    if let Ok(o) = out {
        let s = String::from_utf8_lossy(&o.stdout);
        if let Some(p) = s.rsplit("__FLEET_PATH__").next() {
            let p = p.trim();
            if !p.is_empty() {
                // What the app was started with comes first (a terminal's PATH, a test's stubs).
                let mine = std::env::var("PATH").unwrap_or_default();
                std::env::set_var("PATH", format!("{mine}:{p}"));
            }
        }
    }
    // A window started from a terminal inside tmux must still attach as its own client.
    std::env::remove_var("TMUX");
    std::env::remove_var("TMUX_PANE");
}

/// The `fleet` binary: `$FLEET_BIN`, else the first `fleet` on PATH.
pub fn fleet_bin() -> Result<PathBuf> {
    if let Ok(p) = std::env::var("FLEET_BIN") {
        return Ok(p.into());
    }
    let path = std::env::var("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|d| d.join("fleet"))
        .find(|p| p.is_file())
        .ok_or_else(|| anyhow!("no `fleet` on PATH; install fleet or set FLEET_BIN"))
}

async fn run_fleet(args: &[&str]) -> Result<()> {
    let st = tokio::process::Command::new(fleet_bin()?)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .with_context(|| format!("fleet {}", args.join(" ")))?;
    if !st.status.success() {
        bail!(
            "fleet {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&st.stderr).trim()
        );
    }
    Ok(())
}

async fn health(http: &reqwest::Client, url: &str, token: &str) -> Result<Health> {
    let r = http
        .get(format!("{url}/v1/health"))
        .bearer_auth(token)
        .timeout(Duration::from_secs(3))
        .send()
        .await?;
    if r.status() == reqwest::StatusCode::UNAUTHORIZED {
        bail!(
            "the fleet server rejected the token in {}",
            discovery::token_path().display()
        );
    }
    Ok(r.error_for_status()?.json().await?)
}

/// The running server, or `None` when nothing answers.
async fn find(http: &reqwest::Client) -> Option<(String, String, Result<Health>)> {
    let (url, _) = client::resolve_url(None)?;
    let token = discovery::client_token()?;
    let h = health(http, &url, &token).await;
    if let Err(e) = &h {
        if e.is::<reqwest::Error>() {
            return None; // stale server.json
        }
    }
    Some((url, token, h))
}

#[tauri::command]
pub async fn connect(app: AppHandle, link: State<'_, Link>) -> Result<ConnectInfo, String> {
    connect_inner(app, &link)
        .await
        .map_err(|e| format!("{e:#}"))
}

async fn connect_inner(app: AppHandle, link: &Link) -> Result<ConnectInfo> {
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(800))
        .build()?;
    let mut started = false;
    let mut found = find(&http).await;
    if found.is_none() {
        // A persistent server, like `fleet server start`: it outlives the window.
        run_fleet(&["server", "start"]).await?;
        started = true;
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            found = find(&http).await;
            if found.is_some() {
                break;
            }
        }
    }
    let (url, token, h) =
        found.context("the fleet server did not start; see `fleet server status`")?;
    let h = h?;
    if h.version != server::VERSION {
        bail!(
            "The fleet server runs version {}, this app is {}. Restart the server.",
            h.version,
            server::VERSION
        );
    }
    *link.conn.lock().await = Some(Conn {
        url: url.clone(),
        token,
        http,
    });
    if !link.events_running.swap(true, Ordering::SeqCst) {
        tauri::async_runtime::spawn(follow(app));
    }
    Ok(ConnectInfo {
        url,
        server_version: h.version,
        app_version: server::VERSION.into(),
        started,
        config_path: h.config_path,
        config_error: h.config_error,
    })
}

/// Follow `/v1/events` for as long as the app runs: `fleet://changed` per tick with the lists
/// that changed, `fleet://link` when the link drops or comes back. Holding the stream open
/// makes the server tick at the attached rate, as for the TUI.
async fn follow(app: AppHandle) {
    loop {
        if let Some((u, _)) = client::resolve_url(None) {
            match client::probe(Some(&u)).await {
                client::Probe::Ok(c) => {
                    if let Ok(mut ev) = c.events().await {
                        let _ = app.emit("fleet://link", "attached");
                        // A reconnect may have missed ticks: ask for everything once.
                        let _ = app.emit("fleet://changed", fleet_core::lists::RESOURCES.to_vec());
                        while let Some(Event::Changed { resources, .. }) = ev.next().await {
                            let _ = app.emit("fleet://changed", resources);
                        }
                    }
                }
                client::Probe::VersionMismatch { server, .. } => {
                    let _ = app.emit("fleet://link", format!("mismatch:{server}"));
                }
                _ => {}
            }
        }
        let _ = app.emit("fleet://link", "reconnecting");
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// The server to talk to. Its address and token are read again each time (a small local
/// file): after `fleet server restart` the next request goes to the new server.
async fn conn(link: &Link) -> Result<Conn, String> {
    let mut g = link.conn.lock().await;
    let c = g
        .as_mut()
        .ok_or_else(|| "not connected to a fleet server".to_string())?;
    if let (Some((url, _)), Some(token)) = (client::resolve_url(None), discovery::client_token()) {
        c.url = url;
        c.token = token;
    }
    Ok(c.clone())
}

/// `GET /v1/<name>` with the ETag of the copy the window has.
#[tauri::command]
pub async fn fetch_list(
    link: State<'_, Link>,
    name: String,
    etag: Option<String>,
) -> Result<ListBody, String> {
    let c = conn(&link).await?;
    let mut req = c
        .http
        .get(format!("{}/v1/{name}", c.url))
        .bearer_auth(&c.token)
        .timeout(Duration::from_secs(70));
    if let Some(e) = &etag {
        req = req.header(reqwest::header::IF_NONE_MATCH, e);
    }
    let r = req
        .send()
        .await
        .map_err(|e| format!("GET /v1/{name}: {e}"))?;
    let status = r.status().as_u16();
    let etag = r
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    if status == 304 {
        return Ok(ListBody {
            status,
            etag,
            body: String::new(),
        });
    }
    let body = r.text().await.map_err(|e| e.to_string())?;
    if !(200..300).contains(&status) {
        return Err(format!("GET /v1/{name}: {status} {body}"));
    }
    Ok(ListBody { status, etag, body })
}

/// `GET /v1/reviews/{key}`: one MR/PR in detail (JSON text).
#[tauri::command]
pub async fn fetch_review(link: State<'_, Link>, key: String) -> Result<String, String> {
    let c = conn(&link).await?;
    let enc = key
        .replace('%', "%25")
        .replace('/', "%2F")
        .replace('#', "%23");
    let r = c
        .http
        .get(format!("{}/v1/reviews/{enc}", c.url))
        .bearer_auth(&c.token)
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let ok = r.status().is_success();
    let body = r.text().await.map_err(|e| e.to_string())?;
    if !ok {
        let msg = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(String::from))
            .unwrap_or(body);
        return Err(msg);
    }
    Ok(body)
}

/// Follow an agent's chat (`GET /v1/addresses/{address}/chat/events`) and forward each update
/// to the window as `fleet://chat` `{id, update}` (`{id, error}` when the stream fails). The
/// stream reconnects until `chat_unsubscribe(id)`; the server sends the whole conversation
/// first on each connection.
#[tauri::command]
pub async fn chat_subscribe(
    app: AppHandle,
    link: State<'_, Link>,
    address: String,
    id: String,
) -> Result<(), String> {
    conn(&link).await?;
    let path: String = address
        .split('/')
        .map(|s| {
            s.replace('%', "%25")
                .replace('#', "%23")
                .replace('?', "%3F")
        })
        .collect::<Vec<_>>()
        .join("/");
    let wid = id.clone();
    let app2 = app.clone();
    let h = tauri::async_runtime::spawn(async move {
        loop {
            // Resolved on every (re)connect: a restarted server has a new port and token.
            let Ok(c) = conn(&app2.state::<Link>()).await else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            };
            let url = format!("{}/v1/addresses/{path}/chat/events", c.url);
            let r = c.http.get(&url).bearer_auth(&c.token).send().await;
            match r {
                Ok(r) if r.status().is_success() => {
                    let mut body = r.bytes_stream();
                    let mut buf = String::new();
                    let mut rest = vec![];
                    while let Some(Ok(b)) = body.next().await {
                        fleet_core::agents::opencode::chat::push_utf8(&mut rest, &mut buf, &b);
                        for data in fleet_core::agents::opencode::chat::sse_take(&mut buf) {
                            if let Ok(update) = serde_json::from_str::<serde_json::Value>(&data) {
                                let _ = app.emit(
                                    "fleet://chat",
                                    serde_json::json!({ "id": wid, "update": update }),
                                );
                            }
                        }
                    }
                }
                Ok(r) => {
                    let body = r.text().await.unwrap_or_default();
                    let msg = serde_json::from_str::<serde_json::Value>(&body)
                        .ok()
                        .and_then(|v| v.get("detail").and_then(|d| d.as_str()).map(String::from))
                        .unwrap_or(body);
                    let _ = app.emit(
                        "fleet://chat",
                        serde_json::json!({ "id": wid, "error": msg }),
                    );
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
                Err(e) => {
                    let _ = app.emit(
                        "fleet://chat",
                        serde_json::json!({ "id": wid, "error": e.to_string() }),
                    );
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
    if let Some(old) = link.chats.lock().expect("chats").insert(id, h) {
        old.abort();
    }
    Ok(())
}

#[tauri::command]
pub fn chat_unsubscribe(link: State<'_, Link>, id: String) {
    if let Some(h) = link.chats.lock().expect("chats").remove(&id) {
        h.abort();
    }
}

/// What a server request answered: the status and the body as text.
#[derive(serde::Serialize)]
pub struct Answer {
    pub status: u16,
    pub body: String,
}

/// Any request to the server's API (the write routes): the window builds the path and body
/// from the generated contract; this only adds the token. Errors from the server come back
/// as an answer (a problem document), not as an `Err`.
#[tauri::command]
pub async fn request(
    link: State<'_, Link>,
    method: String,
    path: String,
    body: Option<serde_json::Value>,
    idempotency_key: Option<String>,
) -> Result<Answer, String> {
    if !path.starts_with("/v1/") {
        return Err(format!("not an API path: {path}"));
    }
    let c = conn(&link).await?;
    let m = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
    let mut req = c
        .http
        .request(m, format!("{}{path}", c.url))
        .bearer_auth(&c.token)
        // Creating a task checks out a branch and starts an agent: allow it time.
        .timeout(Duration::from_secs(600));
    if let Some(b) = &body {
        req = req.json(b);
    }
    if let Some(k) = &idempotency_key {
        req = req.header("idempotency-key", k);
    }
    let r = req
        .send()
        .await
        .map_err(|e| format!("{method} {path}: {e}"))?;
    let status = r.status().as_u16();
    let body = r.text().await.map_err(|e| e.to_string())?;
    Ok(Answer { status, body })
}

/// `POST /v1/refresh`: the server drops the named caches and ticks now.
#[tauri::command]
pub async fn refresh(link: State<'_, Link>, reviews: bool, machines: bool) -> Result<(), String> {
    let c = conn(&link).await?;
    c.http
        .post(format!("{}/v1/refresh", c.url))
        .bearer_auth(&c.token)
        .json(&serde_json::json!({ "reviews": reviews, "machines": machines }))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// `fleet server kill`, then connect again (which starts a server of this version).
#[tauri::command]
pub async fn server_restart(app: AppHandle, link: State<'_, Link>) -> Result<ConnectInfo, String> {
    run_fleet(&["server", "kill"]).await.ok();
    *link.conn.lock().await = None;
    connect_inner(app, &link)
        .await
        .map_err(|e| format!("{e:#}"))
}
