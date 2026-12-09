//! Run every collector, join, return a `Fleet`. Reviews are cached for `review_ttl_secs`
//! and refreshed in the background so the UI never waits on the forge.

use crate::agents::{self, AgentAdapter, DiscoverCtx};
use crate::config::Config;
use crate::join::{self, Inputs};
use crate::model::{Fleet, ReviewRow, WorktreeRow};
use crate::procs::{canon, canon_keep_leaf, ProcTable};
use crate::registry::Registry;
use crate::reviews::{self, ReviewAdapter};
use crate::tmux;
use crate::worktrees::git;
use anyhow::Result;
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

struct ReviewCache {
    rows: Vec<ReviewRow>,
    fetched_at: Option<DateTime<Utc>>,
    fetched_instant: Option<Instant>,
    in_flight: bool,
    last_error: Option<String>,
}

/// Machines from every provider, refreshed at most every [`REMOTE_TTL`] (a provider list is
/// an HTTP call; it never wakes a machine).
#[derive(Default)]
struct RemoteCache {
    at: Option<Instant>,
    machines: Vec<crate::model::MachineView>,
    warnings: Vec<String>,
}

const REMOTE_TTL: Duration = Duration::from_secs(10);

/// `(source, branch)` -> when looked up, and the merged review found (if any).
type MergedCache = HashMap<(String, String), (Instant, Option<ReviewRow>)>;

pub struct Engine {
    pub config: Config,
    agent_adapters: Vec<Box<dyn AgentAdapter>>,
    review_adapters: Vec<Box<dyn ReviewAdapter>>,
    reviews: Arc<Mutex<ReviewCache>>,
    merged: Arc<Mutex<MergedCache>>,
    remote: Arc<Mutex<RemoteCache>>,
    /// Look up a merged review per worktree branch (one forge call each, cached for
    /// `review_ttl_secs`). On for the TUI (in the background) and for the one-shot commands
    /// that show gc verdicts (`worktree list`, `worktree gc`); off for the rest of the CLI,
    /// whose process-local cache would be empty on every run (`fleet status` in a status bar).
    merged_lookups: bool,
}

impl Engine {
    pub fn new(config: Config) -> Self {
        let agent_adapters = agents::adapters(&config);
        let mut sources: Vec<String> = config
            .projects
            .iter()
            .filter_map(|r| r.reviews.clone())
            .collect();
        sources.sort();
        sources.dedup();
        let review_adapters = sources
            .iter()
            .filter_map(|s| reviews::adapter_for(s).ok())
            .collect();
        Self {
            config,
            agent_adapters,
            review_adapters,
            reviews: Arc::new(Mutex::new(ReviewCache {
                rows: vec![],
                fetched_at: None,
                fetched_instant: None,
                in_flight: false,
                last_error: None,
            })),
            merged: Arc::new(Mutex::new(HashMap::new())),
            remote: Arc::new(Mutex::new(RemoteCache::default())),
            merged_lookups: true,
        }
    }

    /// See [`Engine::merged_lookups`](Self).
    pub fn merged_lookups(mut self, on: bool) -> Self {
        self.merged_lookups = on;
        self
    }

    pub fn review_adapter(&self, source: &str) -> Option<&dyn ReviewAdapter> {
        self.review_adapters
            .iter()
            .find(|a| a.source() == source)
            .map(|b| b.as_ref())
    }

    /// An adapter configured for one resolved agent (its bin / args / model), for launches.
    /// Discovery uses the per-harness adapters in `agent_adapters`.
    pub fn adapter_for_agent(
        &self,
        agent: &crate::config::ResolvedAgent,
    ) -> Option<Box<dyn AgentAdapter>> {
        agents::adapter_for(&agent.harness, crate::config::AgentConfig::from(agent))
    }

    pub fn agent_adapter(&self, name: &str) -> Option<&dyn AgentAdapter> {
        self.agent_adapters
            .iter()
            .find(|a| a.name() == name)
            .map(|b| b.as_ref())
    }

    pub fn agent_adapters(&self) -> &[Box<dyn AgentAdapter>] {
        &self.agent_adapters
    }

    /// Every pid that belongs to an enabled adapter.
    fn agent_pids(&self, procs: &ProcTable) -> Vec<u32> {
        let mut v: Vec<u32> = self
            .agent_adapters
            .iter()
            .flat_map(|a| {
                a.process_names()
                    .iter()
                    .flat_map(|n| procs.named(n).into_iter().map(|p| p.pid))
                    .collect::<Vec<_>>()
            })
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// Registry facts: `pid -> port` for fleet-started agents (matched by the port being
    /// alive in that process) and `old path -> current path` for renamed tasks.
    fn registry_ctx(
        &self,
        ports: &HashMap<u32, Vec<u16>>,
    ) -> (HashMap<u32, u16>, HashMap<PathBuf, PathBuf>) {
        let mut map = HashMap::new();
        let mut aliases = HashMap::new();
        let Ok(reg) = Registry::open() else {
            return (map, aliases);
        };
        let Ok(tasks) = reg.local_tasks() else {
            return (map, aliases);
        };
        for t in tasks {
            if let Some(port) = t.port {
                if let Some((pid, _)) = ports.iter().find(|(_, ps)| ps.contains(&port)) {
                    map.insert(*pid, port);
                }
            }
            let cur = canon(&t.path);
            for old in &t.old_paths {
                aliases.insert(canon_keep_leaf(old), cur.clone());
            }
        }
        (map, aliases)
    }

    /// One full snapshot. Never fails on a collector problem: it reports it in `warnings`.
    pub async fn snapshot(&self, wait_for_reviews: bool) -> Fleet {
        let mut warnings = vec![];
        let procs = tokio::task::spawn_blocking(ProcTable::snapshot).await.ok();

        // Panes are needed both by the join and (as title hints) by the agent adapters.
        let panes_for_hints = tmux::list_panes().await.unwrap_or_default();
        let panes_f = async { Ok::<_, anyhow::Error>(panes_for_hints.clone()) };
        let worktrees_f = async {
            let mut all: Vec<WorktreeRow> = vec![];
            let mut errs = vec![];
            for repo in &self.config.projects {
                match git::worktrees(repo).await {
                    Ok(v) => all.extend(v),
                    Err(e) => errs.push(format!("{}: {e}", repo.name)),
                }
            }
            (all, errs)
        };
        let agents_f = async {
            let mut all = vec![];
            let mut errs = vec![];
            if let Some(p) = procs.as_ref() {
                let pids = self.agent_pids(p);
                // Listening ports of each agent pid and its descendants (Claude/Codex run
                // Plannotator as a hook child), keyed by the agent pid.
                let mut fam: Vec<(u32, Vec<u32>)> =
                    pids.iter().map(|&pid| (pid, p.descendants(pid))).collect();
                let all_pids: Vec<u32> = fam.iter().flat_map(|(_, d)| d.iter().copied()).collect();
                let raw = agents::opencode::plannotator::listening_ports(&all_pids).await;
                let mut ports: HashMap<u32, Vec<u16>> = HashMap::new();
                for (pid, d) in fam.drain(..) {
                    let mut v: Vec<u16> = d
                        .iter()
                        .flat_map(|x| raw.get(x).cloned().unwrap_or_default())
                        .collect();
                    v.sort();
                    v.dedup();
                    ports.insert(pid, v);
                }
                let (known_ports, path_aliases) = self.registry_ctx(&ports);
                let title_hints = title_hints(p, &pids, &panes_for_hints);
                let states = agents::state_file::read_all(p);
                let ctx = DiscoverCtx {
                    known_ports,
                    title_hints,
                    path_aliases,
                    states,
                    ports,
                };
                for a in &self.agent_adapters {
                    match a.discover(p, &ctx).await {
                        Ok(v) => all.extend(v),
                        Err(e) => errs.push(format!("{}: {e}", a.name())),
                    }
                }
            }
            (all, errs)
        };
        let reviews_f = self.reviews_cached(wait_for_reviews);

        let (
            panes,
            (mut worktrees, wt_errs),
            (mut agents, ag_errs),
            (reviews, fetched_at, rv_err),
            (machines, remote_tasks, rm_errs),
        ) = tokio::join!(
            panes_f,
            worktrees_f,
            agents_f,
            reviews_f,
            self.remote_cached()
        );
        // Remote tasks become ordinary rows tagged with their machine.
        let rows: Vec<crate::machines::MachineRow> =
            machines.iter().map(|m| m.row.clone()).collect();
        let (r_agents, r_worktrees, remote_ws) =
            crate::machines::state::remote_rows(&remote_tasks, &rows);
        agents.extend(r_agents);
        worktrees.extend(r_worktrees);
        warnings.extend(rm_errs);

        let panes = match panes {
            Ok(p) => p,
            Err(e) => {
                warnings.push(format!("tmux: {e}"));
                vec![]
            }
        };
        warnings.extend(wt_errs);
        warnings.extend(ag_errs);
        if let Some(e) = rv_err {
            warnings.push(format!("reviews: {e}"));
        }

        let repo_sources: HashMap<String, String> = self
            .config
            .projects
            .iter()
            .filter_map(|r| r.reviews.clone().map(|s| (r.name.clone(), s)))
            .collect();
        // Local branches without an open review: was it merged? (gc needs to know.)
        let wanted: Vec<(String, String)> = if self.merged_lookups {
            worktrees
                .iter()
                .filter(|w| !w.is_main)
                .filter_map(|w| Some((repo_sources.get(&w.repo)?.clone(), w.branch.clone()?)))
                .filter(|(src, b)| {
                    !reviews
                        .iter()
                        .any(|r| r.source == *src && r.source_branch == *b)
                })
                .collect()
        } else {
            vec![]
        };
        let merged = self.merged_cached(wanted, wait_for_reviews).await;
        let merged = self.related_merged(merged, &worktrees, &repo_sources).await;
        let mut fleet = join::join(Inputs {
            panes,
            agents,
            worktrees,
            reviews,
            merged,
            procs: procs.as_ref(),
            repo_sources,
        });
        fleet.reviews_fetched_at = fetched_at;
        fleet.machines = machines;
        fleet.remote_ws = remote_ws;
        match Registry::open() {
            Ok(reg) => {
                let rec = crate::taskview::Records::load(&reg);
                for (agent, conv) in crate::taskview::build(&mut fleet, &rec) {
                    reg.set_conversation(&agent, &conv).ok();
                }
                fleet.tasks = briefs(&fleet.task_views);
                match reg.project_order() {
                    Ok(p) => fleet.projects = p,
                    Err(e) => warnings.push(format!("project order: {e:#}")),
                }
            }
            Err(e) => warnings.push(format!("registry: {e:#}")),
        }
        fleet.warnings = warnings;
        fleet
    }

    /// Machines of every profile (cached [`REMOTE_TTL`]) and the open remote tasks. Cloud
    /// providers are listed only when a cloud profile is configured.
    async fn remote_cached(
        &self,
    ) -> (
        Vec<crate::model::MachineView>,
        Vec<crate::registry::Task>,
        Vec<String>,
    ) {
        let tasks: Vec<crate::registry::Task> = Registry::open()
            .and_then(|r| r.open_tasks())
            .unwrap_or_default()
            .into_iter()
            .filter(|t| t.is_remote())
            .collect();
        let mut c = self.remote.lock().await;
        if c.at.map(|t| t.elapsed() > REMOTE_TTL).unwrap_or(true) {
            let (m, w) = crate::cmd::machine::list(&self.config).await;
            c.machines = m;
            c.warnings = w;
            c.at = Some(Instant::now());
        }
        (c.machines.clone(), tasks, c.warnings.clone())
    }

    /// Forget the cached machine list (after a machine action), so the next snapshot asks.
    pub async fn refresh_machines(&self) {
        self.remote.lock().await.at = None;
    }

    /// Returns the cached reviews, kicking off a background refresh when stale. With
    /// `wait` the first fetch is awaited (one-shot CLI commands).
    async fn reviews_cached(
        &self,
        wait: bool,
    ) -> (Vec<ReviewRow>, Option<DateTime<Utc>>, Option<String>) {
        let ttl = Duration::from_secs(self.config.defaults.review_ttl_secs);
        let stale = {
            let c = self.reviews.lock().await;
            c.fetched_instant.map(|t| t.elapsed() > ttl).unwrap_or(true) && !c.in_flight
        };
        if stale {
            if wait || self.reviews.lock().await.fetched_instant.is_none() && wait {
                self.fetch_reviews().await;
            } else {
                self.spawn_fetch();
            }
        }
        let c = self.reviews.lock().await;
        (c.rows.clone(), c.fetched_at, c.last_error.clone())
    }

    pub fn spawn_fetch(&self) {
        // Adapters are not `'static`; rebuild them for the background task from config.
        let sources: Vec<String> = self
            .review_adapters
            .iter()
            .map(|a| a.source().to_string())
            .collect();
        let cache = self.reviews.clone();
        tokio::spawn(async move {
            {
                let mut c = cache.lock().await;
                if c.in_flight {
                    return;
                }
                c.in_flight = true;
            }
            let adapters: Vec<Box<dyn ReviewAdapter>> = sources
                .iter()
                .filter_map(|s| reviews::adapter_for(s).ok())
                .collect();
            let (rows, err) = fetch_all(&adapters).await;
            let mut c = cache.lock().await;
            if let Some(r) = rows {
                c.rows = r;
                c.fetched_at = Some(Utc::now());
                c.fetched_instant = Some(Instant::now());
            }
            c.last_error = err;
            c.in_flight = false;
        });
    }

    async fn fetch_reviews(&self) {
        {
            let mut c = self.reviews.lock().await;
            if c.in_flight {
                return;
            }
            c.in_flight = true;
        }
        let (rows, err) = fetch_all(&self.review_adapters).await;
        let mut c = self.reviews.lock().await;
        if let Some(r) = rows {
            c.rows = r;
            c.fetched_at = Some(Utc::now());
            c.fetched_instant = Some(Instant::now());
        }
        c.last_error = err;
        c.in_flight = false;
    }

    /// Merged reviews for `(source, branch)` pairs from the cache; stale or missing entries
    /// are looked up in the background (awaited when `wait`, for one-shot CLI commands).
    async fn merged_cached(&self, wanted: Vec<(String, String)>, wait: bool) -> Vec<ReviewRow> {
        let ttl = Duration::from_secs(self.config.defaults.review_ttl_secs);
        let stale: Vec<(String, String)> = {
            let c = self.merged.lock().await;
            wanted
                .iter()
                .filter(|k| c.get(*k).map(|(t, _)| t.elapsed() > ttl).unwrap_or(true))
                .cloned()
                .collect()
        };
        if !stale.is_empty() {
            let cache = self.merged.clone();
            let job = async move {
                {
                    // Claim the keys so concurrent snapshots do not look them up again.
                    let mut c = cache.lock().await;
                    for k in &stale {
                        let prev = c.get(k).and_then(|(_, r)| r.clone());
                        c.insert(k.clone(), (Instant::now(), prev));
                    }
                }
                let lookups = stale.iter().map(|(src, b)| async move {
                    let r = match reviews::adapter_for(src) {
                        Ok(a) => a.merged_for_branch(b).await,
                        Err(e) => Err(e),
                    };
                    ((src.clone(), b.clone()), r)
                });
                for (k, r) in futures::future::join_all(lookups).await {
                    let mut c = cache.lock().await;
                    // On an error keep the old answer; it is retried after the TTL.
                    if let Ok(v) = r {
                        c.insert(k, (Instant::now(), v));
                    }
                }
            };
            if wait {
                job.await;
            } else {
                tokio::spawn(job);
            }
        }
        let c = self.merged.lock().await;
        wanted
            .iter()
            .filter_map(|k| c.get(k).and_then(|(_, r)| r.clone()))
            .collect()
    }

    /// Keep a merged review only when its head is on the local branch of the same name
    /// (ancestor of, or equal to, its tip). Branch names are reused; an old merged PR of
    /// `fix/typo` says nothing about today's `fix/typo`.
    async fn related_merged(
        &self,
        merged: Vec<ReviewRow>,
        worktrees: &[WorktreeRow],
        repo_sources: &HashMap<String, String>,
    ) -> Vec<ReviewRow> {
        let checks = merged.into_iter().map(|r| async move {
            let repo = worktrees
                .iter()
                .filter(|w| {
                    !w.is_main
                        && w.branch.as_deref() == Some(r.source_branch.as_str())
                        && repo_sources.get(&w.repo) == Some(&r.source)
                })
                .find_map(|w| self.config.project(&w.repo).map(|p| p.repo.clone()))?;
            let tip = format!("refs/heads/{}", r.source_branch);
            git::is_ancestor(&repo, &r.head_sha, &tip)
                .await
                .then_some(r)
        });
        futures::future::join_all(checks)
            .await
            .into_iter()
            .flatten()
            .collect()
    }

    /// A live lookup (no cache) of the merged review of `branch` in `source`.
    pub async fn merged_review(&self, source: &str, branch: &str) -> Result<Option<ReviewRow>> {
        let r = reviews::adapter_for(source)?
            .merged_for_branch(branch)
            .await?;
        self.merged.lock().await.insert(
            (source.to_string(), branch.to_string()),
            (Instant::now(), r.clone()),
        );
        Ok(r)
    }

    /// Force a refresh now (key `R`).
    pub async fn refresh_reviews(&self) {
        self.reviews.lock().await.fetched_instant = None;
        self.merged.lock().await.clear();
        self.fetch_reviews().await;
    }
}

/// One [`TaskBrief`](crate::model::TaskBrief) per fleet workspace (the older views' list).
pub fn briefs(views: &[crate::model::TaskView]) -> Vec<crate::model::TaskBrief> {
    views
        .iter()
        .filter(|t| !t.untracked)
        .flat_map(|t| {
            t.workspaces.iter().map(move |w| crate::model::TaskBrief {
                slug: t.name.clone(),
                preset: t.preset.clone(),
                machine: w.machine.clone(),
                machine_id: w.machine_id.clone(),
                path: w.path.clone(),
                tmux_session: w.host.clone(),
                created_at: t.created_at,
                workspace: w.name.clone(),
                address: w.address.clone(),
            })
        })
        .collect()
}

/// `pid -> pane title` for every agent process whose ancestor is a tmux pane shell.
fn title_hints(
    procs: &ProcTable,
    pids: &[u32],
    panes: &[crate::model::PaneRow],
) -> HashMap<u32, String> {
    let by_pid: HashMap<u32, usize> = panes.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    let mut out = HashMap::new();
    for &pid in pids {
        if let Some(i) = procs.ancestor_in(pid, &by_pid) {
            out.insert(pid, panes[i].title.clone());
        }
    }
    out
}

async fn fetch_all(
    adapters: &[Box<dyn ReviewAdapter>],
) -> (Option<Vec<ReviewRow>>, Option<String>) {
    if adapters.is_empty() {
        return (Some(vec![]), None);
    }
    let results = futures::future::join_all(adapters.iter().map(|a| a.open_reviews())).await;
    let mut rows = vec![];
    let mut errs = vec![];
    let mut any_ok = false;
    for (a, r) in adapters.iter().zip(results) {
        match r {
            Ok(v) => {
                any_ok = true;
                rows.extend(v)
            }
            Err(e) => errs.push(format!("{}: {e}", a.source())),
        }
    }
    // Newest MR/PR first (by number within a source); `fleet review list` prints this order.
    rows.sort_by(|a, b| a.source.cmp(&b.source).then(b.id.cmp(&a.id)));
    let err = if errs.is_empty() {
        None
    } else {
        Some(errs.join("; "))
    };
    (if any_ok { Some(rows) } else { None }, err)
}

/// Convenience for one-shot commands.
pub async fn once(config: Config) -> Result<Fleet> {
    Ok(Engine::new(config)
        .merged_lookups(false)
        .snapshot(true)
        .await)
}
