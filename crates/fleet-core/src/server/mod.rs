//! The fleet server: one background process per machine that runs the snapshot loop, keeps
//! the Engine caches warm and serves the latest snapshot over HTTP as REST lists
//! ([`crate::lists`]: agents, panes, worktrees, reviews, machines, tasks, meta), each with an
//! ETag, plus Server-Sent Events naming the lists that changed (bearer token on every route).
//! The TUI, the read-only CLI and the desktop app are its clients.
//!
//! Its lifecycle copies tmux's server: `fleet` forks one when none runs and attaches; a server
//! forked that way exits `exit_unattached` after its last client leaves (tmux's
//! `exit-unattached`); `POST /v1/persist` turns that off (what detach does); `fleet server
//! start` runs a persistent one; `fleet server kill` ends it.
//!
//! Reads are lists; writes are the routes of [`ops`] (create, rename, send, stop, restart,
//! close…), run here through the same `cmd` functions the CLI and the TUI call. What a client
//! shows (filters, grouping, folds) is the client's own and never reaches the server.

pub mod api;
pub mod chat;
pub mod client;
pub mod discovery;
pub mod openapi;
pub mod openapi_ts;
pub mod ops;

use crate::config::Config;
use crate::model::Fleet;
use crate::snapshot::Engine;
use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{broadcast, watch, Notify};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// This binary's identity: the version plus the executable's modified time, which every
/// rebuild changes (`CARGO_PKG_VERSION` stays the same across many commits). A client
/// trusts only a server of the same build: an older one may speak another `Fleet` shape and
/// runs older collectors. Same idea as the TUI's stale-binary check (`util::exe_mtime`).
pub fn build_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        let mtime = std::env::current_exe()
            .and_then(|p| p.canonicalize())
            .and_then(|p| p.metadata())
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format!("{VERSION}+{mtime}")
    })
}

/// Who started the server: a person (`fleet server start`) or a TUI that found none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StartedBy {
    Hand,
    Tui { pid: u32 },
}

impl StartedBy {
    pub fn label(self) -> String {
        match self {
            StartedBy::Hand => "started by hand".into(),
            StartedBy::Tui { pid } => format!("forked by fleet TUI pid {pid}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Opts {
    pub bind: SocketAddr,
    /// Exit this long after the last attached client leaves. `None` = persistent.
    pub exit_unattached: Option<Duration>,
    pub started_by: StartedBy,
    pub verbose: bool,
    /// The config file the server reloads when it (or a file next to it) changes.
    /// `None` = never reload (tests that pass a config built in memory).
    pub config_path: Option<PathBuf>,
}

/// `GET /v1/health`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Health {
    pub version: String,
    /// [`build_id`] of the server binary. Empty from a server older than this field.
    #[serde(default)]
    pub build: String,
    pub pid: u32,
    pub url: String,
    pub started_at: DateTime<Utc>,
    pub started_by: StartedBy,
    pub exit_unattached_secs: Option<u64>,
    pub persist: bool,
    /// The config file the server reads, so a client using another one can tell.
    #[serde(default)]
    pub config_path: Option<PathBuf>,
    /// When the running config was (re)loaded.
    pub config_loaded_at: DateTime<Utc>,
    /// The last reload failed: the server keeps the config it had, this says why.
    #[serde(default)]
    pub config_error: Option<String>,
    pub last_snapshot_at: Option<DateTime<Utc>>,
    pub last_snapshot_ms: Option<u64>,
    pub refresh_secs: u64,
    pub unattached_refresh_secs: u64,
    pub attached: usize,
    pub served_requests: u64,
}

/// One line of `GET /v1/events`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// A tick finished; `resources` are the lists whose ETag changed (see [`crate::lists`]).
    Changed {
        taken_at: Option<DateTime<Utc>>,
        resources: Vec<String>,
    },
}

/// The lists of the last tick as served: name, ETag, JSON body. Only the newest is kept.
#[derive(Debug, Default)]
pub struct Published {
    pub taken_at: Option<DateTime<Utc>>,
    pub lists: Vec<(&'static str, String, bytes::Bytes)>,
    /// The lists themselves, for filtered requests (`crate::filter`).
    pub data: Arc<crate::lists::Lists>,
}

impl Published {
    /// Serialise every list of `f` and fingerprint it.
    pub fn of(f: &Fleet) -> Self {
        let l = crate::lists::split(f);
        let lists = crate::lists::RESOURCES
            .iter()
            .map(|name| {
                let body = l.body(name).unwrap_or_default();
                (*name, etag(&body), bytes::Bytes::from(body))
            })
            .collect();
        Self {
            taken_at: f.taken_at,
            lists,
            data: Arc::new(l),
        }
    }

    pub fn get(&self, name: &str) -> Option<&(&'static str, String, bytes::Bytes)> {
        self.lists.iter().find(|(n, _, _)| *n == name)
    }

    /// Names of the lists whose ETag differs from `prev` (all of them when there is none).
    pub fn changed_since(&self, prev: Option<&Published>) -> Vec<String> {
        self.lists
            .iter()
            .filter(|(n, e, _)| prev.and_then(|p| p.get(n)).map(|(_, pe, _)| pe) != Some(e))
            .map(|(n, _, _)| n.to_string())
            .collect()
    }
}

/// A strong ETag for a body: a quoted hex hash.
pub fn etag(body: &[u8]) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    body.hash(&mut h);
    format!("\"{:016x}-{:x}\"", h.finish(), body.len())
}

/// Everything the handlers and the loop share.
pub struct State {
    /// Replaced when the config is reloaded; read it through [`State::engine`].
    engine: RwLock<Arc<Engine>>,
    config_stamp: Mutex<Option<ConfigStamp>>,
    config_loaded_at: Mutex<DateTime<Utc>>,
    config_error: Mutex<Option<String>>,
    pub latest: watch::Sender<Option<Arc<Fleet>>>,
    /// The lists of `latest`, serialised once per tick.
    pub published: watch::Sender<Option<Arc<Published>>>,
    /// MR/PR details fetched on demand (`GET /v1/reviews/{key}`), oldest dropped first.
    pub review_details: crate::reviews::DetailCache,
    pub events: broadcast::Sender<Event>,
    pub attached: AtomicUsize,
    /// Bumped on every attach and detach: an exit timer only fires when nothing happened
    /// since it was armed (a detach, re-attach, detach must wait the full time again).
    pub attach_gen: AtomicU64,
    pub persist: AtomicBool,
    pub last_ms: AtomicU64,
    pub served: AtomicU64,
    pub started_at: DateTime<Utc>,
    pub opts: Opts,
    pub url: String,
    pub token: String,
    /// Plans shown to a client, until it applies them (`ops`).
    pub plans: ops::Plans,
    /// Live agent chats, by address (`chat`).
    pub chats: chat::Hubs,
    /// Creates by `Idempotency-Key` (`ops`).
    pub idempotency: ops::Idempotency,
    /// Run a tick now (a client attached after idling).
    pub wake: Notify,
    /// Stop serving and exit.
    pub shutdown: Notify,
    /// Problems from the last credentials refresh, shown with every snapshot's warnings.
    pub creds_warnings: Mutex<Vec<String>>,
}

impl State {
    /// The Engine the loop snapshots with.
    pub fn engine(&self) -> Arc<Engine> {
        self.engine.read().expect("engine lock").clone()
    }

    /// Reload the config when a file in its folder changed since the last look (a few
    /// `stat` calls). True when a new Engine replaced the old one. A config that fails to
    /// load is reported in `Health.config_error` and the running one is kept.
    pub fn reload_config_if_changed(&self) -> bool {
        let Some(path) = &self.opts.config_path else {
            return false;
        };
        let now = ConfigStamp::of(path);
        {
            let mut last = self.config_stamp.lock().expect("stamp lock");
            if last.as_ref() == Some(&now) {
                return false;
            }
            *last = Some(now);
        }
        match Config::load_from(path) {
            Ok(cfg) => {
                if cfg.server.listen != self.engine().config.server.listen {
                    tracing::warn!(
                        "server.listen changed to {}; restart the server (fleet server kill) to apply it",
                        cfg.server.listen
                    );
                }
                *self.engine.write().expect("engine lock") = Arc::new(Engine::new(cfg));
                *self.config_loaded_at.lock().expect("lock") = Utc::now();
                *self.config_error.lock().expect("lock") = None;
                tracing::info!("config reloaded from {}", path.display());
                true
            }
            Err(e) => {
                tracing::warn!("config not reloaded, keeping the running one: {e:#}");
                *self.config_error.lock().expect("lock") = Some(format!("{e:#}"));
                false
            }
        }
    }

    pub fn health(&self) -> Health {
        let engine = self.engine();
        let f = self.latest.borrow();
        Health {
            version: VERSION.into(),
            build: build_id().into(),
            pid: std::process::id(),
            url: self.url.clone(),
            started_at: self.started_at,
            started_by: self.opts.started_by,
            exit_unattached_secs: self.opts.exit_unattached.map(|d| d.as_secs()),
            persist: self.persist.load(Ordering::Relaxed),
            config_path: self.opts.config_path.clone(),
            config_loaded_at: *self.config_loaded_at.lock().expect("lock"),
            config_error: self.config_error.lock().expect("lock").clone(),
            last_snapshot_at: f.as_ref().and_then(|f| f.taken_at),
            last_snapshot_ms: match self.last_ms.load(Ordering::Relaxed) {
                0 => None,
                ms => Some(ms),
            },
            refresh_secs: engine.config.defaults.refresh_secs.max(1),
            unattached_refresh_secs: engine.config.server.unattached_refresh_secs.max(1),
            attached: self.attached.load(Ordering::Relaxed),
            served_requests: self.served.load(Ordering::Relaxed),
        }
    }

    /// A client opened `/v1/events`: count it and tick now (it was idling at the slow rate).
    pub fn attach(&self) {
        self.attach_gen.fetch_add(1, Ordering::SeqCst);
        self.attached.fetch_add(1, Ordering::SeqCst);
        self.wake.notify_one();
    }

    /// A client's `/v1/events` stream ended. With exit-unattached on and nobody left, arm
    /// the exit timer.
    pub fn detach(self: &Arc<Self>) {
        self.attach_gen.fetch_add(1, Ordering::SeqCst);
        let left = self
            .attached
            .fetch_sub(1, Ordering::SeqCst)
            .saturating_sub(1);
        if left == 0 {
            self.arm_exit_timer();
        }
    }

    fn arm_exit_timer(self: &Arc<Self>) {
        let Some(d) = self.opts.exit_unattached else {
            return;
        };
        if self.persist.load(Ordering::Relaxed) {
            return;
        }
        let st = self.clone();
        let armed_at = self.attach_gen.load(Ordering::SeqCst);
        tokio::spawn(async move {
            tokio::time::sleep(d).await;
            if st.attach_gen.load(Ordering::SeqCst) == armed_at
                && st.attached.load(Ordering::SeqCst) == 0
                && !st.persist.load(Ordering::Relaxed)
            {
                tracing::info!("no client attached for {}s, exiting", d.as_secs());
                st.shutdown.notify_one();
            }
        });
    }

    /// The interval before the next tick: the attached rate while someone is attached, the
    /// unattached rate otherwise, and at least twice the last tick when it overran.
    pub fn next_interval(&self) -> Duration {
        let engine = self.engine();
        let cfg = &engine.config;
        let base = if self.attached.load(Ordering::Relaxed) > 0 {
            cfg.defaults.refresh_secs.max(1)
        } else {
            cfg.server.unattached_refresh_secs.max(1)
        };
        let base = Duration::from_secs(base);
        let last = Duration::from_millis(self.last_ms.load(Ordering::Relaxed));
        if last > base {
            tracing::warn!(
                "snapshot took {} ms, longer than the {} s interval; sleeping {} ms",
                last.as_millis(),
                base.as_secs(),
                (last * 2).as_millis()
            );
            last * 2
        } else {
            base
        }
    }
}

/// Run the server in this process until a signal, `fleet server kill`, or exit-unattached.
pub async fn run(cfg: Config, opts: Opts) -> Result<()> {
    let listener = match tokio::net::TcpListener::bind(opts.bind).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            if let Some(d) = discovery::read() {
                if client::health_at(&d.url).await.is_some() {
                    bail!(
                        "a fleet server is already running (pid {}, {}) at {}; detach from \
                         it with the detach key, or run: fleet server kill",
                        d.pid,
                        d.started_by.label(),
                        d.url
                    );
                }
            }
            bail!(
                "listen {} is busy (not a fleet server); set server.listen in init.lua",
                opts.bind
            );
        }
        Err(e) => return Err(e).with_context(|| format!("listen {}", opts.bind)),
    };
    let addr = listener.local_addr()?;
    if !addr.ip().is_loopback() {
        eprintln!(
            "fleet server: listening on {addr}: traffic is unencrypted and anyone who \
             reaches this address with the token can read your fleet. Prefer an ssh tunnel."
        );
    }
    let url = format!("http://{addr}");
    let token = discovery::load_or_create_token()?;
    let now = Utc::now();
    let (latest, _) = watch::channel(None);
    let (published, _) = watch::channel(None);
    let (events, _) = broadcast::channel(64);
    let stamp = opts.config_path.as_deref().map(ConfigStamp::of);
    let state = Arc::new(State {
        engine: RwLock::new(Arc::new(Engine::new(cfg))),
        config_stamp: Mutex::new(stamp),
        config_loaded_at: Mutex::new(now),
        config_error: Mutex::new(None),
        latest,
        published,
        review_details: crate::reviews::DetailCache::default(),
        events,
        attached: AtomicUsize::new(0),
        attach_gen: AtomicU64::new(0),
        persist: AtomicBool::new(opts.exit_unattached.is_none()),
        last_ms: AtomicU64::new(0),
        served: AtomicU64::new(0),
        started_at: now,
        opts: opts.clone(),
        url: url.clone(),
        token,
        plans: Default::default(),
        chats: Default::default(),
        idempotency: Default::default(),
        wake: Notify::new(),
        shutdown: Notify::new(),
        creds_warnings: Mutex::new(vec![]),
    });
    discovery::write(&discovery::Discovery {
        url: url.clone(),
        pid: std::process::id(),
        version: VERSION.into(),
        build: build_id().into(),
        started_by: opts.started_by,
        started_at: now,
    })?;
    tracing::info!(
        "fleet server {VERSION} listening on {url} ({})",
        opts.started_by.label()
    );

    // A forked server nobody attaches to (the TUI died first) must still go away.
    state.arm_exit_timer();

    let looper = {
        let st = state.clone();
        tokio::spawn(async move {
            // The first tick, and the first after a reload (a new Engine), wait for the forge:
            // a cold Engine would otherwise serve a snapshot without reviews until next tick.
            let mut cold = true;
            // Renames agents asked for inside sandboxes, applied once each.
            let mut renamed: std::collections::HashSet<(String, String)> = Default::default();
            // Agents being stopped for `server.stop_agents_after_hours`, by agent id.
            let stopping: Arc<std::sync::Mutex<std::collections::HashSet<String>>> =
                Default::default();
            loop {
                let cold_now = st.reload_config_if_changed() || std::mem::take(&mut cold);
                let t0 = Instant::now();
                let mut f = st.engine().snapshot(cold_now).await;
                f.warnings
                    .extend(st.creds_warnings.lock().expect("lock").iter().cloned());
                for (ws, old, new) in crate::cmd::rename::requested_renames(&f) {
                    if !renamed.insert((ws, new.clone())) {
                        continue;
                    }
                    let cfg = st.engine().config.clone();
                    tokio::spawn(async move {
                        let quiet = crate::cmd::quiet();
                        match crate::cmd::rename::rename(&cfg, &old, &new, &quiet).await {
                            Ok(_) => {
                                tracing::info!("renamed {old} to {new} (asked in its sandbox)")
                            }
                            Err(e) => tracing::warn!(
                                "rename {old} to {new} (asked in its sandbox): {e:#}"
                            ),
                        }
                    });
                }
                // Agents left idle or waiting on you: stop them to free their memory (their
                // conversations stay). One stop in flight per agent; a failed one retries.
                let limit = st.engine().config.server.stop_agents_after_hours;
                for d in crate::cmd::idle::due_in(&f, limit, chrono::Utc::now()) {
                    if !stopping.lock().expect("lock").insert(d.agent_id.clone()) {
                        continue;
                    }
                    let engine = st.engine();
                    let stopping = stopping.clone();
                    tokio::spawn(async move {
                        let quiet = crate::cmd::quiet();
                        let r = match crate::address::Address::parse(&d.address) {
                            Ok(a) => {
                                crate::cmd::task::stop_with(&engine, &a, Some(d.activity), &quiet)
                                    .await
                            }
                            Err(e) => Err(e),
                        };
                        match r {
                            Ok(()) => tracing::info!("{}", crate::cmd::idle::describe(&d)),
                            Err(e) => tracing::warn!("stop {} (left idle): {e:#}", d.address),
                        }
                        stopping.lock().expect("lock").remove(&d.agent_id);
                    });
                }
                let ms = t0.elapsed().as_millis() as u64;
                st.last_ms.store(ms.max(1), Ordering::Relaxed);
                if st.opts.verbose {
                    tracing::info!(
                        "tick: {} ms, {} rows, {} attached",
                        ms,
                        f.overview.len(),
                        st.attached.load(Ordering::Relaxed)
                    );
                }
                let taken_at = f.taken_at;
                let p = Published::of(&f);
                let resources = p.changed_since(st.published.borrow().as_deref());
                st.latest.send_replace(Some(Arc::new(f)));
                st.published.send_replace(Some(Arc::new(p)));
                let _ = st.events.send(Event::Changed {
                    taken_at,
                    resources,
                });
                let wait = st.next_interval();
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    _ = st.wake.notified() => {}
                }
            }
        })
    };

    // Credentials: re-read every `server.credentials_secs` and push what changed to running
    // cloud machines, so a token the laptop renewed reaches agents without an attach.
    let creds = {
        let st = state.clone();
        tokio::spawn(async move {
            let mut last = crate::cmd::creds::LastPushed::default();
            loop {
                let secs = st.engine().config.server.credentials_secs;
                if secs == 0 {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    continue;
                }
                tokio::time::sleep(Duration::from_secs(secs)).await;
                let cfg = st.engine().config.clone();
                let mut warnings = vec![];
                for p in crate::cmd::creds::refresh(&cfg, &mut last).await {
                    match p.result {
                        Ok(r) => tracing::info!("credentials on {}: {}", p.machine, r.label()),
                        Err(e) => {
                            tracing::warn!("credentials on {}: {e}", p.machine);
                            warnings.push(format!("credentials not pushed to {}: {e}", p.machine));
                        }
                    }
                }
                *st.creds_warnings.lock().expect("lock") = warnings;
            }
        })
    };

    let app = api::router(state.clone());
    let serve = axum::serve(listener, app);
    let result = tokio::select! {
        r = serve => r.map_err(Into::into),
        _ = state.shutdown.notified() => Ok(()),
        _ = signals() => { tracing::info!("signal, exiting"); Ok(()) }
    };
    looper.abort();
    creds.abort();
    discovery::remove();
    result
}

async fn signals() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
        // A forked server must outlive the terminal that forked it.
        let mut hup = signal(SignalKind::hangup()).expect("SIGHUP handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
            _ = async { loop { hup.recv().await; } } => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

/// Fork a server into the background, the way `tmux` forks its server: this binary with
/// `server start --foreground`, its own session, stdio to `server.log`. Returns the pid.
pub fn fork(
    config_path: Option<&Path>,
    started_by: StartedBy,
    exit_unattached: Option<Duration>,
    bind: Option<&str>,
) -> Result<u32> {
    let exe = std::env::current_exe().context("current_exe")?;
    let log_path = discovery::log_path();
    if let Some(dir) = log_path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .with_context(|| format!("open {}", log_path.display()))?;
    let mut cmd = std::process::Command::new(exe);
    if let Some(p) = config_path {
        cmd.arg("--config").arg(p);
    }
    cmd.args(["server", "start", "--foreground"]);
    if let Some(d) = exit_unattached {
        cmd.arg("--exit-unattached").arg(d.as_secs().to_string());
    }
    if let StartedBy::Tui { pid } = started_by {
        cmd.arg("--forked-by").arg(pid.to_string());
    }
    if let Some(b) = bind {
        cmd.arg("--bind").arg(b);
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid only changes this child's session; nothing else runs in it yet.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    let child = cmd.spawn().context("spawn fleet server")?;
    Ok(child.id())
}

/// What the server compares to notice a config change: `(path, modified, size)` of every
/// file under the config file's folder (the entry file, everything it `require`s, files it
/// `read`s), sorted. Hidden entries are skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigStamp(Vec<(PathBuf, Option<SystemTime>, u64)>);

impl ConfigStamp {
    pub fn of(config_path: &Path) -> Self {
        let mut v = vec![];
        if let Some(dir) = config_path.parent() {
            collect_files(dir, 0, &mut v);
        }
        // The entry file itself, also when it lives outside a folder walk (e.g. `--config x.lua`).
        if !v.iter().any(|(p, _, _)| p == config_path) {
            if let Ok(m) = std::fs::metadata(config_path) {
                v.push((config_path.to_path_buf(), m.modified().ok(), m.len()));
            }
        }
        v.sort();
        Self(v)
    }
}

fn collect_files(dir: &Path, depth: usize, out: &mut Vec<(PathBuf, Option<SystemTime>, u64)>) {
    if depth > 8 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            collect_files(&p, depth + 1, out);
        } else if let Ok(m) = std::fs::metadata(&p) {
            if m.is_file() {
                out.push((p, m.modified().ok(), m.len()));
            }
        }
    }
}

/// Parse `server.listen`.
pub fn parse_listen(s: &str) -> Result<SocketAddr> {
    s.parse()
        .with_context(|| format!("server.listen {s:?} is not host:port"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(attached: usize, last_ms: u64) -> State {
        let cfg = Config::from_lua(
            r#"return {
                defaults = { agent = "opencode", refresh_secs = 5 },
                agents = { opencode = { harness = "opencode" } },
                server = { unattached_refresh_secs = 30 },
            }"#,
            "test.lua",
        )
        .unwrap();
        State {
            engine: RwLock::new(Arc::new(Engine::new(cfg))),
            config_stamp: Mutex::new(None),
            config_loaded_at: Mutex::new(Utc::now()),
            config_error: Mutex::new(None),
            latest: watch::channel(None).0,
            published: watch::channel(None).0,
            review_details: crate::reviews::DetailCache::default(),
            events: broadcast::channel(1).0,
            attached: AtomicUsize::new(attached),
            attach_gen: AtomicU64::new(0),
            persist: AtomicBool::new(true),
            last_ms: AtomicU64::new(last_ms),
            served: AtomicU64::new(0),
            started_at: Utc::now(),
            opts: Opts {
                bind: "127.0.0.1:0".parse().unwrap(),
                exit_unattached: None,
                started_by: StartedBy::Hand,
                verbose: false,
                config_path: None,
            },
            url: String::new(),
            token: String::new(),
            plans: Default::default(),
            chats: Default::default(),
            idempotency: Default::default(),
            wake: Notify::new(),
            shutdown: Notify::new(),
            creds_warnings: Mutex::new(vec![]),
        }
    }

    #[test]
    fn interval_attached_unattached_and_overrun() {
        assert_eq!(state(1, 3600).next_interval(), Duration::from_secs(5));
        assert_eq!(state(0, 3600).next_interval(), Duration::from_secs(30));
        // A tick longer than the interval doubles into the next sleep.
        assert_eq!(state(1, 8000).next_interval(), Duration::from_secs(16));
        assert_eq!(state(0, 8000).next_interval(), Duration::from_secs(30));
    }

    #[test]
    fn config_stamp_sees_nested_files_and_skips_hidden() {
        let d = std::env::temp_dir().join(format!("fleet-stamp-{}", std::process::id()));
        std::fs::create_dir_all(d.join("agents")).unwrap();
        std::fs::create_dir_all(d.join(".git")).unwrap();
        let entry = d.join("init.lua");
        std::fs::write(&entry, "return {}").unwrap();
        std::fs::write(d.join("agents/mod.lua"), "return {}").unwrap();
        let a = ConfigStamp::of(&entry);
        assert_eq!(a, ConfigStamp::of(&entry), "nothing changed");
        std::fs::write(d.join(".git/x"), "noise").unwrap();
        assert_eq!(a, ConfigStamp::of(&entry), "hidden entries are ignored");
        std::fs::write(d.join("agents/mod.lua"), "return { x = 1 }").unwrap();
        assert_ne!(a, ConfigStamp::of(&entry), "a required file changed");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
