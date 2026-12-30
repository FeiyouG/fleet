//! `instabox`: cloud machines from https://instabox.sh, over its HTTP API (no CLI needed).
//!
//! Interactive access uses the system `ssh` (or `mosh`) with a short-lived certificate fleet
//! requests for its own key pair (`ssh.rs`). Pausing is InstaBox's job (its idle rule counts
//! agent work, terminal traffic and CPU); fleet only reads and changes the settings.

pub mod api;
#[cfg(test)]
mod mock;
mod ssh;

use crate::config::MachineConfig;
use crate::machines::interfaces::{
    ExecOut, MachineAdapter, MachineRow, MachineSpec, MachineState, PausedBy, Size, META_PROFILE,
};
use anyhow::{bail, Result};
use api::{api_code, api_status, Api, Opts};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use reqwest::Method;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DEFAULT_API: &str = "https://api.instabox.sh";
pub const DEFAULT_KEY_ENV: &str = "INSTABOX_API_KEY";
/// InstaBox caps one exec at 10 minutes.
const EXEC_TIMEOUT_SECS: u64 = 600;
/// InstaBox caps an activity lease at one hour (renew it for longer).
const MAX_LEASE_SECS: u64 = 3600;

pub struct InstaBox {
    pub api: Api,
    /// Where fleet keeps its key pair and cached certificates.
    pub keys_dir: PathBuf,
    pub mosh: bool,
}

impl InstaBox {
    pub fn from_config(cfg: &MachineConfig) -> Result<Self> {
        let mut api = Api::new(
            cfg.api_url.as_deref().unwrap_or(DEFAULT_API),
            cfg.api_key_env.as_deref().unwrap_or(DEFAULT_KEY_ENV),
        );
        if let Some((name, def)) = &cfg.api_key {
            use anyhow::Context as _;
            let r = crate::credentials::adapters::resolve_source(def)
                .with_context(|| format!("machines.{}.api_key (credentials.{name})", cfg.name))?;
            api.key_source = Some(api::KeySource::new(name, r.into()));
        }
        Ok(Self {
            api,
            keys_dir: crate::config::data_dir().join("instabox"),
            mosh: cfg.mosh,
        })
    }

    async fn change(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let op = self
            .api
            .call(
                method,
                path,
                body,
                Opts {
                    idempotent: true,
                    ..Opts::default()
                },
            )
            .await?;
        self.api.wait_op(&op).await
    }

    /// A snapshot id from an id (`sn_…`) or a name (the create API takes ids).
    async fn snapshot_id(&self, id_or_name: &str) -> Result<String> {
        if id_or_name.starts_with("sn_") || id_or_name.starts_with("im_") {
            return Ok(id_or_name.to_string());
        }
        let list = self.api.get("/v1/snapshots").await?;
        snapshot_by_name(&list, id_or_name)
    }

    /// The machine's id from an id or a name (the API paths take ids).
    async fn resolve(&self, id_or_name: &str) -> Result<MachineRow> {
        match self.api.get(&format!("/v1/machines/{id_or_name}")).await {
            Ok(v) => Ok(to_row(&v)),
            Err(e) if api_code(&e) == Some("not_found") => {
                let all = self.list().await?;
                all.into_iter()
                    .find(|m| m.name == id_or_name)
                    .ok_or_else(|| anyhow::anyhow!("no instabox machine `{id_or_name}`"))
            }
            Err(e) => Err(e),
        }
    }

    /// Make sure the machine runs: wake an idle pause, resume a manual one, start a stopped
    /// one. A cooldown can't be skipped.
    async fn ensure_running(&self, id: &str) -> Result<MachineRow> {
        let m = self.resolve(id).await?;
        match &m.state {
            MachineState::Running => return Ok(m),
            MachineState::Paused { by: PausedBy::User } => {
                self.change(Method::POST, &format!("/v1/machines/{}/resume", m.id), None)
                    .await?;
            }
            MachineState::Paused { .. } => {
                self.change(Method::POST, &format!("/v1/machines/{}/wake", m.id), None)
                    .await?;
            }
            MachineState::Stopped => {
                self.change(Method::POST, &format!("/v1/machines/{}/start", m.id), None)
                    .await?;
            }
            MachineState::Cooldown { until } => {
                bail!("{} is cooling down until {until}; try again then", m.name)
            }
            MachineState::Starting => {}
            MachineState::Error { reason } => bail!("{} is in error: {reason}", m.name),
            MachineState::Gone => bail!("{} is deleted", m.name),
        }
        self.resolve(&m.id).await
    }
}

#[async_trait]
impl MachineAdapter for InstaBox {
    fn provider(&self) -> &'static str {
        "instabox"
    }

    async fn list(&self) -> Result<Vec<MachineRow>> {
        let mut out = vec![];
        let mut cursor: Option<String> = None;
        loop {
            let path = match &cursor {
                Some(c) => format!("/v1/machines?cursor={c}"),
                None => "/v1/machines".to_string(),
            };
            let v = self.api.get(&path).await?;
            if let Some(ms) = v["machines"].as_array() {
                out.extend(ms.iter().map(to_row));
            }
            match v["nextCursor"].as_str() {
                Some(c) if !c.is_empty() => cursor = Some(c.to_string()),
                _ => break,
            }
        }
        // Cost this month, best effort (a key without the usage scope just shows none).
        if let Ok(u) = self.api.get("/v1/usage/machines?limit=500").await {
            for m in u["machines"].as_array().into_iter().flatten() {
                if let (Some(id), Some(c)) = (m["id"].as_str(), m["computeUSD"].as_f64()) {
                    if let Some(r) = out.iter_mut().find(|r| r.id == id) {
                        r.cost_usd = Some(c);
                    }
                }
            }
        }
        Ok(out)
    }

    async fn get(&self, id: &str) -> Result<MachineRow> {
        self.resolve(id).await
    }

    async fn create(&self, spec: &MachineSpec) -> Result<MachineRow> {
        let mut spec = spec.clone();
        if let Some(s) = spec.snapshot.take() {
            spec.snapshot = Some(self.snapshot_id(&s).await?);
        }
        let spec = &spec;
        let body = create_body(spec);
        let op = self
            .api
            .call(
                Method::POST,
                "/v1/machines",
                Some(body),
                Opts {
                    idempotent: true,
                    ..Opts::default()
                },
            )
            .await?;
        let done = self.api.wait_op(&op).await?;
        let id = done["machineId"]
            .as_str()
            .or_else(|| op["machineId"].as_str())
            .map(String::from)
            .unwrap_or_else(|| spec.name.clone());
        self.resolve(&id).await
    }

    async fn destroy(&self, id: &str) -> Result<()> {
        let m = match self.resolve(id).await {
            Ok(m) => m,
            Err(e) if e.to_string().contains("no instabox machine") => return Ok(()),
            Err(e) => return Err(e),
        };
        let op = self
            .api
            .call(
                Method::DELETE,
                &format!("/v1/machines/{}", m.id),
                None,
                Opts {
                    idempotent: true,
                    headers: &[("X-Confirm-Delete", m.id.clone())],
                },
            )
            .await?;
        self.api.wait_op(&op).await.map(|_| ())
    }

    async fn exec(&self, id: &str, argv: &[String], cwd: Option<&Path>) -> Result<ExecOut> {
        let m = self.resolve(id).await?;
        let mut body = json!({ "argv": argv, "timeoutSeconds": EXEC_TIMEOUT_SECS });
        if let Some(d) = cwd {
            body["cwd"] = json!(d.to_string_lossy());
        }
        let r = self
            .api
            .call(
                Method::POST,
                &format!("/v1/machines/{}/exec", m.id),
                Some(body),
                Opts::default(),
            )
            .await?;
        Ok(ExecOut {
            code: r["exitCode"].as_i64().unwrap_or(-1) as i32,
            stdout: r["stdout"].as_str().unwrap_or_default().to_string(),
            stderr: r["stderr"].as_str().unwrap_or_default().to_string(),
        })
    }

    async fn tty_command(&self, id: &str, argv: &[String]) -> Result<Vec<String>> {
        let m = self.ensure_running(id).await?;
        ssh::tty_command(self, &m.id, argv).await
    }

    async fn pause(&self, id: &str) -> Result<()> {
        let m = self.resolve(id).await?;
        self.change(
            Method::POST,
            &format!("/v1/machines/{}/suspend", m.id),
            None,
        )
        .await
        .map(|_| ())
    }

    async fn resume(&self, id: &str) -> Result<()> {
        self.ensure_running(id).await.map(|_| ())
    }

    async fn stop(&self, id: &str) -> Result<()> {
        let m = self.resolve(id).await?;
        self.change(Method::POST, &format!("/v1/machines/{}/stop", m.id), None)
            .await
            .map(|_| ())
    }

    async fn start(&self, id: &str) -> Result<()> {
        self.ensure_running(id).await.map(|_| ())
    }

    async fn keepalive(&self, id: &str, lease: &str, ttl: Duration) -> Result<()> {
        let m = self.resolve(id).await?;
        let secs = ttl.as_secs().clamp(30, MAX_LEASE_SECS);
        self.api
            .call(
                Method::PUT,
                &format!("/v1/machines/{}/activity-leases/{lease}", m.id),
                Some(json!({ "ttlSeconds": secs })),
                Opts::default(),
            )
            .await
            .map(|_| ())
    }

    async fn release(&self, id: &str, lease: &str) -> Result<()> {
        let m = self.resolve(id).await?;
        self.api
            .call(
                Method::DELETE,
                &format!("/v1/machines/{}/activity-leases/{lease}", m.id),
                None,
                Opts::default(),
            )
            .await
            .map(|_| ())
    }

    async fn set_idle(&self, id: &str, after: Option<Duration>) -> Result<()> {
        self.patch(
            id,
            json!({ "autoSuspendAfterSeconds": after.map(|d| d.as_secs()).unwrap_or(0) }),
        )
        .await
    }

    async fn set_max_run(&self, id: &str, after: Option<Duration>) -> Result<()> {
        let mins: i64 = after.map(|d| (d.as_secs() / 60) as i64).unwrap_or(-1);
        self.patch(id, json!({ "maxRunMinutes": mins })).await
    }

    async fn port_url(&self, id: &str, port: u16) -> Result<String> {
        let m = self.resolve(id).await?;
        match self.publish_port(&m, port).await {
            // The box holds at most 16 published ports and a publication outlives the
            // process behind it (agents and plan pages take a new random port each run).
            // Free the ones nothing listens on any more, then try once more.
            Err(e) if is_port_limit(&e) => {
                let freed = match self.unpublish_stale_ports(&m, port).await {
                    Ok(n) => n,
                    Err(why) => {
                        return Err(e.context(format!(
                            "instabox: {} is full and its stale ports could not be freed: {why:#}",
                            m.name
                        )))
                    }
                };
                if freed == 0 {
                    return Err(e.context(format!(
                        "instabox: every published port on {} is still in use",
                        m.name
                    )));
                }
                tracing::info!("instabox: unpublished {freed} stale ports on {}", m.name);
                self.publish_port(&m, port).await
            }
            r => r,
        }
    }

    async fn write_file(&self, id: &str, path: &str, bytes: Vec<u8>) -> Result<()> {
        let m = self.resolve(id).await?;
        let q = format!(
            "/v1/machines/{}/files?path={}&parents=true",
            m.id,
            urlencode(path)
        );
        self.api.put_bytes(&q, bytes).await.map(|_| ())
    }

    async fn snapshot(&self, id: &str, name: &str) -> Result<String> {
        let m = self.resolve(id).await?;
        let snap = self
            .api
            .call(
                Method::POST,
                &format!("/v1/machines/{}/snapshots", m.id),
                Some(json!({ "name": name })),
                Opts {
                    idempotent: true,
                    ..Opts::default()
                },
            )
            .await?;
        let sid = snap["id"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("instabox: snapshot answer without an id"))?
            .to_string();
        let started = std::time::Instant::now();
        let mut cur = snap;
        loop {
            match snapshot_status(&cur) {
                "ready" => return Ok(sid),
                "failed" => bail!("instabox snapshot {sid} failed: {}", snapshot_error(&cur)),
                _ => {}
            }
            if started.elapsed() > Duration::from_secs(1800) {
                bail!("instabox snapshot {sid} not ready after 30 minutes");
            }
            tokio::time::sleep(self.api.poll.max(Duration::from_millis(5))).await;
            cur = self.api.get(&format!("/v1/snapshots/{sid}")).await?;
        }
    }

    async fn put_secret(&self, name: &str, value: &str) -> Result<()> {
        let orgs = self.api.get("/v1/orgs").await?;
        let org = orgs["orgs"][0]["id"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("instabox: the API key reaches no workspace"))?;
        self.api
            .call(
                Method::PUT,
                &format!("/v1/orgs/{org}/secrets/{name}"),
                Some(json!({ "value": value, "delivery": "env" })),
                Opts::default(),
            )
            .await
            .map(|_| ())
    }

    async fn publish(&self, id: &str, kv: &BTreeMap<String, String>) -> Result<()> {
        let m = self.resolve(id).await?;
        let mut meta = m.metadata.clone();
        for (k, v) in kv {
            if v.is_empty() {
                meta.remove(k);
            } else {
                meta.insert(k.clone(), v.clone());
            }
        }
        self.patch(&m.id, json!({ "metadata": meta })).await
    }
}

impl InstaBox {
    async fn patch(&self, id: &str, body: Value) -> Result<()> {
        let m = self.resolve(id).await?;
        self.api
            .call(
                Method::PATCH,
                &format!("/v1/machines/{}", m.id),
                Some(body),
                Opts::default(),
            )
            .await
            .map(|_| ())
    }

    /// Publish `port` privately and return its URL with the access token.
    async fn publish_port(&self, m: &MachineRow, port: u16) -> Result<String> {
        let path = format!("/v1/machines/{}/ports", m.id);
        let first = self
            .api
            .call(
                Method::POST,
                &path,
                Some(json!({ "port": port, "access": "private" })),
                Opts::default(),
            )
            .await?;
        if let Some(u) = first["tokenUrl"].as_str() {
            return Ok(u.to_string());
        }
        // Already published privately: the token is only shown when made, so rotate it.
        let again = self
            .api
            .call(
                Method::POST,
                &path,
                Some(json!({ "port": port, "access": "private", "rotateToken": true })),
                Opts::default(),
            )
            .await?;
        again["tokenUrl"]
            .as_str()
            .or_else(|| again["url"].as_str())
            .map(String::from)
            .ok_or_else(|| anyhow::anyhow!("instabox: no URL for port {port} on {}", m.name))
    }

    /// Unpublish the box's published ports that no process listens on any more (except
    /// `keep`), and return how many. Nothing is removed when the box cannot say what listens.
    /// A port that cannot be unpublished is skipped; one already gone (404, another client
    /// freed it first) still counts as freed.
    async fn unpublish_stale_ports(&self, m: &MachineRow, keep: u16) -> Result<usize> {
        let path = format!("/v1/machines/{}/ports", m.id);
        let published = published_ports(&self.api.get(&path).await?)?;
        let out = self
            .exec(&m.id, &[String::from("ss"), "-ltnH".into()], None)
            .await?;
        if !out.success() {
            bail!(
                "instabox: cannot list listening ports on {}: {}",
                m.name,
                out.stderr.trim()
            );
        }
        let listening = listening_ports(&out.stdout);
        let mut freed = 0;
        for p in published
            .into_iter()
            .filter(|p| *p != keep && !listening.contains(p))
        {
            match self
                .api
                .call(
                    Method::DELETE,
                    &format!("{path}/{p}"),
                    None,
                    Opts::default(),
                )
                .await
            {
                Ok(_) => freed += 1,
                Err(e) if api_status(&e) == Some(404) => freed += 1,
                Err(e) => {
                    tracing::warn!("instabox: cannot unpublish port {p} on {}: {e:#}", m.name)
                }
            }
        }
        Ok(freed)
    }
}

/// The box is full of published ports (429 `The sandbox already has 16 published ports.`).
/// Its code, `quota_exceeded`, is shared with other limits and 429 is also plain rate
/// limiting, so only the message tells this limit apart.
fn is_port_limit(e: &anyhow::Error) -> bool {
    e.downcast_ref::<api::ApiError>().is_some_and(|a| {
        a.status == 429 && a.message.to_ascii_lowercase().contains("published port")
    })
}

/// The port numbers of `GET /v1/machines/{id}/ports` (`{"enabled": true, "ports": [{"port":
/// 41857, "access": "private", …}]}`). Ports of the machine's app (`appTitle`) are left out:
/// the app's links come from the app, not from fleet. Any other shape is an error, so a
/// changed API never reads as "nothing is published".
fn published_ports(list: &Value) -> Result<Vec<u16>> {
    let Some(ports) = list["ports"].as_array() else {
        bail!("instabox: unexpected answer to the port list (no `ports` array)");
    };
    ports
        .iter()
        .filter(|p| p.get("appTitle").is_none())
        .map(|p| {
            p["port"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .ok_or_else(|| anyhow::anyhow!("instabox: unexpected port in the port list: {p}"))
        })
        .collect()
}

/// The local ports in `ss -ltnH` output (`LISTEN 0 4096 127.0.0.1:4000 0.0.0.0:*`, IPv6
/// `[::]:22`).
fn listening_ports(ss: &str) -> std::collections::BTreeSet<u16> {
    ss.lines()
        .filter_map(|l| l.split_whitespace().nth(3))
        .filter_map(|local| local.rsplit(':').next())
        .filter_map(|p| p.parse().ok())
        .collect()
}

/// A snapshot's `status` (`pending` | `ready` | `failed`). An answer without one is still
/// pending: only `ready` may be used, and the source machine must live until then.
fn snapshot_status(v: &Value) -> &str {
    v["status"]
        .as_str()
        .or_else(|| v["state"].as_str())
        .unwrap_or("pending")
}

/// Why a `failed` snapshot failed (`error` is a string; older answers nest a message).
fn snapshot_error(v: &Value) -> String {
    v["error"]
        .as_str()
        .or_else(|| v["error"]["message"].as_str())
        .unwrap_or("no reason given")
        .to_string()
}

/// The id of the newest `ready` snapshot in `list` named `name`.
fn snapshot_by_name(list: &Value, name: &str) -> Result<String> {
    let all = list["snapshots"].as_array().cloned().unwrap_or_default();
    let named: Vec<&Value> = all.iter().filter(|s| s["name"] == name).collect();
    let mut ready: Vec<&Value> = named
        .iter()
        .copied()
        .filter(|s| snapshot_status(s) == "ready")
        .collect();
    ready.sort_by(|a, b| {
        a["createdAt"]
            .as_str()
            .unwrap_or("")
            .cmp(b["createdAt"].as_str().unwrap_or(""))
    });
    if let Some(id) = ready.last().and_then(|s| s["id"].as_str()) {
        return Ok(id.to_string());
    }
    match named.first() {
        Some(s) => bail!(
            "instabox snapshot `{name}` is {}{}; build it again with `fleet machine snapshot`",
            snapshot_status(s),
            if snapshot_status(s) == "failed" {
                format!(" ({})", snapshot_error(s))
            } else {
                String::new()
            }
        ),
        None => {
            bail!("no instabox snapshot named `{name}`; build it with `fleet machine snapshot`")
        }
    }
}

/// `POST /v1/machines` body from a spec. Optional settings are sent only when set: InstaBox
/// refuses (never silently replaces) a value the plan doesn't allow.
fn create_body(spec: &MachineSpec) -> Value {
    let mut b = Map::new();
    b.insert("name".into(), json!(spec.name));
    if let Some(s) = &spec.snapshot {
        b.insert("snapshotId".into(), json!(s));
    } else if let Some(t) = &spec.template {
        b.insert("templateId".into(), json!(t));
    }
    if let Some(sz) = spec.size {
        b.insert("vcpus".into(), json!(sz.vcpus));
        b.insert("memMiB".into(), json!(sz.mem_mib));
    }
    if let Some(d) = spec.idle_after {
        b.insert("autoSuspendAfterSeconds".into(), json!(d.as_secs()));
    }
    if let Some(m) = spec.max_run_min {
        b.insert("maxRunMinutes".into(), json!(m));
    }
    if !spec.secrets.is_empty() {
        b.insert("secrets".into(), json!(spec.secrets));
    }
    if !spec.files.is_empty() || !spec.env_secrets.is_empty() {
        let mut ds: Vec<Value> = spec
            .files
            .iter()
            .map(|(path, secret)| json!({ "secret": secret, "file": path }))
            .collect();
        ds.extend(
            spec.env_secrets
                .iter()
                .map(|(var, secret)| json!({ "secret": secret, "env": var })),
        );
        b.insert("directSecrets".into(), Value::Array(ds));
    }
    if !spec.env.is_empty() {
        b.insert("env".into(), json!(spec.env));
    }
    let mut meta = spec.metadata.clone();
    if !spec.profile.is_empty() {
        meta.insert(META_PROFILE.into(), spec.profile.clone());
    }
    if !meta.is_empty() {
        b.insert("metadata".into(), json!(meta));
    }
    Value::Object(b)
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn ts(v: &Value) -> Option<DateTime<Utc>> {
    v.as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc))
}

/// An InstaBox machine object -> fleet's row.
pub fn to_row(v: &Value) -> MachineRow {
    let now = Utc::now();
    let cooldown = ts(&v["cooldownUntil"]).filter(|t| *t > now);
    let state = match v["state"].as_str().unwrap_or("") {
        _ if cooldown.is_some() => MachineState::Cooldown {
            until: cooldown.unwrap(),
        },
        "running" => MachineState::Running,
        "creating" | "starting" | "resuming" | "suspending" | "stopping" => MachineState::Starting,
        "suspended" => MachineState::Paused {
            by: if v
                .get("autoSuspendedAt")
                .map(|x| !x.is_null())
                .unwrap_or(false)
            {
                PausedBy::Idle
            } else if !v["cooldownUntil"].is_null() {
                PausedBy::MaxRun
            } else {
                PausedBy::User
            },
        },
        "stopped" => MachineState::Stopped,
        "deleting" | "deleted" => MachineState::Gone,
        "error" => MachineState::Error {
            reason: v["lastError"]["message"]
                .as_str()
                .or_else(|| v["lastError"]["code"].as_str())
                .unwrap_or("unknown")
                .to_string(),
        },
        other => MachineState::Error {
            reason: format!("unknown state `{other}`"),
        },
    };
    let size = match (v["spec"]["vcpus"].as_u64(), v["spec"]["memMiB"].as_u64()) {
        (Some(c), Some(m)) => Some(Size {
            vcpus: c as u32,
            mem_mib: m as u32,
        }),
        _ => None,
    };
    let metadata = v["metadata"]
        .as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default();
    MachineRow {
        provider: "instabox".into(),
        id: v["id"].as_str().unwrap_or_default().to_string(),
        name: v["name"].as_str().unwrap_or_default().to_string(),
        state,
        size,
        idle_after: v["autoSuspendAfterSeconds"]
            .as_u64()
            .filter(|s| *s > 0)
            .map(Duration::from_secs),
        max_run: v["maxRunMinutes"]
            .as_i64()
            .filter(|m| *m >= 0)
            .map(|m| Duration::from_secs(m as u64 * 60)),
        oom_kills: v["oomKills"].as_u64().map(|n| n as u32),
        cost_usd: None,
        metadata,
        created_at: ts(&v["createdAt"]),
    }
}

#[cfg(test)]
mod tests;
