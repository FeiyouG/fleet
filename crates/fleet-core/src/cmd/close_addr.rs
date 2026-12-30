//! `fleet close <address>` (spec: tasks, "Stop and close"): a terminal, a workspace or a
//! whole task. The plan is shown first; anything that would lose work blocks it unless
//! forced. Checks run on the workspace's own machine, so laptop and sandbox workspaces close
//! the same way. `fleet worktree close` (any worktree by path) stays in [`super::close`].

use super::task::{self, host_ref, place_of, Place};
use super::Progress;
use crate::address::{self, Address, Match, Target};
use crate::config::Project;
use crate::hosts::{ProcessHost, Tmux};
use crate::machines::MachineState;
use crate::model::{Fleet, ReviewStatus};
use crate::registry::{Registry, TaskRec, WorkspaceRec};
use crate::snapshot::Engine;
use crate::worktrees::git;
use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::BTreeSet;

/// How many commits a blocker lists.
const LIMIT: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Task,
    Workspace,
    Terminal,
}

/// One workspace's part of a close.
#[derive(Debug, Clone, Serialize)]
pub struct WsPlan {
    pub address: String,
    pub machine: String,
    pub path: String,
    pub local_branch: Option<String>,
    /// What would be lost; `--force` closes anyway.
    pub blockers: Vec<String>,
    pub notes: Vec<String>,
    pub steps: Vec<String>,
    /// The machine is gone: only the record closes.
    pub gone: bool,
    /// The machine goes too (its last workspace).
    pub destroys_machine: bool,
    #[serde(skip)]
    pub ws: WorkspaceRec,
    /// On this computer: the worktree planner's plan (all-or-nothing, rolled back on a
    /// failure, the caller's own session ended last).
    #[serde(skip)]
    pub local: Option<super::close::ClosePlan>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AddrPlan {
    pub address: String,
    pub kind: Kind,
    pub workspaces: Vec<WsPlan>,
    /// The terminal closed (`Kind::Terminal`).
    pub terminal: Option<String>,
    /// Closing these leaves the task open with no workspace.
    pub parks: bool,
    pub notes: Vec<String>,
    pub force: bool,
    #[serde(skip)]
    pub task: TaskRec,
    #[serde(skip)]
    terminal_id: Option<(String, String, WorkspaceRec)>,
}

impl AddrPlan {
    pub fn blockers(&self) -> Vec<String> {
        self.workspaces
            .iter()
            .flat_map(|w| {
                w.blockers
                    .iter()
                    .map(move |b| format!("{}: {b}", w.address))
            })
            .collect()
    }

    pub fn blocked(&self) -> bool {
        !self.force && self.workspaces.iter().any(|w| !w.blockers.is_empty())
    }

    /// The plan as text: header, blockers, steps, notes.
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![format!("close {}", self.address)];
        for w in &self.workspaces {
            out.push(format!("  {} on {} ({})", w.address, w.machine, w.path));
            for b in &w.blockers {
                out.push(format!("    ✗ {b}"));
            }
            for s in &w.steps {
                out.push(format!("    · {s}"));
            }
            for n in &w.notes {
                out.push(format!("    note: {n}"));
            }
        }
        if let Some(t) = &self.terminal {
            out.push(format!("  · end {t} and close its record"));
        }
        if self.kind == Kind::Task {
            out.push(format!(
                "  · close task {} (the branch on the forge is not touched)",
                self.task.name
            ));
        }
        if self.parks {
            out.push(format!(
                "  · {} stays open with no workspace (parked); fleet task reopen {} gives it one",
                self.task.name, self.task.name
            ));
        }
        for n in &self.notes {
            out.push(format!("  note: {n}"));
        }
        if self.blocked() {
            out.push("refused: close --force to close anyway".into());
        }
        out
    }
}

/// Build the plan for `addr`. Prefixes are refused: closing needs the exact name.
pub async fn plan(engine: &Engine, addr: &Address, force: bool) -> Result<AddrPlan> {
    let cfg = &engine.config;
    let reg = Registry::open()?;
    let (target, hint) = address::resolve(&reg, addr, Match::Exact)?;
    let task = target.task().clone();
    let project = cfg
        .project(&task.project)
        .with_context(|| format!("project `{}` not in config", task.project))?;
    let mut notes: Vec<String> = hint.into_iter().collect();
    let open = reg.workspaces(&task.id, true)?;

    if let Target::Terminal(_, w, term) = &target {
        return Ok(AddrPlan {
            address: format!("{}/{}/{}", task.name, w.name, term.name),
            kind: Kind::Terminal,
            workspaces: vec![],
            terminal: Some(format!("{}/{}/{}", task.name, w.name, term.name)),
            parks: false,
            notes,
            force,
            task,
            terminal_id: Some((term.id.clone(), term.name.clone(), w.clone())),
        });
    }

    let (kind, closing): (Kind, Vec<WorkspaceRec>) = match &target {
        Target::Task(_) => (Kind::Task, open.clone()),
        Target::Workspace(_, w) => (Kind::Workspace, vec![w.clone()]),
        Target::Terminal(..) => unreachable!(),
    };
    let closing_ids: BTreeSet<&str> = closing.iter().map(|w| w.id.as_str()).collect();
    let task_stays = kind == Kind::Workspace;
    let snap = engine.snapshot(true).await;
    let review = merged_review(engine, project, &task, &mut notes).await;

    let all_open = reg.open_tasks()?;
    let mut workspaces = vec![];
    for w in &closing {
        let place = place_of(cfg, w, project).await;
        let mut p = WsPlan {
            address: format!("{}/{}", task.name, w.name),
            machine: w.machine_name.clone(),
            path: crate::cmd::txn::tilde(&w.path),
            local_branch: w.local_branch.clone(),
            blockers: vec![],
            notes: vec![],
            steps: vec![],
            gone: false,
            destroys_machine: false,
            ws: w.clone(),
            local: None,
        };
        let place = match place {
            Ok(pl) if machine_alive(&pl, w).await => pl,
            Ok(_) | Err(_) => {
                p.gone = true;
                p.notes.push(format!(
                    "{} is gone: only the record closes",
                    w.machine_name
                ));
                p.steps.push("close the record".into());
                workspaces.push(p);
                continue;
            }
        };
        // Other open workspaces on this machine, outside this close: they keep commits safe
        // (same clone), and they keep a shared machine alive.
        let others_here: Vec<&WorkspaceRec> = open
            .iter()
            .filter(|o| o.machine_id == w.machine_id && !closing_ids.contains(o.id.as_str()))
            .collect();
        if place.is_local() {
            plan_local(
                &snap,
                project,
                &task,
                w,
                &others_here,
                task_stays,
                review.as_ref(),
                force,
                &mut p,
            )
            .await;
            workspaces.push(p);
            continue;
        }
        check(
            &place,
            &task,
            project,
            w,
            &others_here,
            task_stays,
            review.as_ref(),
            &mut p,
        )
        .await;
        if let Some(a) = reg.agent_of(&w.id)? {
            if let Some(run) = task::run_of(&snap, &a.id) {
                if run.activity.is_busy() || run.activity.is_waiting() {
                    p.blockers.push(format!(
                        "{} is {} (pid {})",
                        a.profile,
                        run.activity.label(),
                        run.pid
                    ));
                }
            }
            p.steps.push(format!("stop agent {}", a.profile));
        }
        p.steps
            .push(format!("end host {} (agent and terminals)", w.host));
        let others_on_machine = all_open.iter().any(|t| {
            t.machine_id == w.machine_id
                && !closing_ids.contains(t.workspace_id.as_str())
                && (!place.profile.per_task || t.task_id == task.id)
        });
        p.destroys_machine = !others_on_machine;
        if p.destroys_machine {
            p.steps.push(format!(
                "delete machine {} (its last workspace)",
                w.machine_name
            ));
        } else {
            p.steps.push(format!("remove checkout {}", p.path));
            if let Some(b) = &w.local_branch {
                p.steps.push(format!("delete local branch {b}"));
            }
        }
        p.steps.push("close the record".into());
        workspaces.push(p);
    }
    let parks = kind == Kind::Workspace && open.len() == closing.len();
    if kind == Kind::Task && closing.is_empty() {
        notes.push(format!("{} is parked: no workspace to close", task.name));
    }
    Ok(AddrPlan {
        address: match &target {
            Target::Task(t) => t.name.clone(),
            _ => workspaces
                .first()
                .map(|w| w.address.clone())
                .unwrap_or_default(),
        },
        kind,
        workspaces,
        terminal: None,
        parks,
        notes,
        force,
        task,
        terminal_id: None,
    })
}

/// Plan a workspace on this computer with the worktree planner, then apply the task rule:
/// when the task stays open, commits on the forge task branch or in another open workspace
/// here are safe; a merged review's head makes its commits safe in every case.
#[allow(clippy::too_many_arguments)]
async fn plan_local(
    snap: &Fleet,
    project: &Project,
    task: &TaskRec,
    w: &WorkspaceRec,
    others_here: &[&WorkspaceRec],
    task_stays: bool,
    review: Option<&crate::model::ReviewRow>,
    force: bool,
    p: &mut WsPlan,
) {
    let r = super::close::Resolved::worktree(project.clone(), w.path.clone());
    let mut facts = match super::close::gather(&r, snap).await {
        Ok(f) => f,
        Err(e) => {
            p.gone = true;
            p.notes.push(format!("{e:#}: only the record closes"));
            p.steps.push("close the record".into());
            return;
        }
    };
    let repo = facts.project.repo.clone();
    let mut extra: Vec<String> = vec![];
    if let Some(r) = review {
        if git::rev_parse(&repo, &r.head_sha).await.is_some() {
            extra.push(r.head_sha.clone());
        }
    }
    if task_stays {
        if let Some(b) = &task.branch {
            let r = format!("refs/remotes/origin/{b}");
            if git::rev_parse(&repo, &r).await.is_some() {
                extra.push(r);
            }
        }
        for o in others_here {
            if let Ok(h) = git::git(&o.path, &["rev-parse", "HEAD"]).await {
                extra.push(h.trim().to_string());
            }
        }
    }
    match super::close::plan_with(&mut facts, &extra, &super::close::CloseOpts { force }).await {
        Ok(cp) => {
            for b in &cp.blockers {
                p.blockers.push(b.lines(LIMIT).join("\n      "));
            }
            for (d, u) in cp.step_lines() {
                p.steps.push(format!("{d}  ({u})"));
            }
            p.notes.extend(cp.notes.iter().cloned());
            p.local = Some(cp);
        }
        Err(e) => p.blockers.push(format!("{e:#}")),
    }
}

async fn machine_alive(place: &Place, w: &WorkspaceRec) -> bool {
    if place.is_local() {
        return true;
    }
    match place.adapter.get(&w.machine_id).await {
        Ok(m) => !matches!(m.state, MachineState::Gone),
        Err(_) => false,
    }
}

/// The task's merged review, if any, with its head: commits in it are safe.
async fn merged_review(
    engine: &Engine,
    project: &Project,
    task: &TaskRec,
    notes: &mut Vec<String>,
) -> Option<crate::model::ReviewRow> {
    let src = task.review_source.clone().or(project.reviews.clone())?;
    let forge = engine.review_adapter(&src)?;
    let r = match (task.review_id, &task.branch) {
        (Some(id), _) => forge.review(id).await.map(Some),
        (None, Some(b)) => forge.merged_for_branch(b).await,
        _ => Ok(None),
    };
    match r {
        Ok(Some(r)) if r.status == ReviewStatus::Merged => Some(r),
        Ok(_) => None,
        Err(e) => {
            notes.push(format!(
                "could not ask {src} whether {} was merged: {e:#}",
                task.name
            ));
            None
        }
    }
}

/// Dirty files and commits that closing would lose, checked in the workspace's own clone.
#[allow(clippy::too_many_arguments)]
async fn check(
    place: &Place,
    task: &TaskRec,
    project: &Project,
    w: &WorkspaceRec,
    others_here: &[&WorkspaceRec],
    task_stays: bool,
    review: Option<&crate::model::ReviewRow>,
    p: &mut WsPlan,
) {
    let on = place.on();
    let path = w.path.as_path();
    match on.run(&["git", "status", "--porcelain"], Some(path)).await {
        Ok(s) => {
            let files: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
            if !files.is_empty() {
                p.blockers
                    .push(format!("{} uncommitted file(s)", files.len()));
            }
        }
        Err(e) => {
            p.notes.push(format!("checkout not readable ({e:#})"));
            return;
        }
    }
    if on
        .run(&["git", "fetch", "--quiet", "origin"], Some(&place.repo))
        .await
        .is_err()
    {
        p.notes
            .push("could not fetch origin: using the last fetched remote branches".into());
    }
    let mut not: Vec<String> = vec![];
    if task.kind == "review" {
        // A review checkout is detached: its commits only need to be somewhere else.
        not.push("--remotes".into());
    } else {
        let base = task.base.clone().unwrap_or_else(|| project.base.clone());
        not.extend(ref_exists(&on, path, format!("origin/{base}")).await);
        if task_stays {
            if let Some(b) = &task.branch {
                not.extend(ref_exists(&on, path, format!("origin/{b}")).await);
            }
        }
    }
    if let Some(r) = review {
        match ref_exists(&on, path, r.head_sha.clone()).await {
            Some(sha) => {
                not.push(sha);
                p.notes.push(format!(
                    "{} is merged: commits in it count as landed",
                    r.display_id
                ));
            }
            None => p.notes.push(format!(
                "{} is merged, but its head {} is not in this clone",
                r.display_id,
                &r.head_sha[..r.head_sha.len().min(8)]
            )),
        }
    }
    if task_stays {
        for o in others_here {
            if let Ok(h) = on.run(&["git", "rev-parse", "HEAD"], Some(&o.path)).await {
                not.push(h.trim().to_string());
            }
        }
    }
    let max = format!("--max-count={}", LIMIT + 1);
    let mut argv = vec!["git", "log", "--format=%h %s", &max, "HEAD", "--not"];
    argv.extend(not.iter().map(String::as_str));
    match on.run(&argv, Some(path)).await {
        Ok(out) => {
            let commits: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
            if !commits.is_empty() {
                let more = if commits.len() > LIMIT { "+" } else { "" };
                let shown: Vec<&str> = commits.iter().take(LIMIT).copied().collect();
                p.blockers.push(format!(
                    "{}{more} commit(s) {}: {}",
                    shown.len(),
                    if task_stays {
                        "on neither the forge task branch nor another open workspace"
                    } else {
                        "in neither the base branch nor a merged review"
                    },
                    shown.join("; ")
                ));
            }
        }
        Err(e) => p.notes.push(format!("could not list commits ({e:#})")),
    }
}

async fn ref_exists(
    on: &crate::machines::remote::On<'_>,
    path: &std::path::Path,
    r: String,
) -> Option<String> {
    on.exec(&["git", "rev-parse", "--verify", "--quiet", &r], Some(path))
        .await
        .map(|o| o.success())
        .unwrap_or(false)
        .then_some(r)
}

/// Carry out a plan (refused when blocked).
pub async fn apply(engine: &Engine, plan: &AddrPlan, log: &Progress) -> Result<()> {
    if plan.blocked() {
        anyhow::bail!("{}", plan.lines().join("\n"));
    }
    let cfg = &engine.config;
    let reg = Registry::open()?;
    let project = cfg
        .project(&plan.task.project)
        .with_context(|| format!("project `{}` not in config", plan.task.project))?;

    if let Some((tid, name, ws)) = &plan.terminal_id {
        if let Ok(place) = place_of(cfg, ws, project).await {
            log(&format!("end {}", plan.address));
            Tmux { on: &place.on() }
                .kill(&host_ref(ws), Some(name))
                .await
                .ok();
        }
        return reg.close_terminal(tid);
    }

    // The workspace this process runs in goes last: closing it may end this process.
    let cwd = std::env::current_dir()
        .ok()
        .map(|c| crate::procs::canon(&c));
    let hosts_me = |w: &WorkspaceRec| {
        cwd.as_ref()
            .is_some_and(|c| c.starts_with(crate::procs::canon(&w.path)))
    };
    let mut order: Vec<&WsPlan> = plan
        .workspaces
        .iter()
        .filter(|p| !hosts_me(&p.ws))
        .collect();
    order.extend(plan.workspaces.iter().filter(|p| hosts_me(&p.ws)));
    // In a task close, the last local workspace's transaction closes the task record too: it
    // may be the one that ends this process.
    let last_local = if plan.kind == Kind::Task {
        order.iter().rposition(|p| p.local.is_some())
    } else {
        None
    };
    let mut branch_machines: Vec<(Place, String)> = vec![];
    for (i, p) in order.into_iter().enumerate() {
        if Some(i) == last_local {
            for (place, b) in branch_machines.drain(..) {
                // The task branch, wherever a `+` workspace left it (never on the forge).
                place
                    .on()
                    .exec(&["git", "branch", "-D", &b], Some(&place.repo))
                    .await
                    .ok();
            }
        }
        let task_too = (Some(i) == last_local).then_some(plan.task.id.as_str());
        close_one(
            engine,
            plan,
            project,
            p,
            task_too,
            &mut branch_machines,
            log,
        )
        .await?;
    }
    for (place, b) in &branch_machines {
        place
            .on()
            .exec(&["git", "branch", "-D", b], Some(&place.repo))
            .await
            .ok();
    }
    if plan.kind == Kind::Task && last_local.is_none() {
        reg.close_task(&plan.task.id)?;
    }
    match plan.kind {
        Kind::Workspace if !plan.parks => {
            let left: Vec<&str> = plan.workspaces.iter().map(|w| w.address.as_str()).collect();
            task::notify(
                engine,
                &plan.task,
                "",
                &format!(
                    "fleet: {} closed and left this task; its pushed work stays on the forge branch.",
                    left.join(", ")
                ),
                log,
            )
            .await;
        }
        _ => {}
    }
    Ok(())
}

async fn close_one(
    engine: &Engine,
    plan: &AddrPlan,
    project: &Project,
    p: &WsPlan,
    task_too: Option<&str>,
    branch_machines: &mut Vec<(Place, String)>,
    log: &Progress,
) -> Result<()> {
    let cfg = &engine.config;
    let reg = Registry::open()?;
    let w = &p.ws;
    if let Some(cp) = &p.local {
        let mut cp = cp.clone();
        if let Some(t) = task_too {
            cp.close_task_too(t);
        }
        let opts = super::close::CloseOpts { force: plan.force };
        let fresh = engine.snapshot(false).await;
        let rep = super::close::apply_real(&cp, &fresh, &opts, log).await?;
        if !rep.ok() {
            anyhow::bail!("{}: {}", p.address, rep.failure_lines().join("\n"));
        }
        if plan.kind == Kind::Task {
            if let Some(b) = &plan.task.branch {
                if w.local_branch.as_deref() != Some(b.as_str()) {
                    if let Ok(place) = place_of(cfg, w, project).await {
                        if !branch_machines.iter().any(|(pl, _)| pl.id == place.id) {
                            branch_machines.push((place, b.clone()));
                        }
                    }
                }
            }
        }
        return reg.close_workspace(&w.id);
    }
    if !p.gone {
        let place = place_of(cfg, w, project).await?;
        let on = place.on();
        log(&format!("end host {}", w.host));
        Tmux { on: &on }.kill(&host_ref(w), None).await.ok();
        crate::hosts::remove_launch_files(&on, &w.host).await;
        if p.destroys_machine {
            log(&format!("delete machine {}", w.machine_name));
            place.adapter.destroy(&w.machine_id).await?;
        } else {
            // While a rename waits for its agent to restart, the workspace's path is a symlink
            // to the folder, which keeps an older name: remove the folder itself.
            let folder = super::rename::real_path(&place, &w.path)
                .await
                .unwrap_or_else(|| w.path.clone());
            let path = folder.to_string_lossy().into_owned();
            log(&format!("remove checkout {}", p.path));
            let r = on
                .run(
                    &["git", "worktree", "remove", "--force", &path],
                    Some(&place.repo),
                )
                .await;
            if let Err(e) = r {
                log(&format!("worktree remove: {e:#}; pruning instead"));
                on.run(&["git", "worktree", "prune"], Some(&place.repo))
                    .await
                    .ok();
            }
            // The old names, and the new name itself if it is still a symlink.
            for o in std::iter::once(&w.path).chain(w.old_paths.iter()) {
                let o = o.to_string_lossy().into_owned();
                on.exec(&["sh", "-c", "test -L \"$1\" && rm \"$1\"", "sh", &o], None)
                    .await
                    .ok();
            }
            if let Some(b) = &w.local_branch {
                log(&format!("delete local branch {b}"));
                on.exec(&["git", "branch", "-D", b], Some(&place.repo))
                    .await
                    .ok();
            }
            if plan.kind == Kind::Task {
                if let Some(b) = &plan.task.branch {
                    if !branch_machines.iter().any(|(pl, _)| pl.id == place.id) {
                        branch_machines.push((place, b.clone()));
                    }
                }
            }
        }
    }
    reg.close_workspace(&w.id)
}

/// `fleet task gc`: plans for the open tasks whose review merged.
pub async fn gc_plans(engine: &Engine, force: bool) -> Result<Vec<AddrPlan>> {
    let reg = Registry::open()?;
    let mut out = vec![];
    for t in reg.tasks(true)? {
        let Some(project) = engine.config.project(&t.project) else {
            continue;
        };
        let mut notes = vec![];
        if merged_review(engine, project, &t, &mut notes)
            .await
            .is_none()
        {
            continue;
        }
        out.push(plan(engine, &Address::parse(&t.name)?, force).await?);
    }
    Ok(out)
}

/// The workspaces of a snapshot's task view that would stay (tests and the TUI).
pub fn remaining(f: &Fleet, plan: &AddrPlan) -> usize {
    task::view_of(f, &plan.task.id)
        .map(|v| v.workspaces.len().saturating_sub(plan.workspaces.len()))
        .unwrap_or(0)
}
