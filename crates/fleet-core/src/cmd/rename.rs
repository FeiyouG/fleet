//! `fleet task rename OLD NEW` (spec: tasks, "Rename"): the task, every workspace's folder
//! (a symlink stays at the old path, because running agents keep absolute paths) and host
//! session, on every machine. The branch is renamed only while it is not on the forge and
//! every workspace is reachable. A machine that cannot be reached gets a pending step,
//! applied the next time fleet reaches that workspace.

use super::task::{self, Place};
use super::Progress;
use crate::address::{self, Match};
use crate::config::Config;
use crate::hosts::{self, HostRef, ProcessHost, Tmux};
use crate::registry::{Registry, WorkspaceRec};
use crate::slug;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Renamed {
    pub slug: String,
    pub branch: Option<String>,
    pub path: PathBuf,
}

/// One workspace's part of a rename, as stored in a pending step.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WsRename {
    pub from_path: PathBuf,
    pub to_path: PathBuf,
    pub from_host: String,
    pub to_host: String,
    /// `(old, new)` local branch.
    pub branch: Option<(String, String)>,
    /// The task branch the local branch pulls from, after the rename.
    pub task_branch: Option<String>,
    /// The workspace's earlier paths: symlinks re-pointed at `to_path`, and the only things
    /// allowed to sit at `to_path` already.
    #[serde(default)]
    pub old_paths: Vec<PathBuf>,
}

/// One step to take back.
#[derive(Debug, Clone)]
pub enum Undo {
    /// A command, and the folder it runs in.
    Run(Vec<String>, Option<PathBuf>),
    /// Rename the host session back: `(group it has now, group it had)`.
    Host(HostRef, String),
}

/// `path` with symlinks resolved, on the place's machine.
pub(super) async fn real_path(place: &Place, path: &Path) -> Option<PathBuf> {
    let p = path.to_string_lossy();
    let out = place
        .on()
        .run(&["sh", "-c", "cd \"$1\" && pwd -P", "fleet", &p], None)
        .await
        .ok()?;
    let s = out.trim();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

/// `link`, `dir` (anything else that exists) or `none`.
async fn kind_of(place: &Place, path: &Path) -> Result<String> {
    let p = path.to_string_lossy();
    let out = place
        .on()
        .run(
            &[
                "sh",
                "-c",
                "if [ -L \"$1\" ]; then echo link; elif [ -e \"$1\" ]; then echo dir; else echo none; fi",
                "fleet",
                &p,
            ],
            None,
        )
        .await?;
    Ok(out.trim().to_string())
}

/// A rename may not land on anything but one of the workspace's own old symlinks: `git
/// worktree move` follows a symlink and would put the folder inside whatever it points to.
async fn check_target(place: &Place, s: &WsRename) -> Result<()> {
    if s.from_path == s.to_path {
        return Ok(());
    }
    match kind_of(place, &s.to_path).await?.as_str() {
        "none" => Ok(()),
        "link" if s.old_paths.contains(&s.to_path) => Ok(()),
        "link" => bail!(
            "{} is a symlink of another rename; remove it or choose another name",
            s.to_path.display()
        ),
        _ => bail!(
            "{} already exists; remove it or choose another name",
            s.to_path.display()
        ),
    }
}

fn argv(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Take back applied steps, newest first. Best effort: each failure is logged.
pub async fn undo(place: &Place, steps: Vec<Undo>, log: &Progress) {
    let on = place.on();
    for step in steps.into_iter().rev() {
        let r = match &step {
            Undo::Run(cmd, cwd) => {
                let a: Vec<&str> = cmd.iter().map(String::as_str).collect();
                log(&format!("undo: {}", a.join(" ")));
                on.run(&a, cwd.as_deref()).await.map(|_| ())
            }
            Undo::Host(at, back) => {
                log(&format!("undo: host {} -> {back}", at.group));
                Tmux { on: &on }.rename(at, back).await
            }
        };
        if let Err(e) = r {
            log(&format!("undo failed: {e:#}"));
        }
    }
}

/// The new leaf for a folder `old` or `old+ws`.
fn renamed_leaf(leaf: &str, old: &str, new: &str) -> String {
    match leaf.strip_prefix(old) {
        Some(rest) if rest.is_empty() || rest.starts_with('+') => format!("{new}{rest}"),
        _ => leaf.to_string(),
    }
}

fn renamed_branch(b: &str, old: &str, new: &str) -> String {
    match b.strip_prefix(old) {
        Some(rest) if rest.is_empty() || rest.starts_with('+') => format!("{new}{rest}"),
        _ => b.to_string(),
    }
}

/// Where a sandbox keeps a rename asked for inside it, for its publisher.
fn request_path(workspace_id: &str) -> PathBuf {
    crate::config::data_dir()
        .join("requests")
        .join(format!("{workspace_id}.rename"))
}

/// The rename asked for inside this machine for a workspace, if any (the publisher sends it;
/// the laptop applies it).
pub fn requested(workspace_id: &str) -> Option<String> {
    std::fs::read_to_string(request_path(workspace_id))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub async fn rename(cfg: &Config, old: &str, new: &str, log: &super::Progress) -> Result<Renamed> {
    if !slug::is_valid(new) {
        bail!("`{new}` is not a valid name (lowercase, digits, -, _, .)");
    }
    if old == new {
        bail!("same name");
    }
    let reg = Registry::open()?;
    // Inside a sandbox the task is not in this machine's registry: the agent's workspace
    // (FLEET_WORKSPACE) asks, and the laptop renames everything when it sees the request.
    if reg.task_by_any_name(old)?.is_none() {
        if let Ok(ws) = std::env::var(super::task::WS_ENV) {
            let p = request_path(&ws);
            std::fs::create_dir_all(p.parent().unwrap())?;
            std::fs::write(&p, new)?;
            log(&format!(
                "asked the laptop to rename {old} to {new}: it applies it at its next refresh"
            ));
            return Ok(Renamed {
                slug: new.into(),
                branch: None,
                path: PathBuf::new(),
            });
        }
    }
    let (task, _) = address::resolve_task(&reg, old, Match::Exact)?;
    if reg.task_by_name(new)?.is_some() {
        bail!("`{new}` is already an open task");
    }
    let project = cfg
        .project(&task.project)
        .with_context(|| format!("project `{}` not in config", task.project))?;

    // Reach every machine first: the branch is renamed only when all are reachable. Reaching
    // one applies what is pending for it, so the records are read again afterwards.
    let mut places: Vec<(WorkspaceRec, Option<Place>)> = vec![];
    for w in reg.workspaces(&task.id, true)? {
        let p = task::place_of(cfg, &w, project).await.ok();
        let p = match p {
            Some(p) if p.on().run(&["true"], None).await.is_ok() => Some(p),
            _ => None,
        };
        let w = reg.workspace(&w.id)?.unwrap_or(w);
        places.push((w, p));
    }
    let all_here = places.iter().all(|(_, p)| p.is_some());
    let new_branch = match &task.branch {
        Some(b) if task.kind == "start" => {
            let on_forge =
                crate::worktrees::git::git(&project.repo, &["ls-remote", "--heads", "origin", b])
                    .await
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(true);
            if on_forge {
                log(&format!("{b} is on the forge: the branch keeps its name"));
                None
            } else if !all_here {
                log("a machine of this task is unreachable: the branch keeps its name");
                None
            } else {
                Some((b.clone(), slug::branch_for(new)))
            }
        }
        _ => None,
    };

    // Plan every workspace, check every reachable target, and only then change anything.
    let mut steps: Vec<(&WorkspaceRec, Option<&Place>, WsRename, Option<String>)> = vec![];
    for (w, place) in &places {
        // A rename still pending for this workspace is where it really goes: build on it and
        // replace it (spec: tasks, "Safe rename").
        let pending = reg
            .pending()?
            .into_iter()
            .find(|p| p.record_id == w.id && p.kind == "rename");
        let prior: Option<WsRename> = pending
            .as_ref()
            .and_then(|p| serde_json::from_str(&p.args).ok());
        let from_path = match place {
            Some(p) => real_path(p, &w.path)
                .await
                .unwrap_or_else(|| w.path.clone()),
            None => w.path.clone(),
        };
        // The recorded path names the workspace; the folder itself keeps an older name while
        // a rename waits for its agent to restart (`settle_folder`).
        let base = prior
            .as_ref()
            .map(|s| s.to_path.clone())
            .unwrap_or_else(|| w.path.clone());
        let to_path = target_path(&base, &task.name, new);
        let local = prior
            .as_ref()
            .and_then(|s| s.branch.as_ref().map(|(_, nb)| nb.clone()))
            .or_else(|| w.local_branch.clone());
        let from_branch = prior
            .as_ref()
            .and_then(|s| s.branch.as_ref().map(|(ob, _)| ob.clone()))
            .or_else(|| w.local_branch.clone());
        let step = WsRename {
            from_path: prior
                .as_ref()
                .map(|s| s.from_path.clone())
                .unwrap_or(from_path),
            to_path,
            from_host: prior
                .as_ref()
                .map(|s| s.from_host.clone())
                .unwrap_or_else(|| w.host.clone()),
            to_host: hosts::group_name(new, &w.name),
            branch: match (&new_branch, &local, &from_branch) {
                (Some((ob, nb)), Some(lb), Some(fb)) => {
                    Some((fb.clone(), renamed_branch(lb, ob, nb)))
                }
                _ => prior.as_ref().and_then(|s| s.branch.clone()),
            },
            task_branch: new_branch
                .as_ref()
                .map(|(_, nb)| nb.clone())
                .or_else(|| prior.as_ref().and_then(|s| s.task_branch.clone())),
            old_paths: w.old_paths.clone(),
        };
        if let Some(p) = place {
            check_target(p, &step).await?;
        }
        steps.push((w, place.as_ref(), step, pending.map(|p| p.id)));
    }

    let mut done: Vec<Vec<Undo>> = vec![];
    for (w, place, step, _) in &steps {
        if let Some(p) = place {
            match apply(p, w, step, log).await {
                Ok(u) => done.push(u),
                Err(e) => {
                    for (i, u) in done.into_iter().enumerate().rev() {
                        undo(steps[i].1.expect("applied on a place"), u, log).await;
                    }
                    return Err(e.context(format!(
                        "renaming {}/{} failed; nothing was renamed",
                        task.name, w.name
                    )));
                }
            }
        } else {
            done.push(vec![]);
        }
    }
    let first_path = steps.first().map(|(_, _, s, _)| s.to_path.clone());
    for (w, place, step, pending_id) in &steps {
        if place.is_some() {
            reg.move_workspace(
                &w.id,
                Some(&step.to_path),
                Some(&step.to_host),
                step.branch.as_ref().map(|(_, b)| b.as_str()),
            )?;
            // This rename was built on the pending one (it starts where that one started), so
            // the pending step is done: replaying it later would move the renamed folder back.
            if let Some(id) = pending_id {
                reg.pending_done(id)?;
            }
        } else {
            log(&format!(
                "{} is unreachable: {}/{} is renamed there when it is next reached",
                w.machine_name, task.name, w.name
            ));
            if let Some(id) = pending_id {
                reg.pending_done(id)?;
            }
            reg.add_pending(
                &w.id,
                &w.machine_id,
                "rename",
                &serde_json::to_string(step)?,
            )?;
        }
    }
    reg.rename_task(
        &task.id,
        new,
        new_branch.as_ref().map(|(_, nb)| nb.as_str()),
    )?;
    Ok(Renamed {
        slug: new.into(),
        branch: new_branch.map(|(_, b)| b).or(task.branch),
        path: first_path.unwrap_or_default(),
    })
}

/// Do one workspace's rename on its machine: branch, folder, symlinks, host session. When a
/// step fails the ones done are taken back and the error returned; on success the steps that
/// would take it back are returned (a later workspace may still fail).
pub async fn apply(
    place: &Place,
    w: &WorkspaceRec,
    s: &WsRename,
    log: &Progress,
) -> Result<Vec<Undo>> {
    let mut done: Vec<Undo> = vec![];
    match apply_steps(place, w, s, log, &mut done).await {
        Ok(()) => Ok(done),
        Err(e) => {
            undo(place, done, log).await;
            Err(e)
        }
    }
}

async fn apply_steps(
    place: &Place,
    w: &WorkspaceRec,
    s: &WsRename,
    log: &Progress,
    done: &mut Vec<Undo>,
) -> Result<()> {
    let on = place.on();
    let repo = place.repo.clone();
    if let Some((ob, nb)) = &s.branch {
        if ob != nb {
            log(&format!("git branch -m {ob} {nb}"));
            on.run(&["git", "branch", "-m", ob, nb], Some(&repo))
                .await?;
            done.push(Undo::Run(
                argv(&["git", "branch", "-m", nb, ob]),
                Some(repo.clone()),
            ));
            if let Some(tb) = &s.task_branch {
                on.run(
                    &[
                        "git",
                        "config",
                        &format!("branch.{nb}.merge"),
                        &format!("refs/heads/{tb}"),
                    ],
                    Some(&repo),
                )
                .await
                .ok();
            }
        }
    }
    if s.from_path != s.to_path {
        let from = s.from_path.to_string_lossy().into_owned();
        let to = s.to_path.to_string_lossy().into_owned();
        // Renamed back onto one of its own old names: that symlink goes first.
        if kind_of(place, &s.to_path).await? == "link" {
            on.run(&["rm", &to], None).await?;
            done.push(Undo::Run(argv(&["ln", "-s", &from, &to]), None));
        }
        // A running agent keeps its folder: moving it from under opencode leaves its TUI
        // unable to answer its next prompt. The new name points at the folder instead, and
        // the folder takes the new name when the agent next starts (`settle_folder`).
        if agent_runs_in(place, w, &s.from_host).await {
            log(&format!(
                "{to} -> {from} (the agent runs there; the folder moves when it restarts)"
            ));
            on.run(&["ln", "-s", &from, &to], None).await?;
            done.push(Undo::Run(argv(&["rm", &to]), None));
            return host_step(place, w, s, log, done).await;
        }
        log(&format!("git worktree move {from} {to}"));
        on.run(&["git", "worktree", "move", &from, &to], Some(&repo))
            .await?;
        done.push(Undo::Run(
            argv(&["git", "worktree", "move", &to, &from]),
            Some(repo.clone()),
        ));
        // Keep the old absolute path valid for the running agent.
        on.run(&["ln", "-s", &to, &from], None).await?;
        done.push(Undo::Run(argv(&["rm", &from]), None));
        // Every older alias points straight at the folder: no chains.
        for old in &s.old_paths {
            if old == &s.to_path || old == &s.from_path {
                continue;
            }
            if kind_of(place, old).await.ok().as_deref() == Some("link") {
                let o = old.to_string_lossy().into_owned();
                on.run(&["ln", "-sfn", &to, &o], None).await?;
                done.push(Undo::Run(argv(&["ln", "-sfn", &from, &o]), None));
            }
        }
    }
    host_step(place, w, s, log, done).await
}

/// Is a program (not a bare shell) running in the agent window of the workspace's host
/// session `group`? Unknown counts as no: the folder then moves as before.
async fn agent_runs_in(place: &Place, w: &WorkspaceRec, group: &str) -> bool {
    let on = place.on();
    let Ok(panes) = Tmux { on: &on }.list().await else {
        return false;
    };
    panes.iter().any(|p| {
        p.group == group
            && (p.name == hosts::AGENT || w.layout == crate::registry::Layout::Panes)
            && !is_shell(&p.command)
    })
}

fn is_shell(command: &str) -> bool {
    let c = command.trim_start_matches('-');
    c.is_empty()
        || [
            "sh", "bash", "zsh", "fish", "dash", "ksh", "tcsh", "csh", "login",
        ]
        .contains(&c)
}

/// Finish a rename that kept the folder for a running agent: the workspace's path is a
/// symlink to the folder, so the folder moves to the path and its old name becomes a symlink.
/// Call it while no agent runs in the workspace (before a restart). A no-op when the folder
/// already has its name; an error, with nothing moved, while a program still runs in the
/// workspace's agent window (moving the folder from under it is what the rename avoided).
pub async fn settle_folder(place: &Place, w: &WorkspaceRec, log: &Progress) -> Result<()> {
    if kind_of(place, &w.path).await? != "link" {
        return Ok(());
    }
    let Some(real) = real_path(place, &w.path).await else {
        return Ok(());
    };
    if real == w.path {
        return Ok(());
    }
    if agent_runs_in(place, w, &w.host).await {
        bail!("the agent still runs in {}", real.display());
    }
    let on = place.on();
    let (from, to) = (
        real.to_string_lossy().into_owned(),
        w.path.to_string_lossy().into_owned(),
    );
    log(&format!("git worktree move {from} {to}"));
    on.run(&["rm", &to], None).await?;
    if let Err(e) = on
        .run(&["git", "worktree", "move", &from, &to], Some(&place.repo))
        .await
    {
        on.run(&["ln", "-s", &from, &to], None).await.ok();
        return Err(e);
    }
    on.run(&["ln", "-s", &to, &from], None).await?;
    for old in &w.old_paths {
        if old != &w.path
            && old != &real
            && kind_of(place, old).await.ok().as_deref() == Some("link")
        {
            let o = old.to_string_lossy().into_owned();
            on.run(&["ln", "-sfn", &to, &o], None).await.ok();
        }
    }
    Ok(())
}

async fn host_step(
    place: &Place,
    w: &WorkspaceRec,
    s: &WsRename,
    log: &Progress,
    done: &mut Vec<Undo>,
) -> Result<()> {
    let on = place.on();
    if s.from_host != s.to_host {
        log(&format!("host {} -> {}", s.from_host, s.to_host));
        let mut at = task::host_ref(w);
        at.group = s.from_host.clone();
        let renamed = Tmux { on: &on }.exists(&at).await;
        Tmux { on: &on }.rename(&at, &s.to_host).await?;
        crate::hosts::rename_launch_files(&on, &s.from_host, &s.to_host).await;
        if renamed {
            at.group = s.to_host.clone();
            done.push(Undo::Host(at, s.from_host.clone()));
        }
    }
    Ok(())
}

/// Apply the pending renames of `ws` now that its machine answers.
pub async fn apply_pending(place: &Place, ws: &WorkspaceRec, log: &Progress) -> Result<()> {
    let reg = Registry::open()?;
    for p in reg
        .pending()?
        .into_iter()
        .filter(|p| p.record_id == ws.id && p.kind == "rename" && !p.stuck())
    {
        let step: WsRename = serde_json::from_str(&p.args)?;
        let checked = check_target(place, &step).await;
        let applied = match checked {
            Ok(()) => apply(place, ws, &step, log).await.map(|_| ()),
            Err(e) => Err(e),
        };
        match applied {
            Ok(()) => {
                reg.move_workspace(
                    &ws.id,
                    Some(&step.to_path),
                    Some(&step.to_host),
                    step.branch.as_ref().map(|(_, b)| b.as_str()),
                )?;
                reg.pending_done(&p.id)?;
            }
            Err(e) => reg.pending_failed(&p.id, &format!("{e:#}"))?,
        }
    }
    Ok(())
}

/// Renames asked for inside sandboxes that the laptop has not applied yet:
/// `(workspace id, task name, new name)`.
pub fn requested_renames(f: &crate::model::Fleet) -> Vec<(String, String, String)> {
    f.task_views
        .iter()
        .filter(|t| !t.untracked)
        .flat_map(|t| t.workspaces.iter().map(move |w| (t, w)))
        .filter_map(|(t, w)| {
            let r = f.remote_ws.get(&w.id)?.rename.clone()?;
            (r != t.name && !t.old_names.contains(&r)).then(|| (w.id.clone(), t.name.clone(), r))
        })
        .collect()
}

/// The folder a renamed workspace moves to (tests).
pub fn target_path(p: &Path, old: &str, new: &str) -> PathBuf {
    let leaf = p
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    p.with_file_name(renamed_leaf(&leaf, old, new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_and_branches_follow_the_task_name() {
        assert_eq!(
            target_path(Path::new("/w/wip-x7k2"), "wip-x7k2", "fix-limit"),
            PathBuf::from("/w/fix-limit")
        );
        assert_eq!(
            target_path(Path::new("/w/wip-x7k2+claude"), "wip-x7k2", "fix-limit"),
            PathBuf::from("/w/fix-limit+claude")
        );
        assert_eq!(
            target_path(Path::new("/w/wip-x7k2b"), "wip-x7k2", "fix-limit"),
            PathBuf::from("/w/wip-x7k2b"),
            "only the exact name or name+workspace"
        );
        assert_eq!(
            renamed_branch("wip/x+claude", "wip/x", "fix/limit"),
            "fix/limit+claude"
        );
    }

    #[test]
    fn a_shell_is_not_a_running_agent() {
        for c in ["zsh", "-zsh", "sh", "bash", "fish", ""] {
            assert!(is_shell(c), "{c}");
        }
        for c in ["opencode", "claude", "codex", "node", "bun"] {
            assert!(!is_shell(c), "{c}");
        }
    }
}
