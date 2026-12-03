//! The client side: find the server (`--server` / `$FLEET_SERVER` / `server.json`), check
//! its version, read the snapshot, subscribe to ticks. Callers fall back to an in-process
//! snapshot when [`connect`] returns `None`; an explicit URL that does not answer is an
//! error instead (the user asked for that server).

use super::{build_id, discovery, Event, Health};
use crate::model::Fleet;
use anyhow::{anyhow, bail, Context, Result};
use futures::Stream;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tokio_stream::StreamExt;

/// Why there is no usable server.
#[derive(Debug)]
pub enum Probe {
    Ok(Client),
    /// No `--server`, no `$FLEET_SERVER`, no live `server.json`.
    Absent,
    Unreachable {
        url: String,
        error: String,
    },
    Unauthorized {
        url: String,
    },
    /// Another build of fleet answers (see [`super::build_id`]); `server` is its build.
    VersionMismatch {
        url: String,
        server: String,
    },
}

#[derive(Debug, Clone)]
pub struct Client {
    pub base: String,
    token: String,
    http: reqwest::Client,
    /// The config file the server reads (from its health), when it said.
    pub server_config: Option<PathBuf>,
}

fn http(timeout: Option<Duration>) -> reqwest::Client {
    let mut b = reqwest::Client::builder().connect_timeout(Duration::from_millis(800));
    if let Some(t) = timeout {
        b = b.timeout(t);
    }
    b.build().expect("reqwest client")
}

/// Which URL a client would use: the explicit one, `$FLEET_SERVER`, or the discovery file.
pub fn resolve_url(explicit: Option<&str>) -> Option<(String, bool)> {
    if let Some(u) = explicit {
        return Some((u.trim_end_matches('/').to_string(), true));
    }
    if let Ok(u) = std::env::var("FLEET_SERVER") {
        if !u.trim().is_empty() {
            return Some((u.trim().trim_end_matches('/').to_string(), true));
        }
    }
    discovery::read().map(|d| (d.url.trim_end_matches('/').to_string(), false))
}

/// `GET /v1/health` at `url` with the local token; `None` when nothing answers.
pub async fn health_at(url: &str) -> Option<Health> {
    let token = discovery::client_token()?;
    let c = Client {
        base: url.trim_end_matches('/').to_string(),
        token,
        http: http(Some(Duration::from_secs(2))),
        server_config: None,
    };
    c.health().await.ok()
}

/// Find and check the server. Never falls back; see [`connect`] for the lenient version.
pub async fn probe(explicit: Option<&str>) -> Probe {
    let Some((url, named)) = resolve_url(explicit) else {
        return Probe::Absent;
    };
    let token = discovery::client_token().unwrap_or_default();
    let mut c = Client {
        base: url.clone(),
        token,
        http: http(Some(Duration::from_secs(5))),
        server_config: None,
    };
    let resp = match c
        .http
        .get(format!("{}/v1/health", c.base))
        .bearer_auth(&c.token)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return Probe::Unreachable {
                url,
                error: e.to_string(),
            }
        }
    };
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Probe::Unauthorized { url };
    }
    let h: Health = match resp.error_for_status() {
        Ok(r) => match r.json().await {
            Ok(h) => h,
            Err(e) => {
                return Probe::Unreachable {
                    url,
                    error: e.to_string(),
                }
            }
        },
        Err(e) => {
            return Probe::Unreachable {
                url,
                error: e.to_string(),
            }
        }
    };
    // A local server must be this very build. A named one (`--server`, usually another
    // machine through a tunnel) is a different binary by nature: the version must match.
    let same = if named {
        h.version == super::VERSION
    } else {
        h.build == build_id()
    };
    if !same {
        let server = if h.build.is_empty() {
            h.version
        } else {
            h.build
        };
        return Probe::VersionMismatch { url, server };
    }
    c.server_config = h.config_path;
    Probe::Ok(c)
}

static HINTED: Once = Once::new();

/// A usable server, or `None` so the caller snapshots in-process. Prints one hint on a
/// version mismatch, a wrong token, or a server that reads another config file than
/// `config` (the caller's); says nothing when the server is simply absent. The config check
/// is skipped for an explicit `--server` / `$FLEET_SERVER` (a remote has its own paths).
pub async fn connect(explicit: Option<&str>, config: Option<&Path>) -> Option<Client> {
    let named = resolve_url(explicit).is_some_and(|(_, e)| e);
    match probe(explicit).await {
        Probe::Ok(c) => {
            if let (false, Some(mine), Some(theirs)) = (named, config, c.server_config.as_deref()) {
                if !same_file(mine, theirs) {
                    HINTED.call_once(|| {
                        eprintln!(
                            "fleet: the server reads {}, this command uses {}; reading in-process",
                            theirs.display(),
                            mine.display()
                        );
                    });
                    return None;
                }
            }
            Some(c)
        }
        Probe::VersionMismatch { server, .. } => {
            HINTED.call_once(|| {
                eprintln!("fleet: {}", mismatch_hint(&server));
            });
            None
        }
        Probe::Unauthorized { url } => {
            HINTED.call_once(|| {
                eprintln!(
                    "fleet: the server at {url} rejected the token in {}",
                    discovery::token_path().display()
                );
            });
            None
        }
        Probe::Absent | Probe::Unreachable { .. } => None,
    }
}

/// Like [`connect`] for an explicit `--server` / `$FLEET_SERVER`: every failure is an error.
pub async fn connect_strict(explicit: Option<&str>) -> Result<Client> {
    match probe(explicit).await {
        Probe::Ok(c) => Ok(c),
        Probe::Absent => bail!("no fleet server: start one with `fleet server start`"),
        Probe::Unreachable { url, error } => {
            bail!("fleet server at {url} is not reachable: {error}")
        }
        Probe::Unauthorized { url } => bail!(
            "fleet server at {url} rejected the token (set FLEET_SERVER_TOKEN to that server's token)"
        ),
        Probe::VersionMismatch { url, server } => {
            bail!("{} (at {url})", mismatch_hint(&server))
        }
    }
}

/// What to say when another build of fleet runs the server (callers add `fleet: `).
pub fn mismatch_hint(server: &str) -> String {
    format!(
        "the server runs another build of fleet ({server}, this is {}); run: fleet server kill",
        build_id()
    )
}

/// Same file, comparing canonical paths when both exist (a symlinked config dir).
pub fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

impl Client {
    pub async fn health(&self) -> Result<Health> {
        let r = self
            .http
            .get(format!("{}/v1/health", self.base))
            .bearer_auth(&self.token)
            .send()
            .await?
            .error_for_status()?;
        Ok(r.json().await?)
    }

    pub async fn fleet(&self) -> Result<Fleet> {
        let r = self
            .http
            .get(format!("{}/v1/fleet", self.base))
            .bearer_auth(&self.token)
            .timeout(Duration::from_secs(70))
            .send()
            .await
            .context("GET /v1/fleet")?
            .error_for_status()?;
        Ok(r.json().await?)
    }

    pub async fn persist(&self) -> Result<()> {
        self.http
            .post(format!("{}/v1/persist", self.base))
            .bearer_auth(&self.token)
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    /// `POST /v1/refresh`: the server drops the named caches and ticks now. The new snapshot
    /// arrives as the next `snapshot` event.
    pub async fn refresh(&self, r: super::api::Refresh) -> Result<()> {
        self.http
            .post(format!("{}/v1/refresh", self.base))
            .bearer_auth(&self.token)
            .json(&r)
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    /// Subscribe to `/v1/events`. The stream ends when the server goes away.
    pub async fn events(&self) -> Result<impl Stream<Item = Event>> {
        let resp = http(None)
            .get(format!("{}/v1/events", self.base))
            .bearer_auth(&self.token)
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .send()
            .await
            .context("GET /v1/events")?
            .error_for_status()?;
        let (tx, rx) = mpsc::channel::<Event>(16);
        tokio::spawn(async move {
            let mut body = resp.bytes_stream();
            let mut parser = SseParser::default();
            while let Some(chunk) = body.next().await {
                let Ok(chunk) = chunk else { break };
                for ev in parser.feed(&chunk) {
                    if tx.send(ev).await.is_err() {
                        return;
                    }
                }
            }
        });
        Ok(ReceiverStream::new(rx))
    }

    /// `GET /v1/fleet` with the error text a user can read.
    pub async fn fleet_or_explain(&self) -> Result<Fleet> {
        self.fleet()
            .await
            .map_err(|e| anyhow!("reading from the fleet server at {}: {e}", self.base))
    }
}

/// Minimal Server-Sent Events parser: `event:` and `data:` lines, blank line = dispatch,
/// `:` lines are comments (pings). Bytes may arrive split anywhere.
#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
    event: Option<String>,
    data: String,
}

impl SseParser {
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<Event> {
        self.buf.extend_from_slice(chunk);
        let mut out = vec![];
        while let Some(nl) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=nl).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                if let Some(ev) = self.dispatch() {
                    out.push(ev);
                }
            } else if let Some(rest) = line.strip_prefix(':') {
                let _ = rest; // comment / ping
            } else if let Some(v) = line.strip_prefix("event:") {
                self.event = Some(v.trim().to_string());
            } else if let Some(v) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(v.trim_start());
            }
        }
        out
    }

    fn dispatch(&mut self) -> Option<Event> {
        let name = self.event.take();
        let data = std::mem::take(&mut self.data);
        match name.as_deref() {
            Some("snapshot") => {
                let v: serde_json::Value = serde_json::from_str(&data).ok()?;
                let taken_at = v
                    .get("taken_at")
                    .and_then(|t| serde_json::from_value(t.clone()).ok());
                Some(Event::Snapshot { taken_at })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_parser_handles_split_chunks_and_pings() {
        let mut p = SseParser::default();
        let mut got = vec![];
        got.extend(p.feed(b": ping\n\nevent: snap"));
        got.extend(p.feed(b"shot\ndata: {\"taken_at\":"));
        got.extend(p.feed(b"\"2026-12-02T10:00:00Z\"}\n\n"));
        assert_eq!(got.len(), 1);
        match &got[0] {
            Event::Snapshot { taken_at } => {
                assert_eq!(
                    taken_at.map(|t| t.to_rfc3339()),
                    Some("2026-12-02T10:00:00+00:00".to_string())
                );
            }
        }
        // Unknown event names are dropped, not errors.
        assert!(p.feed(b"event: other\ndata: 1\n\n").is_empty());
    }

    #[test]
    fn same_file_compares_canonical_paths() {
        let d = std::env::temp_dir().join(format!("fleet-same-file-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("init.lua");
        std::fs::write(&f, "return {}").unwrap();
        assert!(same_file(&f, &d.join(".").join("init.lua")));
        assert!(!same_file(&f, &d.join("other.lua")));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn resolve_url_prefers_explicit() {
        let (u, explicit) = resolve_url(Some("http://box:7788/")).unwrap();
        assert_eq!(u, "http://box:7788");
        assert!(explicit);
    }
}
