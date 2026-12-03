//! The fleet server: one background process per machine that runs the snapshot loop, keeps
//! the Engine caches warm and serves the latest [`Fleet`] over HTTP (JSON + Server-Sent
//! Events, bearer token). The TUI and the read-only CLI are its clients.
//!
//! Its lifecycle copies tmux's server: `fleet` forks one when none runs and attaches; a server
//! forked that way exits `exit_unattached` after its last client leaves (tmux's
//! `exit-unattached`); `POST /v1/persist` turns that off (what detach does); `fleet server
//! start` runs a persistent one; `fleet server kill` ends it.
//!
//! Only reads go over the wire. Writes (start, send, stop, close) stay in the client process
//! and show up in the next snapshot.

pub mod api;
pub mod client;
pub mod discovery;

use crate::config::Config;
use crate::model::Fleet;
use crate::snapshot::Engine;
use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, watch, Notify};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Who started the server: a person (`fleet server start`) or a TUI that found none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
}

/// `GET /v1/health`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Health {
    pub version: String,
    pub pid: u32,
    pub url: String,
    pub started_at: DateTime<Utc>,
    pub started_by: StartedBy,
    pub exit_unattached_secs: Option<u64>,
    pub persist: bool,
    pub config_loaded_at: DateTime<Utc>,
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
    Snapshot { taken_at: Option<DateTime<Utc>> },
}

/// Everything the handlers and the loop share.
pub struct State {
    pub engine: Arc<Engine>,
    pub latest: watch::Sender<Option<Arc<Fleet>>>,
    pub events: broadcast::Sender<Event>,
    pub attached: AtomicUsize,
    pub persist: AtomicBool,
    pub last_ms: AtomicU64,
    pub served: AtomicU64,
    pub started_at: DateTime<Utc>,
    pub config_loaded_at: DateTime<Utc>,
    pub opts: Opts,
    pub url: String,
    pub token: String,
    /// Run a tick now (a client attached after idling).
    pub wake: Notify,
    /// Stop serving and exit.
    pub shutdown: Notify,
}

impl State {
    /// The Engine the loop snapshots with.
    pub fn engine(&self) -> Arc<Engine> {
        self.engine.clone()
    }

    pub fn health(&self) -> Health {
        let f = self.latest.borrow();
        Health {
            version: VERSION.into(),
            pid: std::process::id(),
            url: self.url.clone(),
            started_at: self.started_at,
            started_by: self.opts.started_by,
            exit_unattached_secs: self.opts.exit_unattached.map(|d| d.as_secs()),
            persist: self.persist.load(Ordering::Relaxed),
            config_loaded_at: self.config_loaded_at,
            last_snapshot_at: f.as_ref().and_then(|f| f.taken_at),
            last_snapshot_ms: match self.last_ms.load(Ordering::Relaxed) {
                0 => None,
                ms => Some(ms),
            },
            refresh_secs: self.engine.config.defaults.refresh_secs.max(1),
            unattached_refresh_secs: self.engine.config.server.unattached_refresh_secs.max(1),
            attached: self.attached.load(Ordering::Relaxed),
            served_requests: self.served.load(Ordering::Relaxed),
        }
    }

    /// A client opened `/v1/events`: count it and tick now (it was idling at the slow rate).
    pub fn attach(&self) {
        self.attached.fetch_add(1, Ordering::SeqCst);
        self.wake.notify_one();
    }

    /// A client's `/v1/events` stream ended. With exit-unattached on and nobody left, arm
    /// the exit timer.
    pub fn detach(self: &Arc<Self>) {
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
        tokio::spawn(async move {
            tokio::time::sleep(d).await;
            if st.attached.load(Ordering::SeqCst) == 0 && !st.persist.load(Ordering::Relaxed) {
                tracing::info!("no client attached for {}s, exiting", d.as_secs());
                st.shutdown.notify_one();
            }
        });
    }

    /// The interval before the next tick: the attached rate while someone is attached, the
    /// unattached rate otherwise, and at least twice the last tick when it overran.
    pub fn next_interval(&self) -> Duration {
        let cfg = &self.engine.config;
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
    let (events, _) = broadcast::channel(64);
    let state = Arc::new(State {
        engine: Arc::new(Engine::new(cfg)),
        latest,
        events,
        attached: AtomicUsize::new(0),
        persist: AtomicBool::new(opts.exit_unattached.is_none()),
        last_ms: AtomicU64::new(0),
        served: AtomicU64::new(0),
        started_at: now,
        config_loaded_at: now,
        opts: opts.clone(),
        url: url.clone(),
        token,
        wake: Notify::new(),
        shutdown: Notify::new(),
    });
    discovery::write(&discovery::Discovery {
        url: url.clone(),
        pid: std::process::id(),
        version: VERSION.into(),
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
            loop {
                let t0 = Instant::now();
                let f = st.engine.snapshot(false).await;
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
                st.latest.send_replace(Some(Arc::new(f)));
                let _ = st.events.send(Event::Snapshot { taken_at });
                let wait = st.next_interval();
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    _ = st.wake.notified() => {}
                }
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

/// Parse `server.listen`.
pub fn parse_listen(s: &str) -> Result<SocketAddr> {
    s.parse()
        .with_context(|| format!("server.listen {s:?} is not host:port"))
}
