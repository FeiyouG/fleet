//! Every change the app makes, through the same `fleet-core` functions the TUI and the CLI
//! call (`crates/fleet/src/tui/app.rs`, `cli.rs`). Like them, a change acts on a fresh
//! in-process snapshot, never on what the server last served, and asks the server to tick
//! afterwards so the window shows the result at once.

use fleet_core::cmd::{self, close, gc, machine, remote_task, rename, review, send, start};
use fleet_core::config::Config;
use fleet_core::model::Fleet;
use fleet_core::{tmux, Engine};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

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
    tasks.sort_by(|a, b| (a.name != "start", &a.name).cmp(&(b.name != "start", &b.name)));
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

#[derive(Serialize)]
pub struct ClosePreview {
    pub title: String,
    /// `(what, how to undo)` per step.
    pub steps: Vec<(String, String)>,
    pub notes: Vec<String>,
    /// What would be lost; non-empty and not forced = refused.
    pub blockers: Vec<String>,
    pub blocked: bool,
    pub refusal: Option<String>,
}

#[tauri::command]
pub async fn close_plan(target: String, force: bool) -> Res<ClosePreview> {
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
        return Ok(ClosePreview {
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
    Ok(ClosePreview {
        title: plan.header(),
        steps: plan.step_lines(),
        notes: plan.notes.clone(),
        blockers: plan.blocker_lines(20),
        blocked: plan.blocked(),
        refusal: plan.blocked().then(|| close::refusal(&plan)),
    })
}

#[tauri::command]
pub async fn close_apply(target: String, force: bool) -> Res<String> {
    let cfg = config()?;
    if let Some(t) = remote_task::find(&target).map_err(err)? {
        let r = remote_task::reach(&cfg, t).map_err(err)?;
        remote_task::close(&r, force, &cmd::quiet())
            .await
            .map_err(err)?;
        return Ok(format!("closed {target}"));
    }
    let engine = Engine::new(cfg.clone()).merged_lookups(false);
    let f = engine.snapshot(true).await;
    let r = close::resolve(&f, &cfg, &target, None).await.map_err(err)?;
    let opts = close::CloseOpts { force };
    let plan = close::plan(&close::gather(&r, &f).await.map_err(err)?, &opts).map_err(err)?;
    if plan.blocked() {
        return Err(close::refusal(&plan));
    }
    let fresh = engine.snapshot(false).await;
    let rep = close::apply_real(&plan, &fresh, &opts, &cmd::quiet())
        .await
        .map_err(err)?;
    if !rep.ok() {
        return Err(rep.failure_lines().join("\n"));
    }
    Ok(format!("closed {}", plan.target.name))
}

#[derive(Serialize)]
pub struct GcPreview {
    pub items: Vec<String>,
    pub blocked: Vec<(String, String)>,
}

#[tauri::command]
pub async fn gc_plan() -> Res<GcPreview> {
    let cfg = config()?;
    let f = Engine::new(cfg.clone()).snapshot(true).await;
    let p = gc::plan(&f, &cfg).await;
    Ok(GcPreview {
        items: p.txns.iter().map(gc::describe).collect(),
        blocked: p.blocked,
    })
}

#[tauri::command]
pub async fn gc_apply() -> Res<Vec<String>> {
    let cfg = config()?;
    let engine = Engine::new(cfg.clone());
    let f = engine.snapshot(true).await;
    let p = gc::plan(&f, &cfg).await;
    let fresh = engine.snapshot(true).await;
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

/// A machine verb: `pause`, `resume`, `keep`, `idle`, `stop`, `start`, `delete`.
#[tauri::command]
pub async fn machine_action(name: String, verb: String) -> Res<String> {
    let cfg = config()?;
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
                        reg.close(&t.slug).ok();
                    }
                }
            }
        }
        v => return Err(format!("unknown machine action `{v}`")),
    }
    Ok(format!("{verb}: {name}"))
}

// ───────────────────────── views.json ─────────────────────────

#[tauri::command]
pub fn views_load() -> fleet_core::views::Views {
    fleet_core::views::load().0
}

#[tauri::command]
pub fn views_save(views: fleet_core::views::Views) -> Res<()> {
    fleet_core::views::save(&views).map_err(err)
}
