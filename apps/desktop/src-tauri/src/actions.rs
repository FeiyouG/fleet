//! Every change the app makes, through the same `fleet-core` functions the TUI and the CLI
//! call (`crates/fleet/src/tui/app.rs`, `cli.rs`). Like them, a change acts on a fresh
//! in-process snapshot, never on what the server last served, and asks the server to tick
//! afterwards so the window shows the result at once.

use fleet_core::address::Address;
use fleet_core::cmd::{
    self, close, close_addr, gc, machine, remote_task, rename, review, send, start, task,
};
use fleet_core::config::Config;
use fleet_core::model::Fleet;
use fleet_core::{tmux, Engine};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::State;

type Res<T> = Result<T, String>;

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

fn config() -> Res<Config> {
    Config::load().map_err(err)
}

/// The snapshot writes act on (`cli.rs` `snapshot_local`).
async fn local_snapshot(cfg: &Config) -> Fleet {
    Engine::new(cfg.clone())
        .merged_lookups(false)
        .snapshot(true)
        .await
}

// ───────────────────────── what the dialogs offer ─────────────────────────

#[derive(Serialize)]
pub struct ProjectInfo {
    pub name: String,
    pub reviews: Option<String>,
    pub base: String,
}

#[derive(Serialize)]
pub struct TaskInfo {
    pub name: String,
    pub label: String,
    /// `project` or `review`.
    pub on: String,
}

#[derive(Serialize)]
pub struct ConfigInfo {
    pub projects: Vec<ProjectInfo>,
    pub agents: Vec<String>,
    pub default_agent: String,
    pub default_mode: String,
    pub machines: Vec<String>,
    pub default_machine: String,
    pub tasks: Vec<TaskInfo>,
    /// `defaults.preset`.
    pub default_preset: String,
    pub warnings: Vec<String>,
}

#[tauri::command]
pub async fn config_info() -> Res<ConfigInfo> {
    let cfg = config()?;
    let mut tasks: Vec<TaskInfo> = cfg
        .tasks
        .iter()
        .filter(|(_, t)| t.enabled.unwrap_or(true))
        .map(|(n, t)| TaskInfo {
            name: n.clone(),
            label: t.label.clone().unwrap_or_else(|| n.clone()),
            on: t.on.clone().unwrap_or_else(|| "project".into()),
        })
        .collect();
    let first = cfg.defaults.preset.clone();
    tasks.sort_by(|a, b| (a.name != first, &a.name).cmp(&(b.name != first, &b.name)));
    Ok(ConfigInfo {
        projects: cfg
            .projects
            .iter()
            .map(|p| ProjectInfo {
                name: p.name.clone(),
                reviews: p.reviews.clone(),
                base: p.base.clone(),
            })
            .collect(),
        agents: cfg.agents.keys().cloned().collect(),
        default_agent: cfg.defaults.agent.clone(),
        default_mode: cfg.defaults.mode.clone(),
        machines: cfg.machines.keys().cloned().collect(),
        default_machine: cfg.defaults.machine.clone(),
        tasks,
        default_preset: cfg.defaults.preset.clone(),
        warnings: cfg.warnings.clone(),
    })
}

/// Modes and models `agent` offers in `repo` (the Start dialog's pickers).
#[tauri::command]
pub async fn choices(repo: String, agent: String) -> Res<serde_json::Value> {
    let cfg = config()?;
    let dir = cfg
        .project(&repo)
        .ok_or_else(|| format!("repo `{repo}` is not in config"))?
        .repo
        .clone();
    let engine = Engine::new(cfg);
    let a = engine
        .agent_adapter(&agent)
        .ok_or_else(|| format!("agent `{agent}` is not enabled"))?;
    let c = a.choices(&dir).await.map_err(err)?;
    serde_json::to_value(c).map_err(|e| e.to_string())
}

// ───────────────────────── tasks and agents ─────────────────────────

#[derive(Deserialize)]
pub struct StartReq {
    pub repo: String,
    pub prompt: String,
    pub name: Option<String>,
    pub task: Option<String>,
    pub agent: Option<String>,
    pub mode: Option<String>,
    pub model: Option<String>,
    pub machine: Option<String>,
}

#[derive(Serialize)]
pub struct StartedInfo {
    pub slug: String,
    pub branch: String,
    pub path: PathBuf,
    pub tmux_session: String,
    pub machine: String,
}

#[tauri::command]
pub async fn start(req: StartReq) -> Res<StartedInfo> {
    let cfg = config()?;
    let engine = Engine::new(cfg).merged_lookups(false);
    let s = start::start(
        &engine,
        start::StartOpts {
            name: req.name.filter(|n| !n.trim().is_empty()),
            prompt: req.prompt,
            repo: req.repo,
            task: req.task,
            agent: req.agent,
            mode: req.mode,
            model: req.model,
            skills: None,
            base: None,
            left_pane: None,
            machine: req.machine,
            // The window shows it; nothing to attach a terminal to here.
            attach: false,
        },
        &cmd::quiet(),
    )
    .await
    .map_err(err)?;
    Ok(StartedInfo {
        slug: s.slug,
        branch: s.branch,
        path: s.path,
        tmux_session: s.tmux_session,
        machine: s.machine,
    })
}

/// Start a review agent on an MR/PR, or re-review the one already running.
#[tauri::command]
pub async fn review_start(id_or_url: String, repo: Option<String>) -> Res<String> {
    let cfg = config()?;
    let engine = Engine::new(cfg).merged_lookups(false);
    let out = review::start(
        &engine,
        review::ReviewOpts {
            id_or_url,
            task: None,
            agent: None,
            skills: None,
            repo,
            machine: None,
            attach: false,
        },
        &cmd::quiet(),
    )
    .await
    .map_err(err)?;
    Ok(match out {
        review::ReviewOutcome::Started { slug, .. } => format!("started {slug}"),
        review::ReviewOutcome::ReReviewed { slug, .. } => format!("re-review sent to {slug}"),
    })
}

#[tauri::command]
pub async fn send_message(
    name: String,
    text: String,
    mode: Option<String>,
    model: Option<String>,
) -> Res<()> {
    let cfg = config()?;
    if let Some(t) = remote_task::find(&name).map_err(err)? {
        let r = remote_task::reach(&cfg, t).map_err(err)?;
        return remote_task::send(&r, &text, mode.as_deref(), model.as_deref())
            .await
            .map_err(err);
    }
    let engine = Engine::new(cfg).merged_lookups(false);
    let f = engine.snapshot(false).await;
    let msg = fleet_core::agents::SendMsg { text, model, mode };
    send::send(&engine, &f, &name, &msg, &cmd::quiet())
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn stop(name: String) -> Res<()> {
    let cfg = config()?;
    let f = local_snapshot(&cfg).await;
    send::stop(&cfg, &f, &name).await.map_err(err)
}

#[tauri::command]
pub async fn rename_task(old: String, new: String) -> Res<String> {
    let cfg = config()?;
    let r = rename::rename(&cfg, &old, &new, &cmd::quiet())
        .await
        .map_err(err)?;
    Ok(r.slug)
}

/// A cloud plan link (`remote:<port>`) as a URL the window can load.
#[tauri::command]
pub async fn plan_url(task: String, url: String) -> Res<String> {
    let Some(port) = url
        .strip_prefix("remote:")
        .and_then(|p| p.parse::<u16>().ok())
    else {
        return Ok(url);
    };
    let cfg = config()?;
    let t = remote_task::find(&task)
        .map_err(err)?
        .ok_or_else(|| format!("no fleet task `{task}` for this cloud plan"))?;
    let r = remote_task::reach(&cfg, t).map_err(err)?;
    remote_task::plan_url(&r, port).await.map_err(err)
}

// ───────────────────────── close and gc ─────────────────────────

/// Plans shown in a dialog, kept until the user confirms them. Applying takes the plan the
/// user saw (not a new one), so close and gc's "changed since you confirmed" checks run
/// against what was on screen, as in the TUI. A token is used once.
#[derive(Default)]
pub struct Previews {
    next: AtomicU64,
    close: Mutex<HashMap<u64, Pending>>,
    gc: Mutex<HashMap<u64, gc::GcPlan>>,
    addr: Mutex<HashMap<u64, close_addr::AddrPlan>>,
}

enum Pending {
    Local {
        plan: Box<close::ClosePlan>,
        force: bool,
    },
    Remote {
        slug: String,
        force: bool,
    },
}

impl Previews {
    fn token(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }
    fn put_close(&self, p: Pending) -> u64 {
        let t = self.token();
        let mut m = self.close.lock().expect("previews");
        // Only the newest few dialogs matter; drop old unconfirmed ones.
        m.retain(|k, _| *k + 16 > t);
        m.insert(t, p);
        t
    }
    fn take_close(&self, t: u64) -> Res<Pending> {
        self.close
            .lock()
            .expect("previews")
            .remove(&t)
            .ok_or_else(|| EXPIRED.to_string())
    }
    fn put_gc(&self, p: gc::GcPlan) -> u64 {
        let t = self.token();
        let mut m = self.gc.lock().expect("previews");
        m.retain(|k, _| *k + 16 > t);
        m.insert(t, p);
        t
    }
    fn put_addr(&self, p: close_addr::AddrPlan) -> u64 {
        let t = self.token();
        let mut m = self.addr.lock().expect("previews");
        m.retain(|k, _| *k + 16 > t);
        m.insert(t, p);
        t
    }
    fn take_addr(&self, t: u64) -> Res<close_addr::AddrPlan> {
        self.addr
            .lock()
            .expect("previews")
            .remove(&t)
            .ok_or_else(|| EXPIRED.to_string())
    }
    fn take_gc(&self, t: u64) -> Res<gc::GcPlan> {
        self.gc
            .lock()
            .expect("previews")
            .remove(&t)
            .ok_or_else(|| EXPIRED.to_string())
    }
}

const EXPIRED: &str = "this preview expired; open it again";

#[derive(Serialize)]
pub struct ClosePreview {
    /// Pass it to `close_apply` to apply exactly this plan.
    pub token: u64,
    pub title: String,
    /// `(what, how to undo)` per step.
    pub steps: Vec<(String, String)>,
    pub notes: Vec<String>,
    /// What would be lost; non-empty and not forced = refused.
    pub blockers: Vec<String>,
    pub blocked: bool,
    pub refusal: Option<String>,
}

/// Plan closing `target`: a cloud task's slug, or a worktree's path (a path is never
/// ambiguous, unlike a folder name two projects can share).
#[tauri::command]
pub async fn close_plan(
    previews: State<'_, Previews>,
    target: String,
    force: bool,
) -> Res<ClosePreview> {
    let cfg = config()?;
    if let Some(t) = remote_task::find(&target).map_err(err)? {
        let r = remote_task::reach(&cfg, t).map_err(err)?;
        let what = if r.profile.per_task {
            format!(
                "delete machine {} with task {}",
                r.task.machine_id, r.task.slug
            )
        } else {
            format!(
                "remove task {} (session, worktree, branch) from machine {}",
                r.task.slug, r.task.machine_id
            )
        };
        let token = previews.put_close(Pending::Remote {
            slug: r.task.slug.clone(),
            force,
        });
        return Ok(ClosePreview {
            token,
            title: format!("close {}", r.task.slug),
            steps: vec![(what, "cannot be undone".into())],
            notes: vec![],
            blockers: vec![],
            blocked: false,
            refusal: None,
        });
    }
    let engine = Engine::new(cfg.clone()).merged_lookups(false);
    let f = engine.snapshot(true).await;
    let r = close::resolve(&f, &cfg, &target, None).await.map_err(err)?;
    let plan = close::plan(
        &close::gather(&r, &f).await.map_err(err)?,
        &close::CloseOpts { force },
    )
    .map_err(err)?;
    let preview = ClosePreview {
        token: 0,
        title: plan.header(),
        steps: plan.step_lines(),
        notes: plan.notes.clone(),
        blockers: plan.blocker_lines(20),
        blocked: plan.blocked(),
        refusal: plan.blocked().then(|| close::refusal(&plan)),
    };
    let token = previews.put_close(Pending::Local {
        plan: Box::new(plan),
        force,
    });
    Ok(ClosePreview { token, ..preview })
}

/// Apply the plan `close_plan` showed under `token`, on a fresh snapshot: anything that
/// changed since (an agent started, new commits) is refused, not acted on.
#[tauri::command]
pub async fn close_apply(previews: State<'_, Previews>, token: u64) -> Res<String> {
    let pending = previews.take_close(token)?;
    let cfg = config()?;
    match pending {
        Pending::Remote { slug, force } => {
            let t = remote_task::find(&slug)
                .map_err(err)?
                .ok_or_else(|| format!("{slug} is no longer an open task"))?;
            let r = remote_task::reach(&cfg, t).map_err(err)?;
            remote_task::close(&r, force, &cmd::quiet())
                .await
                .map_err(err)?;
            Ok(format!("closed {slug}"))
        }
        Pending::Local { plan, force } => {
            if plan.blocked() {
                return Err(close::refusal(&plan));
            }
            let fresh = Engine::new(cfg).merged_lookups(false).snapshot(false).await;
            let rep = close::apply_real(&plan, &fresh, &close::CloseOpts { force }, &cmd::quiet())
                .await
                .map_err(err)?;
            if !rep.ok() {
                return Err(rep.failure_lines().join("\n"));
            }
            Ok(format!("closed {}", plan.target.name))
        }
    }
}

#[derive(Serialize)]
pub struct GcPreview {
    pub token: u64,
    pub items: Vec<String>,
    pub blocked: Vec<(String, String)>,
}

#[tauri::command]
pub async fn gc_plan(previews: State<'_, Previews>) -> Res<GcPreview> {
    let cfg = config()?;
    let f = Engine::new(cfg.clone()).snapshot(true).await;
    let p = gc::plan(&f, &cfg).await;
    let items = p.txns.iter().map(gc::describe).collect();
    let blocked = p.blocked.clone();
    let token = previews.put_gc(p);
    Ok(GcPreview {
        token,
        items,
        blocked,
    })
}

/// Apply the gc plan shown under `token`; an item that changed since is skipped.
#[tauri::command]
pub async fn gc_apply(previews: State<'_, Previews>, token: u64) -> Res<Vec<String>> {
    let p = previews.take_gc(token)?;
    let cfg = config()?;
    let fresh = Engine::new(cfg.clone()).snapshot(true).await;
    let reports = gc::apply(&p, &fresh, &cfg, &cmd::quiet()).await;
    Ok(reports
        .iter()
        .filter(|r| !r.ok())
        .flat_map(|r| std::iter::once(format!("{}:", r.label)).chain(r.failure_lines()))
        .collect())
}

// ───────────────────────── git, tmux, machines ─────────────────────────

#[tauri::command]
pub async fn push(path: PathBuf, branch: String) -> Res<()> {
    fleet_core::worktrees::git::push_set_upstream(&path, &branch)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn pull(path: PathBuf) -> Res<()> {
    fleet_core::worktrees::git::pull_ff(&path)
        .await
        .map_err(err)
}

/// Bring a tmux target to the front in the user's terminal app.
#[tauri::command]
pub async fn focus(target: String) -> Res<()> {
    tmux::focus(&target).await.map_err(err)
}

/// A machine verb: `pause`, `resume`, `keep`, `idle`, `stop`, `start`, `delete`,
/// `credentials` (push the profile's credentials now, as `fleet creds push MACHINE`).
#[tauri::command]
pub async fn machine_action(name: String, verb: String) -> Res<String> {
    let cfg = config()?;
    if verb == "credentials" {
        let p = cmd::creds::push(&cfg, Some(&name))
            .await
            .map_err(err)?
            .into_iter()
            .next()
            .ok_or_else(|| format!("no machine {name}"))?;
        return p
            .result
            .map(|r| format!("credentials on {}: {}", p.machine, r.label()))
            .map_err(|e| format!("credentials on {}: {e}", p.machine));
    }
    let (_, ad, r) = machine::find(&cfg, &name).await.map_err(err)?;
    match verb.as_str() {
        "pause" => ad.pause(&r.id).await.map_err(err)?,
        "resume" => ad.resume(&r.id).await.map_err(err)?,
        "keep" => ad
            .keepalive(&r.id, "fleet-keep", Duration::from_secs(3600))
            .await
            .map_err(err)?,
        "idle" => {
            let next = match r.idle_after.map(|d| d.as_secs() / 60) {
                Some(10) => Some(Duration::from_secs(1800)),
                Some(30) => None,
                _ => Some(Duration::from_secs(600)),
            };
            ad.set_idle(&r.id, next).await.map_err(err)?
        }
        "stop" => ad.stop(&r.id).await.map_err(err)?,
        "start" => ad.start(&r.id).await.map_err(err)?,
        "delete" => {
            ad.destroy(&r.id).await.map_err(err)?;
            if let Ok(reg) = fleet_core::registry::Registry::open() {
                for t in reg.open_tasks().unwrap_or_default() {
                    if t.machine_id == r.id {
                        reg.close(&t.workspace_id).ok();
                    }
                }
            }
        }
        v => return Err(format!("unknown machine action `{v}`")),
    }
    Ok(format!("{verb}: {name}"))
}

// ───────────────────────── views.json ─────────────────────────

/// The saved views. An unreadable file is an error (shown in the window), not defaults that
/// a later save would write over the user's settings.
#[tauri::command]
pub fn views_load() -> Res<fleet_core::views::Views> {
    match fleet_core::views::load() {
        (v, None) => Ok(v),
        (_, Some(e)) => Err(e),
    }
}

/// Replace one view's settings, leaving the rest of the file (the TUI's changes) alone.
#[tauri::command]
pub fn views_set_prefs(
    view: String,
    prefs: fleet_core::views::ViewPrefs,
) -> Res<fleet_core::views::Views> {
    fleet_core::views::update(|v| {
        if let Some(p) = v.view_mut(&view) {
            *p = prefs;
        }
    })
    .map_err(err)
}

/// Replace the project order and pins, leaving the views' settings alone.
#[tauri::command]
pub fn views_set_projects(projects: fleet_core::views::Projects) -> Res<fleet_core::views::Views> {
    fleet_core::views::update(|v| v.projects = projects).map_err(err)
}

// ───────────────────────── tasks by address (spec: task-ui) ─────────────────────────

fn engine() -> Res<Engine> {
    Ok(Engine::new(config()?).merged_lookups(false))
}

fn addr(a: &str) -> Res<Address> {
    Address::parse(a).map_err(err)
}

#[derive(Deserialize)]
pub struct NewTaskReq {
    pub project: String,
    pub prompt: String,
    pub preset: Option<String>,
    pub name: Option<String>,
    pub agent: Option<String>,
    pub mode: Option<String>,
    pub model: Option<String>,
    pub machine: Option<String>,
    pub context: Option<String>,
    /// A review preset's MR/PR id or URL.
    pub review: Option<String>,
}

#[derive(Serialize)]
pub struct CreatedInfo {
    pub task: String,
    pub address: String,
    pub machine: String,
    pub rereviewed: bool,
}

fn some(s: Option<String>) -> Option<String> {
    s.filter(|v| !v.trim().is_empty())
}

/// `fleet new`: a task, its first workspace, `term-1` and its agent.
#[tauri::command]
pub async fn new_task(req: NewTaskReq) -> Res<CreatedInfo> {
    let c = task::new_task(
        &engine()?,
        task::NewOpts {
            name: some(req.name),
            prompt: req.prompt,
            project: req.project,
            preset: some(req.preset),
            choice: task::AgentChoice {
                agent: some(req.agent),
                mode: some(req.mode),
                model: some(req.model),
                skills: None,
                machine: some(req.machine),
            },
            base: None,
            context: some(req.context),
            review: some(req.review),
            attach: false,
        },
        &cmd::quiet(),
    )
    .await
    .map_err(err)?;
    Ok(CreatedInfo {
        task: c.task,
        address: c.address,
        machine: c.machine,
        rereviewed: c.rereviewed.is_some(),
    })
}

#[derive(Deserialize)]
pub struct AgentAddReq {
    pub task: String,
    pub agent: Option<String>,
    pub mode: Option<String>,
    pub model: Option<String>,
    pub machine: Option<String>,
    pub name: Option<String>,
    pub prompt: Option<String>,
}

/// `fleet agent add`: an agent in a new workspace of the task.
#[tauri::command]
pub async fn agent_add(req: AgentAddReq) -> Res<String> {
    let c = task::add_agent(
        &engine()?,
        task::AddAgentOpts {
            task: req.task,
            choice: task::AgentChoice {
                agent: some(req.agent),
                mode: some(req.mode),
                model: some(req.model),
                skills: None,
                machine: some(req.machine),
            },
            prompt: some(req.prompt),
            name: some(req.name),
            attach: false,
        },
        &cmd::quiet(),
    )
    .await
    .map_err(err)?;
    Ok(c.address)
}

/// `fleet term add`: a terminal in a workspace (or your own workspace with `mine`).
#[tauri::command]
pub async fn term_add(
    address: String,
    mine: bool,
    machine: Option<String>,
    name: Option<String>,
    command: Option<String>,
) -> Res<String> {
    task::add_terminal(
        &engine()?,
        &addr(&address)?,
        mine,
        some(machine).as_deref(),
        some(name).as_deref(),
        some(command).as_deref(),
        &cmd::quiet(),
    )
    .await
    .map_err(err)
}

#[tauri::command]
pub async fn task_stop(address: String) -> Res<()> {
    task::stop(&engine()?, &addr(&address)?, &cmd::quiet())
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn task_restart(address: String, mode: Option<String>) -> Res<()> {
    task::restart(
        &engine()?,
        &addr(&address)?,
        some(mode).as_deref(),
        None,
        true,
        &cmd::quiet(),
    )
    .await
    .map_err(err)
}

/// Change an agent's model: it resumes its conversation on the new one.
#[tauri::command]
pub async fn task_model(address: String, model: String) -> Res<()> {
    task::set_model(&engine()?, &addr(&address)?, &model, true, &cmd::quiet())
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn task_models(address: String) -> Res<Vec<String>> {
    task::models(&engine()?, &addr(&address)?)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn task_send(
    address: String,
    text: String,
    mode: Option<String>,
    model: Option<String>,
) -> Res<()> {
    let msg = fleet_core::agents::SendMsg {
        text,
        model: some(model),
        mode: some(mode),
    };
    task::send(&engine()?, &addr(&address)?, &msg, &cmd::quiet())
        .await
        .map_err(err)
}

#[tauri::command]
pub fn task_edit(task_name: String, title: Option<String>, context: Option<String>) -> Res<()> {
    task::edit(&task_name, title.as_deref(), context.as_deref()).map_err(err)
}

#[tauri::command]
pub async fn task_push(address: String) -> Res<String> {
    task::push(&engine()?, &addr(&address)?, &cmd::quiet())
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn task_pull(address: String, from: Option<String>) -> Res<()> {
    task::pull(
        &engine()?,
        &addr(&address)?,
        some(from).as_deref(),
        true,
        &cmd::quiet(),
    )
    .await
    .map_err(err)
}

#[tauri::command]
pub async fn task_changes(address: String) -> Res<Vec<task::FileDiff>> {
    task::changes(&engine()?, &addr(&address)?)
        .await
        .map_err(err)
}

/// The last line on each agent's screen, for the Overview. Addresses that fail are left out
/// (a stopped agent, a machine that went away).
#[tauri::command]
pub async fn screen_lines(addresses: Vec<String>) -> Res<HashMap<String, String>> {
    let e = engine()?;
    let mut out = HashMap::new();
    for a in addresses {
        if let Ok(ad) = Address::parse(&a) {
            if let Ok(l) = task::screen_line(&e, &ad).await {
                out.insert(a, l);
            }
        }
    }
    Ok(out)
}

/// Open a workspace in the editor: the folder on this Mac (VS Code when installed, else
/// Finder); a sandbox workspace through VS Code's remote SSH link to its machine.
#[tauri::command]
pub async fn open_editor(address: String) -> Res<String> {
    let (path, local, machine) = task::workspace_path(&engine()?, &addr(&address)?)
        .await
        .map_err(err)?;
    let p = path.to_string_lossy().into_owned();
    if local {
        let has_code = std::process::Command::new("sh")
            .args(["-c", "command -v code"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        let st = if has_code {
            std::process::Command::new("code").arg(&p).status()
        } else {
            std::process::Command::new("open").arg(&p).status()
        };
        st.map_err(|e| e.to_string())?;
        return Ok(format!("opened {p}"));
    }
    let url = format!("vscode://vscode-remote/ssh-remote+{machine}{p}");
    std::process::Command::new("open")
        .arg(&url)
        .status()
        .map_err(|e| e.to_string())?;
    Ok(format!("opened {address} on {machine}"))
}

#[derive(Serialize)]
pub struct AddrClosePreview {
    pub token: u64,
    pub address: String,
    /// The plan as `fleet close` prints it.
    pub lines: Vec<String>,
    pub blockers: Vec<String>,
    pub blocked: bool,
    pub parks: bool,
}

/// `fleet close <address>`: the plan, kept under a token until confirmed.
#[tauri::command]
pub async fn task_close_plan(
    previews: State<'_, Previews>,
    address: String,
    force: bool,
) -> Res<AddrClosePreview> {
    let plan = close_addr::plan(&engine()?, &addr(&address)?, force)
        .await
        .map_err(err)?;
    let out = AddrClosePreview {
        token: 0,
        address: plan.address.clone(),
        lines: plan.lines(),
        blockers: plan.blockers(),
        blocked: plan.blocked(),
        parks: plan.parks,
    };
    let token = previews.put_addr(plan);
    Ok(AddrClosePreview { token, ..out })
}

/// Apply exactly the plan `task_close_plan` showed under `token`.
#[tauri::command]
pub async fn task_close_apply(previews: State<'_, Previews>, token: u64) -> Res<String> {
    let plan = previews.take_addr(token)?;
    close_addr::apply(&engine()?, &plan, &cmd::quiet())
        .await
        .map_err(err)?;
    Ok(if plan.parks {
        format!("closed {} ({} is parked)", plan.address, plan.task.name)
    } else {
        format!("closed {}", plan.address)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_is_applied_once() {
        let p = Previews::default();
        let t = p.put_gc(gc::GcPlan::default());
        assert!(p.take_gc(t).is_ok());
        assert_eq!(p.take_gc(t).unwrap_err(), EXPIRED);
        assert!(p.take_close(t).is_err(), "tokens are per kind");
    }
}
