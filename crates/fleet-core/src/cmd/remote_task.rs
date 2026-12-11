//! Acting on a workspace on a cloud machine: attach, send, stop, plan, diff, close.
//! Everything goes through the machine (tmux and git there), the same commands fleet runs
//! locally.

use super::Progress;
use crate::config::{Config, MachineConfig};
use crate::hosts::{ProcessHost, Tmux, AGENT};
use crate::machines::{adapter_for, remote, MachineAdapter};
use crate::registry::{Registry, Task};
use anyhow::{bail, Context, Result};

/// The machine adapter and profile that reach a remote workspace.
pub struct Reach {
    pub profile: MachineConfig,
    pub adapter: Box<dyn MachineAdapter>,
    pub task: Task,
    /// Where the profile's credentials are read (nothing is read until a push).
    pub credentials: Box<dyn crate::credentials::CredentialStore>,
}

impl Reach {
    pub fn on(&self) -> remote::On<'_> {
        remote::On {
            adapter: self.adapter.as_ref(),
            id: self.task.machine_id.clone(),
        }
    }
    fn at(&self) -> crate::hosts::HostRef {
        crate::hosts::HostRef::new(&self.task.tmux_session, self.task.layout)
    }
}

/// The open remote workspace named by `name` (`task` or `task/workspace`), if there is one.
pub fn find(name: &str) -> Result<Option<Task>> {
    let reg = Registry::open()?;
    let t = match name.split_once('/') {
        Some((t, w)) => reg.get_workspace(t, w)?,
        None => reg.get(name)?,
    };
    Ok(t.filter(|t| t.is_remote()))
}

/// The open remote workspace behind a row's pane target (`<host>:…`). Host names are
/// unique, so the session identifies it.
pub fn find_by_pane(target: &str) -> Result<Option<Task>> {
    let session = target.split(':').next().unwrap_or(target);
    Ok(Registry::open()?
        .open_tasks()?
        .into_iter()
        .find(|t| t.is_remote() && t.tmux_session == session))
}

pub fn reach(cfg: &Config, task: Task) -> Result<Reach> {
    let profile = cfg.machine(&task.machine).with_context(|| {
        format!(
            "{} runs on profile `{}`, which is no longer in config",
            task.address(),
            task.machine
        )
    })?;
    let adapter = adapter_for(&profile)?;
    Ok(Reach {
        profile,
        adapter,
        task,
        credentials: crate::credentials::store(cfg),
    })
}

/// Push the profile's credentials before you use the machine (attach). A failure is returned
/// as a warning: you can still reach a machine whose credentials broke. Wakes a paused
/// machine (it is about to be attached anyway).
pub async fn refresh_credentials(r: &Reach) -> Option<String> {
    if r.profile.credentials.is_empty() {
        return None;
    }
    r.adapter.resume(&r.task.machine_id).await.ok();
    let res = crate::credentials::push(
        r.adapter.as_ref(),
        &r.task.machine_id,
        r.credentials.as_ref(),
        &r.profile.credentials,
    )
    .await;
    res.err()
        .map(|e| format!("credentials not pushed to {}: {e:#}", r.task.machine))
}

/// Attach to the workspace's agent (wakes the machine), after pushing its credentials.
pub async fn attach(r: &Reach) -> Result<()> {
    if let Some(w) = refresh_credentials(r).await {
        eprintln!("warning: {w}");
    }
    let name = if r.task.agent_id.is_some() {
        AGENT
    } else {
        "term-1"
    };
    let argv = crate::hosts::attach_argv(&r.at(), name, None);
    let tty = r.adapter.tty_command(&r.task.machine_id, &argv).await?;
    remote::open_tty(&tty, &r.task.address()).await
}

/// Type `text` into the agent. Per-message mode/model switches need the agent's local
/// control endpoint, which is inside the machine: refused, never silently dropped.
pub async fn send(r: &Reach, text: &str, mode: Option<&str>, model: Option<&str>) -> Result<()> {
    if mode.is_some() || model.is_some() {
        bail!(
            "a per-message mode/model is not supported for agents on cloud machines yet; send without --mode/--model, or change the model with fleet model"
        );
    }
    r.adapter.resume(&r.task.machine_id).await.ok();
    Tmux { on: &r.on() }.send_text(&r.at(), AGENT, text).await
}

/// End the agent's run (a fresh shell is left in its window; the workspace stays).
pub async fn stop(r: &Reach) -> Result<()> {
    r.adapter.resume(&r.task.machine_id).await.ok();
    Tmux { on: &r.on() }.reset(&r.at(), AGENT).await?;
    if let Some(a) = &r.task.agent_id {
        Registry::open()?.set_stopped(a, true, None)?;
    }
    Ok(())
}

/// A private link to the plan page (port `port` on the machine).
pub async fn plan_url(r: &Reach, port: u16) -> Result<String> {
    r.adapter.port_url(&r.task.machine_id, port).await
}

/// A new window on the machine with nvim's diff against `origin/<base>`, then attach.
pub async fn diff(r: &Reach, base: &str) -> Result<()> {
    r.adapter.resume(&r.task.machine_id).await.ok();
    let cmd = format!("nvim -c 'DiffviewOpen origin/{base}' || git diff origin/{base} | less -R");
    let host = Tmux { on: &r.on() };
    host.kill(&r.at(), Some("diff")).await.ok();
    host.spawn(&r.at(), "diff", &r.task.path, Some(&cmd))
        .await?;
    let argv = crate::hosts::attach_argv(&r.at(), "diff", None);
    let tty = r.adapter.tty_command(&r.task.machine_id, &argv).await?;
    remote::open_tty(&tty, &r.task.address()).await
}

/// What could be lost by closing: uncommitted files and commits not on any remote.
pub async fn unsaved(r: &Reach) -> Result<Vec<String>> {
    let on = r.on();
    let p = r.task.path.as_path();
    let mut out = vec![];
    let dirty = on.run(&["git", "status", "--porcelain"], Some(p)).await?;
    let n = dirty.lines().filter(|l| !l.trim().is_empty()).count();
    if n > 0 {
        out.push(format!("{n} uncommitted file(s)"));
    }
    let unpushed = on
        .exec(
            &["git", "log", "--oneline", "HEAD", "--not", "--remotes"],
            Some(p),
        )
        .await?;
    if unpushed.success() {
        let n = unpushed.stdout.lines().count();
        if n > 0 && r.task.kind == "start" {
            out.push(format!("{n} commit(s) on no remote (push first)"));
        }
    }
    Ok(out)
}

/// Close a remote workspace: refuse when work would be lost (unless `force`); its host
/// session, checkout and own branch go. The machine goes with the last workspace on it: of
/// its task for a per-task machine, of any task for a shared one.
pub async fn close(r: &Reach, force: bool, log: &Progress) -> Result<()> {
    let state = r.adapter.get(&r.task.machine_id).await;
    let reachable = match &state {
        Ok(m) => !matches!(m.state, crate::machines::MachineState::Gone),
        Err(_) => false,
    };
    if reachable && !force {
        r.adapter.resume(&r.task.machine_id).await.ok();
        let lost = unsaved(r).await?;
        if !lost.is_empty() {
            bail!(
                "{} on {}: {}; close --force to close anyway",
                r.task.address(),
                state.as_ref().map(|m| m.name.as_str()).unwrap_or("?"),
                lost.join(", ")
            );
        }
    }
    let reg = Registry::open()?;
    let others = reg
        .open_tasks()?
        .into_iter()
        .filter(|t| t.machine_id == r.task.machine_id && t.workspace_id != r.task.workspace_id)
        .collect::<Vec<_>>();
    let last_here = if r.profile.per_task {
        !others.iter().any(|t| t.task_id == r.task.task_id)
    } else {
        others.is_empty()
    };
    if reachable {
        if last_here {
            log(&format!(
                "delete machine {} (its last workspace)",
                r.task.machine_id
            ));
            r.adapter.destroy(&r.task.machine_id).await?;
        } else {
            let on = r.on();
            let layout = remote::Layout::new(&r.profile, &r.task.repo);
            log(&format!("kill host {} on {}", r.task.tmux_session, on.id));
            Tmux { on: &on }.kill(&r.at(), None).await.ok();
            let p = r.task.path.to_string_lossy().into_owned();
            log(&format!("worktree remove {p}"));
            on.run(
                &["git", "worktree", "remove", "--force", &p],
                Some(&layout.repo),
            )
            .await?;
            if let Some(b) = &r.task.local_branch {
                on.exec(&["git", "branch", "-D", b], Some(&layout.repo))
                    .await
                    .ok();
            }
        }
    } else {
        log(&format!(
            "{} is gone: closing the record only",
            r.task.machine_id
        ));
    }
    reg.close_workspace(&r.task.workspace_id)
}
