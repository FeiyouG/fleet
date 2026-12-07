//! `fleet task rename OLD NEW` (spec: tasks, "Rename"): the task, every workspace's folder
//! (a symlink stays at the old path, because running agents keep absolute paths) and host
//! session, on every machine. The branch is renamed only while it is not on the forge and
//! every workspace is reachable. A machine that cannot be reached gets a pending step,
//! applied the next time fleet reaches that workspace.

use super::task::{self, Place};
use super::Progress;
use crate::address::{self, Match};
use crate::config::Config;
use crate::hosts::{self, ProcessHost, Tmux};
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
    let wss = reg.workspaces(&task.id, true)?;

    // Reach every machine first: the branch is renamed only when all are reachable.
    let mut places: Vec<(WorkspaceRec, Option<Place>)> = vec![];
    for w in wss {
        let p = task::place_of(cfg, &w, project).await.ok();
        let p = match p {
            Some(p) if p.on().run(&["true"], None).await.is_ok() => Some(p),
            _ => None,
        };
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

    let mut first_path = None;
    for (w, place) in &places {
        let leaf = w
            .path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let to_path = w.path.with_file_name(renamed_leaf(&leaf, &task.name, new));
        let step = WsRename {
            from_path: w.path.clone(),
            to_path: to_path.clone(),
            from_host: w.host.clone(),
            to_host: hosts::group_name(new, &w.name),
            branch: match (&new_branch, &w.local_branch) {
                (Some((ob, nb)), Some(lb)) => Some((lb.clone(), renamed_branch(lb, ob, nb))),
                _ => None,
            },
            task_branch: new_branch.as_ref().map(|(_, nb)| nb.clone()),
        };
        first_path.get_or_insert(to_path.clone());
        match place {
            Some(p) => {
                apply(p, w, &step, log).await?;
                reg.move_workspace(
                    &w.id,
                    Some(&step.to_path),
                    Some(&step.to_host),
                    step.branch.as_ref().map(|(_, b)| b.as_str()),
                )?;
            }
            None => {
                log(&format!(
                    "{} is unreachable: {}/{} is renamed there when it is next reached",
                    w.machine_name, task.name, w.name
                ));
                reg.add_pending(
                    &w.id,
                    &w.machine_id,
                    "rename",
                    &serde_json::to_string(&step)?,
                )?;
            }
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

/// Do one workspace's rename on its machine.
pub async fn apply(place: &Place, w: &WorkspaceRec, s: &WsRename, log: &Progress) -> Result<()> {
    let on = place.on();
    let repo = place.repo.clone();
    if let Some((ob, nb)) = &s.branch {
        if ob != nb {
            log(&format!("git branch -m {ob} {nb}"));
            on.run(&["git", "branch", "-m", ob, nb], Some(&repo))
                .await?;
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
        log(&format!("git worktree move {from} {to}"));
        on.run(&["git", "worktree", "move", &from, &to], Some(&repo))
            .await?;
        // Keep the old absolute path valid for the running agent.
        on.run(&["ln", "-s", &to, &from], None).await?;
    }
    if s.from_host != s.to_host {
        log(&format!("host {} -> {}", s.from_host, s.to_host));
        Tmux { on: &on }
            .rename(&task::host_ref(w), &s.to_host)
            .await?;
    }
    Ok(())
}

/// Apply the pending steps of `ws` now that its machine answers.
pub async fn apply_pending(place: &Place, ws: &WorkspaceRec, log: &Progress) -> Result<()> {
    let reg = Registry::open()?;
    for p in reg
        .pending()?
        .into_iter()
        .filter(|p| p.record_id == ws.id && p.kind == "rename")
    {
        let step: WsRename = serde_json::from_str(&p.args)?;
        match apply(place, ws, &step, log).await {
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
}
