//! Tasks, workspaces, agents and terminals (spec: tasks, agents, process-host): create them
//! on any machine, and stop, restart, re-model, send to and attach to them by address.
//!
//! Every git and tmux command goes through the machine's adapter ([`On`]): the local adapter
//! runs it here, a cloud adapter on the sandbox. A workspace's name is reserved in the
//! registry before any machine is touched; a failure afterwards closes the reservation.

use super::launch::{self, Cleanup, LaunchFailed, Made};
use super::{free_port, ports, Progress};
use crate::address::{self, Address, Match, Target};
use crate::agents::{LaunchSpec, Mode, SendMsg};
use crate::config::{Config, MachineConfig, On as Preset, Project, ResolvedTask};
use crate::hosts::{self, HostRef, ProcessHost, Tmux, AGENT};
use crate::machines::{adapter_for, remote, MachineAdapter};
use crate::model::{Activity, AgentRow, ReviewRow, TaskView};
use crate::registry::{
    new_id, AgentRec, Layout, NewWorkspace, Registry, TaskRec, TerminalRec, WorkspaceRec,
};
use crate::slug;
use crate::snapshot::Engine;
use anyhow::{bail, Context, Result};
use chrono::Utc;
use std::path::{Path, PathBuf};

// ───────────────────────── machines ─────────────────────────

/// A machine commands run on, with where a project lives there.
pub struct Place {
    pub profile: MachineConfig,
    pub adapter: Box<dyn MachineAdapter>,
    /// The machine's id (`laptop`, `box_…`) and display name.
    pub id: String,
    pub name: String,
    /// The project's main clone on that machine.
    pub repo: PathBuf,
    /// Where workspaces of the project go.
    pub wt_dir: PathBuf,
}

impl Place {
    pub fn on(&self) -> remote::On<'_> {
        remote::On {
            adapter: self.adapter.as_ref(),
            id: self.id.clone(),
        }
    }
    pub fn is_local(&self) -> bool {
        self.profile.provider == "local"
    }
    async fn git(&self, cwd: &Path, args: &[&str]) -> Result<String> {
        let mut argv = vec!["git"];
        argv.extend_from_slice(args);
        self.on().run(&argv, Some(cwd)).await
    }
    async fn git_ok(&self, cwd: &Path, args: &[&str]) -> bool {
        let mut argv = vec!["git"];
        argv.extend_from_slice(args);
        self.on()
            .exec(&argv, Some(cwd))
            .await
            .map(|o| o.success())
            .unwrap_or(false)
    }
}

fn local_place(profile: MachineConfig, project: &Project) -> Result<Place> {
    Ok(Place {
        id: profile.name.clone(),
        name: profile.name.clone(),
        adapter: adapter_for(&profile)?,
        repo: project.repo.clone(),
        wt_dir: project.worktrees_dir(),
        profile,
    })
}

/// The machine for a new workspace of `task` on `profile`: the laptop; else the sandbox the
/// task already uses on that profile (found through its workspaces, woken when paused); else
/// a new or shared one (spec: tasks, "Cloud sandboxes per task"). Prepared and configured.
pub async fn place_for(
    engine: &Engine,
    project: &Project,
    profile: MachineConfig,
    task: &TaskRec,
    agent: Option<&crate::config::ResolvedAgent>,
    log: &Progress,
) -> Result<Place> {
    if profile.provider == "local" {
        return local_place(profile, project);
    }
    let cfg = &engine.config;
    let adapter = adapter_for(&profile)?;
    let reg = Registry::open()?;
    let reuse = reg
        .workspaces(&task.id, true)?
        .into_iter()
        .find(|w| w.machine == profile.name && w.is_remote());
    // Read first: a credential that fails to read stops here, before a machine exists.
    let creds = crate::credentials::read_for_profile(cfg, &profile).await?;
    let m = match reuse {
        Some(w) => {
            adapter.resume(&w.machine_id).await.ok();
            adapter.get(&w.machine_id).await?
        }
        None => remote::acquire(&profile, adapter.as_ref(), &task.id, &task.name, log).await?,
    };
    let on = remote::On {
        adapter: adapter.as_ref(),
        id: m.id.clone(),
    };
    remote::deliver_credentials(&on, &m.name, &creds, log).await?;
    let layout = remote::Layout::new(&profile, &project.name);
    let origin = crate::worktrees::git::remote_url(&project.repo, "origin")
        .await
        .context("the repo has no `origin` remote to clone on the machine")?;
    log(&format!(
        "prepare {} (tmux, git, {})",
        m.name,
        layout.repo.display()
    ));
    remote::prepare(&on, &layout, &origin).await?;
    let fallback;
    let agent = match agent {
        Some(a) => Some(a),
        None => {
            fallback = cfg.agent(&cfg.defaults_for(Some(project)).agent, Some(project));
            fallback.as_ref()
        }
    };
    if let Some(a) = agent {
        match remote::configure_fleet(&on, &profile, &layout, &project.name, a).await {
            Ok(true) => log("agent state: published by fleet on the machine"),
            Ok(false) => log(
                "agent state: unknown on the laptop (no fleet on the machine, or no provider key there: publish_key or a pushed credential)",
            ),
            Err(e) => log(&format!(
                "agent state: could not configure fleet on the machine: {e:#}"
            )),
        }
    }
    Ok(Place {
        id: m.id.clone(),
        name: m.name.clone(),
        adapter,
        repo: layout.repo.clone(),
        wt_dir: layout.workdir.join("wt"),
        profile,
    })
}

/// The machine an existing workspace is on (woken when paused).
pub async fn place_of(cfg: &Config, ws: &WorkspaceRec, project: &Project) -> Result<Place> {
    let profile = cfg.machine(&ws.machine).with_context(|| {
        format!(
            "workspace on profile `{}`, which is no longer in config",
            ws.machine
        )
    })?;
    if profile.provider == "local" {
        return local_place(profile, project);
    }
    let adapter = adapter_for(&profile)?;
    adapter.resume(&ws.machine_id).await.ok();
    let layout = remote::Layout::new(&profile, &project.name);
    let place = Place {
        id: ws.machine_id.clone(),
        name: ws.machine_name.clone(),
        adapter,
        repo: layout.repo.clone(),
        wt_dir: layout.workdir.join("wt"),
        profile,
    };
    // A rename that waited for this machine is applied now that fleet reaches it (spec:
    // tasks, "Safe rename").
    let has_pending = Registry::open()
        .and_then(|r| r.pending())
        .map(|v| {
            v.iter()
                .any(|p| p.record_id == ws.id && p.kind == "rename" && !p.stuck())
        })
        .unwrap_or(false);
    if has_pending && place.on().run(&["true"], None).await.is_ok() {
        super::rename::apply_pending(&place, ws, &super::quiet())
            .await
            .ok();
    }
    Ok(place)
}

pub fn host_ref(ws: &WorkspaceRec) -> HostRef {
    HostRef::new(&ws.host, ws.layout)
}

// ───────────────────────── presets ─────────────────────────

/// What to start an agent with; `None` fields fall back to the preset, then the defaults.
#[derive(Debug, Clone, Default)]
pub struct AgentChoice {
    pub agent: Option<String>,
    pub mode: Option<String>,
    pub model: Option<String>,
    pub skills: Option<Vec<PathBuf>>,
    pub machine: Option<String>,
}

/// A preset resolved for one project with the user's overrides.
pub fn resolve_preset(
    cfg: &Config,
    project: &Project,
    preset: &str,
    c: &AgentChoice,
) -> Result<ResolvedTask> {
    let project_ref = Some(project);
    let mut t = cfg.task(preset, project_ref)?;
    if let Some(a) = &c.agent {
        t.agent = cfg.agent(a, project_ref).with_context(|| {
            format!(
                "agent `{a}` is not defined (agents: {})",
                cfg.agent_names(project_ref).join(", ")
            )
        })?;
        if c.model.is_none() {
            t.model = t.agent.model.clone();
        }
    }
    if !t.agent.enabled {
        bail!("agent `{}` is disabled in config", t.agent.name);
    }
    if let Some(m) = &c.mode {
        t.mode = m.clone();
    }
    if let Some(m) = &c.model {
        t.model = Some(m.clone());
    }
    if let Some(sk) = &c.skills {
        t.skills = sk.clone();
    }
    if let Some(m) = &c.machine {
        t.machine = machine(cfg, m)?;
    }
    Ok(t)
}

pub fn machine(cfg: &Config, name: &str) -> Result<MachineConfig> {
    cfg.machine(name).with_context(|| {
        format!(
            "machine `{name}` is not defined (machines: {})",
            cfg.machines.keys().cloned().collect::<Vec<_>>().join(", ")
        )
    })
}

// ───────────────────────── git setup per workspace ─────────────────────────

/// The pre-push hook every start workspace gets (spec: tasks, "Push guard rails"): run the
/// project's own pre-push hook, then refuse pushes of `+` branches and non-fast-forward
/// pushes, unless `FLEET_ALLOW_FORCE=1`.
pub const PRE_PUSH: &str = r#"#!/bin/sh
# fleet: guard rails for a workspace (spec: tasks, "Push guard rails").
input=$(cat)
common=$(git rev-parse --git-common-dir)
orig=$(git config --file "$common/config" --get core.hooksPath || echo "$common/hooks")
if [ -x "$orig/pre-push" ]; then
  printf '%s\n' "$input" | "$orig/pre-push" "$@" || exit $?
fi
[ "${FLEET_ALLOW_FORCE:-}" = 1 ] && exit 0
zero=0000000000000000000000000000000000000000
printf '%s\n' "$input" | while read -r lref lsha rref rsha; do
  [ -z "$rref" ] && continue
  case "$rref" in
    *+*) echo "fleet: refusing to push ${rref#refs/heads/}: workspace branches stay local; plain git push targets the task branch" >&2; exit 1;;
  esac
  [ "$lsha" = "$zero" ] && continue
  [ "$rsha" = "$zero" ] && continue
  if ! git merge-base --is-ancestor "$rsha" "$lsha" 2>/dev/null; then
    echo "fleet: force push to ${rref#refs/heads/} refused (set FLEET_ALLOW_FORCE=1 to override)" >&2
    exit 1
  fi
done
"#;

/// Write the hook on the machine and point the workspace at it; set plain push and pull to
/// the task branch (per worktree, so the main checkout is untouched).
async fn configure_workspace(
    place: &Place,
    dir: &Path,
    local: &str,
    task_branch: &str,
) -> Result<()> {
    let hooks = if place.is_local() {
        let d = crate::config::data_dir().join("hooks");
        std::fs::create_dir_all(&d)?;
        let f = d.join("pre-push");
        std::fs::write(&f, PRE_PUSH)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755))?;
        }
        d.to_string_lossy().into_owned()
    } else {
        let script = format!(
            "set -e\nd=\"$HOME/.local/share/fleet/hooks\"\nmkdir -p \"$d\"\nprintf %s {} > \"$d/pre-push\"\nchmod 755 \"$d/pre-push\"\necho \"$d\"",
            shell_words::quote(PRE_PUSH)
        );
        place.on().bash(&script).await?.trim().to_string()
    };
    place
        .git(dir, &["config", "extensions.worktreeConfig", "true"])
        .await?;
    place
        .git(dir, &["config", "--worktree", "push.default", "upstream"])
        .await?;
    place
        .git(
            dir,
            &["config", &format!("branch.{local}.remote"), "origin"],
        )
        .await?;
    place
        .git(
            dir,
            &[
                "config",
                &format!("branch.{local}.merge"),
                &format!("refs/heads/{task_branch}"),
            ],
        )
        .await?;
    place
        .git(dir, &["config", "--worktree", "core.hooksPath", &hooks])
        .await?;
    Ok(())
}

// ───────────────────────── workspaces ─────────────────────────

/// How a new workspace's checkout starts.
#[derive(Debug, Clone)]
pub enum Checkout {
    /// A brand-new task: the task branch from `origin/<base>`.
    Fresh { base: String },
    /// An existing start task: the task branch (or a `+` branch from it).
    Branch,
    /// A review: detached at this commit (fetched with `refspec` first).
    Detached { refspec: String },
}

/// An agent to start in a new workspace.
pub struct AgentPlan {
    pub preset: ResolvedTask,
    pub prompt: String,
    /// The review, for a review task's brief.
    pub review: Option<ReviewRow>,
}

/// What [`spawn_workspace`] made.
#[derive(Debug, Clone)]
pub struct Spawned {
    pub task: String,
    pub workspace: WorkspaceRec,
    pub agent: Option<AgentRec>,
    pub address: String,
    pub reviewed_sha: Option<String>,
}

/// Reserve, check out, host and (optionally) start an agent: one new workspace. On failure
/// what this launch made is undone (spec: tasks, "Failed launch") and the error is a
/// [`LaunchFailed`] (not yet recorded: the caller sets its retry command, see
/// [`launch::report`]).
#[allow(clippy::too_many_arguments)]
pub async fn spawn_workspace(
    engine: &Engine,
    project: &Project,
    task: &TaskRec,
    place: &Place,
    name: &str,
    checkout: Checkout,
    agent: Option<AgentPlan>,
    log: &Progress,
) -> Result<Spawned> {
    let mut made = Made::default();
    let r = spawn_steps(
        engine, project, task, place, name, checkout, agent, &mut made, log,
    )
    .await;
    let e = match r {
        Ok(s) => return Ok(s),
        Err(e) => e,
    };
    let cleanup = undo_launch(place, &made, log).await;
    if let Some(id) = &made.ws_id {
        // Best effort: a registry that can't open must not replace the launch's own error.
        if let Ok(r) = Registry::open() {
            r.close_workspace(id).ok();
        }
    }
    Err(LaunchFailed {
        at: Utc::now(),
        task: task.name.clone(),
        project: task.project.clone(),
        machine: place.name.clone(),
        step: made.step.clone(),
        cause: format!("{e:#}"),
        cleanup,
        retry: format!("fleet agent add {}", task.name),
        prompt_kept: false,
        notes: made.notes.clone(),
        steps: made.timeline(),
        kept: (!place.is_local()).then(|| launch::kept_machine(&place.name)),
    }
    .into())
}

/// Undo what a failed launch made, in reverse order, each step best effort: the host
/// session, the worktree, and a branch only this launch created.
pub async fn undo_launch(place: &Place, made: &Made, log: &Progress) -> Vec<Cleanup> {
    let on = place.on();
    let mut out = vec![];
    let quote = |s: &str| shell_words::quote(s).into_owned();
    let by_hand = |cmd: String| {
        if place.is_local() {
            cmd
        } else {
            format!("on {}: {cmd}", place.name)
        }
    };
    if let Some(at) = &made.session {
        log(&format!("undo: end host {}", at.group));
        let r = Tmux { on: &on }.kill(at, None).await;
        hosts::remove_launch_files(&on, &at.group).await;
        out.push(Cleanup {
            what: format!("tmux session {}", at.group),
            result: r.map_err(|e| format!("{e:#}")),
            manual: by_hand(format!(
                "tmux kill-session -t {}",
                quote(&format!("={}", at.group))
            )),
        });
    }
    let repo = place.repo.to_string_lossy().into_owned();
    if let Some(dir) = &made.worktree {
        let d = dir.to_string_lossy().into_owned();
        log(&format!("undo: worktree remove --force {d}"));
        let r = on
            .run(
                &["git", "worktree", "remove", "--force", &d],
                Some(&place.repo),
            )
            .await;
        if r.is_err() {
            on.run(&["git", "worktree", "prune"], Some(&place.repo))
                .await
                .ok();
        }
        out.push(Cleanup {
            what: format!(
                "worktree {}",
                if place.is_local() {
                    super::txn::tilde(dir)
                } else {
                    d.clone()
                }
            ),
            result: r.map(|_| ()).map_err(|e| format!("{e:#}")),
            manual: by_hand(format!(
                "git -C {} worktree remove --force {}",
                quote(&repo),
                quote(&d)
            )),
        });
    }
    if let Some(b) = &made.branch {
        log(&format!("undo: branch -D {b}"));
        let r = on.run(&["git", "branch", "-D", b], Some(&place.repo)).await;
        out.push(Cleanup {
            what: format!("branch {b}"),
            result: r.map(|_| ()).map_err(|e| format!("{e:#}")),
            manual: by_hand(format!("git -C {} branch -D {}", quote(&repo), quote(b))),
        });
    }
    out
}

/// Make sure the host session `at` is this launch's to make (and so to undo): a session of
/// that name owned by another open workspace on the machine stops the launch (`v1.2` and
/// `v1_2` share `v1_2+opencode`); one nobody owns is a leftover (an earlier failed launch)
/// and is removed first.
async fn claim_session(
    host: &Tmux<'_>,
    at: &HostRef,
    place: &Place,
    ws: &WorkspaceRec,
    made: &mut Made,
    log: &Progress,
) -> Result<()> {
    if !host.exists(at).await {
        return Ok(());
    }
    let owner = Registry::open()?
        .all_open_workspaces()?
        .into_iter()
        .find(|w| w.id != ws.id && w.machine_id == place.id && w.host == at.group);
    if let Some(w) = owner {
        let reg = Registry::open()?;
        let task = reg
            .task_by_id(&w.task_id)?
            .map(|t| t.name)
            .unwrap_or_else(|| w.task_id.clone());
        bail!(
            "tmux session {} is already used by {task}/{} on {}; pick another task name",
            at.group,
            w.name,
            place.name
        );
    }
    made.note(
        log,
        format!(
            "tmux session {} was left over (no open workspace has it): ending it first",
            at.group
        ),
    );
    host.kill(at, None).await
}

#[allow(clippy::too_many_arguments)]
async fn spawn_steps(
    engine: &Engine,
    project: &Project,
    task: &TaskRec,
    place: &Place,
    name: &str,
    checkout: Checkout,
    agent: Option<AgentPlan>,
    made: &mut Made,
    log: &Progress,
) -> Result<Spawned> {
    let cfg = &engine.config;
    // Before anything is made on the machine: a refused model leaves nothing behind.
    if let Some(p) = &agent {
        if !place.is_local() {
            made.step(format!("checking the model on {}", place.name));
        }
        check_model_on(place, &p.preset, &mut made.notes, log).await?;
    }
    made.step("reserving the workspace");
    let mut reg = Registry::open()?;
    let open = reg.workspaces(&task.id, true)?;
    // A start task with no open workspace anywhere may start its branch from the base again
    // when the branch is neither here nor on the forge (a launch that failed and was undone).
    let may_start_fresh = open.is_empty() && task.kind == "start" && task.base.is_some();
    let siblings: Vec<WorkspaceRec> = open
        .into_iter()
        .filter(|w| w.machine_id == place.id)
        .collect();
    let first_here = siblings.is_empty();
    let folder = if first_here && !place.wt_dir.join(&task.name).exists() {
        task.name.clone()
    } else {
        format!("{}+{name}", task.name)
    };
    let local_branch = match (&checkout, &task.branch) {
        (Checkout::Detached { .. }, _) | (_, None) => None,
        (_, Some(b)) if folder == task.name => Some(b.clone()),
        (_, Some(b)) => Some(format!("{b}+{name}")),
    };
    let ws_id = new_id("w");
    let agent_rec = agent.as_ref().map(|p| AgentRec {
        id: new_id("a"),
        task_id: task.id.clone(),
        workspace_id: ws_id.clone(),
        name: name.to_string(),
        harness: p.preset.agent.harness.clone(),
        profile: p.preset.agent.name.clone(),
        model: p.preset.model.clone(),
        mode: Some(p.preset.mode.clone()),
        conversation_id: None,
        port: free_port().ok(),
        prompt: Some(p.prompt.clone()),
        brief_sha: None,
        stopped: false,
        stopped_while: None,
        created_at: Utc::now(),
        closed_at: None,
    });
    let terminal_cmd = cfg.defaults_for(Some(project)).left_pane;
    let n = reg.add_workspace(NewWorkspace {
        ws: WorkspaceRec {
            id: ws_id.clone(),
            task_id: task.id.clone(),
            name: name.to_string(),
            machine: place.profile.name.clone(),
            machine_id: place.id.clone(),
            machine_name: place.name.clone(),
            path: place.wt_dir.join(&folder),
            old_paths: vec![],
            local_branch,
            host: hosts::group_name(&task.name, name),
            layout: Layout::Windows,
            reviewed_sha: None,
            created_at: Utc::now(),
            closed_at: None,
        },
        agent: agent_rec,
        terminals: vec![TerminalRec {
            id: new_id("x"),
            workspace_id: ws_id.clone(),
            name: "term-1".into(),
            command: terminal_cmd.clone().filter(|c| !c.is_empty()),
            created_at: Utc::now(),
            closed_at: None,
        }],
    })?;
    let ws = n.ws.clone();
    made.ws_id = Some(ws.id.clone());
    let address = format!("{}/{}", task.name, ws.name);
    let reviewed =
        checkout_workspace(place, task, &ws, &checkout, may_start_fresh, made, log).await?;
    if let Some(sha) = &reviewed {
        reg.set_reviewed(&ws.id, sha)?;
    }
    let host = Tmux { on: &place.on() };
    let at = host_ref(&ws);
    made.step(format!("opening tmux session {}", ws.host));
    claim_session(&host, &at, place, &ws, made, log).await?;
    log(&format!("host {} on {}: term-1", ws.host, place.name));
    made.session = Some(at.clone());
    host.spawn(&at, "term-1", &ws.path, terminal_cmd.as_deref())
        .await?;
    // Windows made later (terminals) inherit it; the agent exports it itself.
    host.set_env(&at, WS_ENV, &ws.id).await.ok();
    if let (Some(plan), Some(a)) = (&agent, &n.agent) {
        made.step("reserving a port");
        let pp = port_plan(engine, place, &ws, a, plan, log).await?;
        let port = settle_port(place, a, pp.as_ref(), std::time::Duration::ZERO, log).await?;
        made.step(format!("checking mode/model with {}", a.profile));
        let line = launch_line(
            engine,
            project,
            task,
            &ws,
            a,
            plan,
            None,
            port,
            place,
            &mut made.notes,
            log,
        )
        .await?;
        made.step(format!("starting the agent in tmux session {}", ws.host));
        log(&format!("start {} ({})", address, a.profile));
        host.spawn(&at, AGENT, &ws.path, Some(&line)).await?;
    }
    Ok(Spawned {
        task: task.name.clone(),
        workspace: ws,
        agent: n.agent,
        address,
        reviewed_sha: reviewed,
    })
}

/// The git half of a new workspace. Returns the reviewed commit for a review checkout.
/// Records in `made` the worktree once added and a branch it created from the base or as a
/// workspace's own `+` branch (never the task branch fetched from the forge, never a review).
async fn checkout_workspace(
    place: &Place,
    task: &TaskRec,
    ws: &WorkspaceRec,
    checkout: &Checkout,
    may_start_fresh: bool,
    made: &mut Made,
    log: &Progress,
) -> Result<Option<String>> {
    made.step("making the worktree's folder");
    let dir = ws.path.to_string_lossy().into_owned();
    if ws.path.exists() && place.is_local() {
        bail!("{} already exists", ws.path.display());
    }
    if place.is_local() {
        if let Some(parent) = ws.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
    } else if let Some(parent) = ws.path.parent() {
        let p = parent.to_string_lossy().into_owned();
        place.on().run(&["mkdir", "-p", &p], None).await?;
    }
    let repo = place.repo.clone();
    match checkout {
        Checkout::Detached { refspec } => {
            made.step("fetching the review");
            log(&format!("fetch origin {refspec} on {}", place.name));
            place
                .git(&repo, &["fetch", "--quiet", "origin", refspec])
                .await?;
            let sha = place
                .git(&repo, &["rev-parse", "FETCH_HEAD"])
                .await?
                .trim()
                .to_string();
            made.step("creating the worktree");
            log(&format!(
                "worktree add --detach {dir} {}",
                &sha[..sha.len().min(8)]
            ));
            place
                .git(&repo, &["worktree", "add", "--detach", &dir, &sha])
                .await?;
            made.worktree = Some(ws.path.clone());
            Ok(Some(sha))
        }
        Checkout::Fresh { base } => {
            let b = task
                .branch
                .as_deref()
                .context("a start task has a branch")?;
            fresh_from_base(place, ws, b, b, base, made, log).await?;
            Ok(None)
        }
        Checkout::Branch => {
            let b = task
                .branch
                .as_deref()
                .context("a start task has a branch")?;
            let local = ws.local_branch.clone().unwrap_or_else(|| b.to_string());
            let have_local = place
                .git_ok(
                    &repo,
                    &[
                        "rev-parse",
                        "--verify",
                        "--quiet",
                        &format!("refs/heads/{b}"),
                    ],
                )
                .await;
            let on_forge = if have_local {
                true
            } else {
                made.step(format!("fetching origin/{b}"));
                let on_forge = forge_has_branch(place, b).await?;
                if on_forge {
                    log(&format!("fetch origin {b} on {}", place.name));
                    place.git(&repo, &["fetch", "--quiet", "origin", b]).await?;
                }
                on_forge
            };
            if !on_forge {
                // Nowhere: here, on the forge, or in an open workspace. Its first launch
                // failed and was undone (or it was never pushed and closed): start it again
                // from the base, as `fleet new` does.
                match (&task.base, may_start_fresh) {
                    (Some(base), true) => {
                        made.note(
                            log,
                            format!(
                                "{b} is not on the forge and no workspace has it: starting it from origin/{base}"
                            ),
                        );
                        fresh_from_base(place, ws, &local, b, base, made, log).await?;
                        return Ok(None);
                    }
                    _ => bail!(
                        "{b} is not on the forge yet, so {} cannot check it out; push it from the workspace that has it first (fleet push {}/<workspace>)",
                        place.name,
                        task.name
                    ),
                }
            }
            made.step("creating the worktree");
            if local == b {
                if have_local {
                    log(&format!("worktree add {dir} {b}"));
                    place.git(&repo, &["worktree", "add", &dir, b]).await?;
                } else {
                    log(&format!("worktree add -b {b} {dir} origin/{b}"));
                    place
                        .git(
                            &repo,
                            &[
                                "worktree",
                                "add",
                                "--no-track",
                                "-b",
                                b,
                                &dir,
                                &format!("origin/{b}"),
                            ],
                        )
                        .await?;
                }
            } else {
                // Fetched above when there is no local copy.
                let from = if have_local {
                    b.to_string()
                } else {
                    format!("origin/{b}")
                };
                log(&format!("worktree add -b {local} {dir} {from}"));
                place
                    .git(
                        &repo,
                        &["worktree", "add", "--no-track", "-b", &local, &dir, &from],
                    )
                    .await?;
                // The workspace's own `+` branch: nothing else has it.
                made.branch = Some(local.clone());
            }
            made.worktree = Some(ws.path.clone());
            made.step("configuring the worktree");
            configure_workspace(place, &ws.path, &local, b).await?;
            Ok(None)
        }
    }
}

/// Whether `origin` has branch `b`. Only a definite "no" (`ls-remote --exit-code` exits 2)
/// is `false`: a network or auth failure is an error, never taken for a missing branch.
async fn forge_has_branch(place: &Place, b: &str) -> Result<bool> {
    let out = place
        .on()
        .exec(
            &[
                "git",
                "ls-remote",
                "--exit-code",
                "origin",
                &format!("refs/heads/{b}"),
            ],
            Some(&place.repo),
        )
        .await?;
    match out.code {
        0 => Ok(true),
        2 => Ok(false),
        _ => bail!(
            "could not ask the forge whether {b} exists (git ls-remote exited {}): {}",
            out.code,
            out.stderr.trim()
        ),
    }
}

/// A worktree on a new branch `local` from `origin/<base>` (a new task, or a start task whose
/// branch is nowhere), pushing and pulling `task_branch`.
async fn fresh_from_base(
    place: &Place,
    ws: &WorkspaceRec,
    local: &str,
    task_branch: &str,
    base: &str,
    made: &mut Made,
    log: &Progress,
) -> Result<()> {
    let repo = place.repo.clone();
    let dir = ws.path.to_string_lossy().into_owned();
    made.step(format!("fetching origin/{base}"));
    log(&format!("fetch origin {base} on {}", place.name));
    place
        .git(&repo, &["fetch", "--quiet", "origin", base])
        .await?;
    let start = format!("origin/{base}");
    made.step("creating the worktree");
    log(&format!("worktree add -b {local} {dir} {start}"));
    place
        .git(
            &repo,
            &["worktree", "add", "--no-track", "-b", local, &dir, &start],
        )
        .await?;
    made.worktree = Some(ws.path.clone());
    made.branch = Some(local.to_string());
    made.step("configuring the worktree");
    configure_workspace(place, &ws.path, local, task_branch).await
}

// ───────────────────────── agents ─────────────────────────

/// The other open agents of a task, as the brief lists them: `opencode on laptop, …`.
fn coworkers(reg: &Registry, task: &TaskRec, except_ws: &str) -> String {
    let wss = reg.workspaces(&task.id, true).unwrap_or_default();
    reg.agents(&task.id, true)
        .unwrap_or_default()
        .iter()
        .filter(|a| a.workspace_id != except_ws)
        .map(|a| {
            let m = wss
                .iter()
                .find(|w| w.id == a.workspace_id)
                .map(|w| w.machine_name.clone())
                .unwrap_or_default();
            format!("{} on {m}", a.name)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The facts an agent of `task` in `ws` is started with.
pub fn facts_for(
    reg: &Registry,
    project: &Project,
    task: &TaskRec,
    ws: &WorkspaceRec,
    agent: &str,
    review: Option<&ReviewRow>,
) -> super::prompt::Facts {
    let mut f = super::prompt::Facts {
        slug: task.name.clone(),
        repo: project.name.clone(),
        branch: task.branch.clone().unwrap_or_default(),
        base: task.base.clone().unwrap_or_else(|| project.base.clone()),
        agent: agent.to_string(),
        temp_slug: slug::is_temp(&task.name),
        workspace: ws.name.clone(),
        machine: ws.machine_name.clone(),
        local_branch: ws.local_branch.clone().unwrap_or_default(),
        goal: task.prompt.clone().unwrap_or_default(),
        context: task.context.clone().unwrap_or_default(),
        coworkers: coworkers(reg, task, &ws.id),
        ..Default::default()
    };
    if let Some(r) = review {
        f.review_id = r.display_id.clone();
        f.review_url = r.url.clone();
        f.review_title = r.title.clone();
        f.source_branch = r.source_branch.clone();
        f.target_branch = r.target_branch.clone();
        if task.kind == "review" {
            f.branch = r.source_branch.clone();
            f.base = r.target_branch.clone();
        }
        f.review = format!(", MR {} ({})", r.display_id, r.url);
    }
    f
}

/// Where an agent of a harness that listens on a port will listen this launch (spec: agents,
/// "Agent port"). `None` for harnesses without a port.
async fn port_plan(
    engine: &Engine,
    place: &Place,
    ws: &WorkspaceRec,
    a: &AgentRec,
    plan: &AgentPlan,
    log: &Progress,
) -> Result<Option<ports::PortPlan>> {
    let serves = engine
        .adapter_for_agent(&plan.preset.agent)
        .is_some_and(|ad| ad.serves_port());
    if !serves {
        return Ok(None);
    }
    let mut paths = vec![ws.path.clone()];
    paths.extend(ws.old_paths.iter().cloned());
    ports::plan(&place.on(), a.port, &a.harness, &paths, log)
        .await
        .map(Some)
}

/// Carry out a port plan once the old run (if any) was told to end: wait `grace` for a
/// leftover to exit, stop it otherwise, and record a new port. Returns the port to launch on.
async fn settle_port(
    place: &Place,
    a: &AgentRec,
    pp: Option<&ports::PortPlan>,
    grace: std::time::Duration,
    log: &Progress,
) -> Result<u16> {
    let Some(p) = pp else {
        return Ok(a.port.unwrap_or(0));
    };
    if let Some(pid) = p.stale {
        ports::stop_stale(&place.on(), pid, grace, log).await?;
    }
    if p.changed {
        Registry::open()?.set_agent_run(&a.id, None, None, Some(p.port))?;
    }
    Ok(p.port)
}

/// On a cloud machine opencode does not refuse a model it can't use: it quietly falls back to
/// another provider it has a login for. Check the machine's own list (laptop: a no-op; the
/// local check is the harness's `choices`).
async fn check_model_on(
    place: &Place,
    preset: &ResolvedTask,
    notes: &mut Vec<String>,
    log: &Progress,
) -> Result<()> {
    if place.is_local() || preset.agent.harness != "opencode" {
        return Ok(());
    }
    let Some(model) = preset.model.as_deref() else {
        return Ok(());
    };
    match remote::opencode_models(&place.on(), &preset.agent.bin, &place.repo).await {
        Ok(models) => match remote::missing_model(model, &models, &place.name) {
            Some(why) => bail!(why),
            None => Ok(()),
        },
        Err(e) => {
            let w = format!(
                "could not list models on {} ({e:#}); not checking",
                place.name
            );
            log(&w);
            notes.push(w);
            Ok(())
        }
    }
}

/// The shell line that starts (or, with `resume`, continues) an agent in its workspace.
#[allow(clippy::too_many_arguments)]
async fn launch_line(
    engine: &Engine,
    project: &Project,
    task: &TaskRec,
    ws: &WorkspaceRec,
    a: &AgentRec,
    plan: &AgentPlan,
    resume: Option<String>,
    port: u16,
    place: &Place,
    notes: &mut Vec<String>,
    log: &Progress,
) -> Result<String> {
    let reg = Registry::open()?;
    let adapter = engine
        .adapter_for_agent(&plan.preset.agent)
        .with_context(|| format!("unknown harness `{}`", plan.preset.agent.harness))?;
    let mode = Mode::parse(&plan.preset.mode).context("empty mode")?;
    // Modes and models depend on the project, not the checkout: ask in the main clone, as
    // before 0.4 (also: no harness process starts inside a fresh workspace before its agent).
    if place.is_local() && resume.is_none() {
        match adapter.choices(&project.repo).await {
            Ok(c) => c.check(Some(mode.as_str()), plan.preset.model.as_deref())?,
            Err(e) => {
                // A likely cause of a launch that fails right after: keep it for the record.
                let w = format!(
                    "could not list {} modes/models ({e:#}); not checking",
                    a.profile
                );
                log(&w);
                notes.push(w);
            }
        }
    }
    if resume.is_none() {
        check_model_on(place, &plan.preset, notes, log).await?;
    }
    let skills: Vec<String> = if place.is_local() {
        let mut v = vec![];
        for sk in &plan.preset.skills {
            match adapter.prepare_skill(sk) {
                Ok(n) => v.push(n),
                Err(e) => log(&format!("skill {}: {e:#}; not loaded", sk.display())),
            }
        }
        v
    } else if plan.preset.skills.is_empty() {
        vec![]
    } else {
        // The skills live on this computer: copy them into the harness's skill folder there.
        match adapter
            .skill_dirs()
            .first()
            .and_then(|d| remote::home_relative(d))
        {
            Some(rel) => {
                log(&format!(
                    "skills on {}: copying {}",
                    place.name,
                    plan.preset.skills.len()
                ));
                remote::ship_skills(&place.on(), &plan.preset.skills, &rel, log).await
            }
            None => {
                log("skills: the harness's skill folder is outside your home; not copied");
                vec![]
            }
        }
    };
    let mut facts = facts_for(&reg, project, task, ws, &a.profile, plan.review.as_ref());
    // Only the first agent of a `wip-` task renames it.
    if facts.temp_slug && reg.agents(&task.id, false)?.len() > 1 {
        facts.temp_slug = false;
    }
    let defaults = engine.config.defaults_for(Some(project));
    let template = if task.kind == "review" {
        &defaults.brief_review
    } else {
        &defaults.brief
    };
    let brief = super::prompt::brief(template, &facts);
    let sha = super::prompt::brief_sha(&facts);
    let (system, prompt) = match &resume {
        None => {
            let mut system = super::prompt::system(&plan.preset, &facts, &skills);
            if !brief.is_empty() {
                system = format!("{system}\n\n{brief}");
            }
            (system, plan.prompt.clone())
        }
        // A resumed conversation hears the brief again only when it changed.
        Some(_) if a.brief_sha.as_deref() != Some(sha.as_str()) && !brief.is_empty() => (
            String::new(),
            format!(
                "The task changed. Current brief:\n{brief}\n\n{}",
                plan.prompt
            ),
        ),
        Some(_) => (String::new(), plan.prompt.clone()),
    };
    reg.set_brief(&a.id, &sha)?;
    let line = adapter.launch(&LaunchSpec {
        cwd: ws.path.clone(),
        mode,
        model: plan.preset.model.clone(),
        system,
        prompt,
        port,
        resume,
        // The chat's socket lives in this computer's data dir: only a local agent has one.
        agent_id: place.is_local().then(|| a.id.clone()),
    });
    // The agent and everything it runs know their workspace (a `fleet task rename` in a
    // sandbox is published for the laptop to apply).
    // On a cloud machine Plannotator sees SSH_CONNECTION (the machine's exec comes in over
    // ssh) and serves every plan on one fixed port, 19432: the second agent's plan can't
    // start. Port 0 gives each its own; the publisher finds a plan's port per process.
    let env = if place.is_local() {
        String::new()
    } else {
        "export PLANNOTATOR_PORT=0; ".to_string()
    };
    Ok(format!("{env}export {WS_ENV}={}; {line}", ws.id))
}

/// The host variable naming the workspace a group hosts.
pub const WS_ENV: &str = "FLEET_WORKSPACE";

// ───────────────────────── new task ─────────────────────────

#[derive(Debug, Clone, Default)]
pub struct NewOpts {
    pub name: Option<String>,
    pub prompt: String,
    pub project: String,
    /// `None` = `defaults.preset`.
    pub preset: Option<String>,
    pub choice: AgentChoice,
    pub base: Option<String>,
    pub context: Option<String>,
    /// For a review preset: the MR/PR id or URL.
    pub review: Option<String>,
    pub attach: bool,
}

#[derive(Debug, Clone)]
pub struct Created {
    pub task: String,
    pub address: String,
    pub branch: Option<String>,
    pub path: PathBuf,
    pub machine: String,
    pub host: String,
    pub port: Option<u16>,
    pub agent: Option<String>,
    /// A review that was already open: its workspaces were re-reviewed instead.
    pub rereviewed: Option<(String, String)>,
}

impl Created {
    fn from(s: &Spawned, branch: Option<String>) -> Self {
        Self {
            task: s.task.clone(),
            address: s.address.clone(),
            branch,
            path: s.workspace.path.clone(),
            machine: s.workspace.machine_name.clone(),
            host: s.workspace.host.clone(),
            port: s.agent.as_ref().and_then(|a| a.port),
            agent: s.agent.as_ref().map(|a| a.profile.clone()),
            rereviewed: None,
        }
    }
}

/// `fleet new`: a task, its first workspace (on the preset's machine), `term-1` and agent.
pub async fn new_task(engine: &Engine, opts: NewOpts, log: &Progress) -> Result<Created> {
    let cfg = &engine.config;
    let project = cfg
        .project(&opts.project)
        .with_context(|| format!("project `{}` is not in config", opts.project))?;
    let preset_name = opts
        .preset
        .clone()
        .unwrap_or_else(|| cfg.defaults_for(Some(project)).preset);
    let preset = resolve_preset(cfg, project, &preset_name, &opts.choice)?;
    if preset.on == Preset::Review {
        let id = opts
            .review
            .clone()
            .context("a review preset needs the MR/PR: fleet new review <id or url>")?;
        return super::review::start_review(engine, project, &id, preset, opts.attach, log).await;
    }
    let prompt = opts.prompt.trim().to_string();
    if prompt.is_empty() {
        bail!("empty prompt");
    }
    let name = match &opts.name {
        Some(n) => {
            if !slug::is_valid(n) {
                bail!("`{n}` is not a valid name (lowercase, digits, -, _, .)");
            }
            n.clone()
        }
        None => slug::temp(),
    };
    check_unique(&Registry::open()?, &name)?;
    let branch = slug::branch_for(&name);
    let base = opts.base.clone().unwrap_or_else(|| project.base.clone());
    let task = TaskRec {
        id: new_id("t"),
        name: name.clone(),
        old_names: vec![],
        project: project.name.clone(),
        kind: "start".into(),
        branch: Some(branch.clone()),
        base: Some(base.clone()),
        title: None,
        prompt: Some(prompt.clone()),
        context: opts.context.clone().filter(|c| !c.trim().is_empty()),
        preset: Some(preset_name),
        machine: preset.machine.name.clone(),
        review_source: None,
        review_id: None,
        head_sha: None,
        created_at: Utc::now(),
        closed_at: None,
    };
    Registry::open()?.create_task(&task, None)?;
    let machine_name = preset.machine.name.clone();
    let remote = preset.machine.provider != "local";
    // `fleet task reopen` uses the task's machine and preset; the agent is the user's choice.
    let retry = retry_cmd(
        &format!("fleet task reopen {name}"),
        opts.choice.agent.as_deref(),
        None,
    );
    let r = async {
        let place = place_for(
            engine,
            project,
            preset.machine.clone(),
            &task,
            Some(&preset.agent),
            log,
        )
        .await?;
        let ws_name = preset.agent.name.clone();
        spawn_workspace(
            engine,
            project,
            &task,
            &place,
            &ws_name,
            Checkout::Fresh { base },
            Some(AgentPlan {
                preset,
                prompt,
                review: None,
            }),
            log,
        )
        .await
    }
    .await;
    let s = match r {
        Ok(s) => s,
        Err(e) => {
            // The task row stays (closed) with its prompt: `fleet task reopen` retries it.
            // Best effort: a registry error must not replace the launch's own.
            if let Ok(r) = Registry::open() {
                r.close_task(&task.id).ok();
            }
            return Err(launch::report(
                e,
                launch::Report {
                    task: &task.name,
                    project: &task.project,
                    machine: &machine_name,
                    step: "preparing the launch",
                    retry,
                    prompt_kept: true,
                    remote,
                },
            ));
        }
    };
    let out = Created::from(&s, Some(branch));
    if opts.attach {
        attach(engine, &Address::parse(&out.address)?, None).await?;
    }
    Ok(out)
}

/// Fail when an open task has the name, on any machine (spec: tasks, "Task record").
pub fn check_unique(reg: &Registry, name: &str) -> Result<()> {
    if let Some(t) = reg.task_by_name(name)? {
        let wss = reg.workspaces(&t.id, true)?;
        let on = wss
            .iter()
            .map(|w| w.machine_name.clone())
            .collect::<Vec<_>>()
            .join(", ");
        bail!(
            "`{name}` is already an open task{}; pick another name",
            if on.is_empty() {
                " (parked)".to_string()
            } else {
                format!(" on {on}")
            }
        );
    }
    Ok(())
}

// ───────────────────────── agent add / task open ─────────────────────────

#[derive(Debug, Clone, Default)]
pub struct AddAgentOpts {
    pub task: String,
    pub choice: AgentChoice,
    pub prompt: Option<String>,
    pub name: Option<String>,
    pub attach: bool,
}

fn project_of<'a>(cfg: &'a Config, task: &TaskRec) -> Result<&'a Project> {
    cfg.project(&task.project)
        .with_context(|| format!("project `{}` is no longer in config", task.project))
}

fn checkout_for(engine: &Engine, task: &TaskRec) -> Result<Checkout> {
    Ok(match (&task.review_source, task.review_id) {
        (Some(src), Some(id)) if task.kind == "review" => Checkout::Detached {
            refspec: engine
                .review_adapter(src)
                .context("review adapter")?
                .fetch_refspec(id),
        },
        _ => Checkout::Branch,
    })
}

async fn review_row(engine: &Engine, task: &TaskRec) -> Option<ReviewRow> {
    let (src, id) = (task.review_source.as_ref()?, task.review_id?);
    engine.review_adapter(src)?.review(id).await.ok()
}

/// `fleet agent add <task>`: a new workspace with an agent, on the given machine.
pub async fn add_agent(engine: &Engine, opts: AddAgentOpts, log: &Progress) -> Result<Created> {
    let (task, _) = address::resolve_task(&Registry::open()?, &opts.task, Match::Exact)?;
    let machine = opts
        .choice
        .machine
        .clone()
        .unwrap_or_else(|| task.machine.clone());
    let mut retry = retry_cmd(
        &format!("fleet agent add {}", task.name),
        opts.choice.agent.as_deref(),
        opts.choice.machine.as_deref(),
    );
    if let Some(n) = &opts.name {
        retry.push_str(&format!(" --name {}", shell_words::quote(n)));
    }
    let attach_after = opts.attach;
    let out = add_agent_to(
        engine,
        &task,
        AddAgentOpts {
            attach: false,
            ..opts
        },
        log,
    )
    .await
    .map_err(|e| {
        launch::report(
            e,
            launch::Report {
                task: &task.name,
                project: &task.project,
                machine: &machine,
                step: "preparing the launch",
                retry,
                prompt_kept: false,
                remote: is_remote(&engine.config, &machine),
            },
        )
    })?;
    // After the report: the agent runs, so a failed attach is not a failed launch.
    if attach_after {
        attach(engine, &Address::parse(&out.address)?, None).await?;
    }
    Ok(out)
}

/// `base` with the `--agent` / `--machine` the user chose, so a retry starts the same.
fn retry_cmd(base: &str, agent: Option<&str>, machine: Option<&str>) -> String {
    let mut s = base.to_string();
    if let Some(a) = agent {
        s.push_str(&format!(" --agent {}", shell_words::quote(a)));
    }
    if let Some(m) = machine {
        s.push_str(&format!(" --machine {}", shell_words::quote(m)));
    }
    s
}

fn is_remote(cfg: &Config, machine: &str) -> bool {
    cfg.machine(machine).is_some_and(|m| m.provider != "local")
}

async fn add_agent_to(
    engine: &Engine,
    task: &TaskRec,
    opts: AddAgentOpts,
    log: &Progress,
) -> Result<Created> {
    let cfg = &engine.config;
    let task = task.clone();
    let project = project_of(cfg, &task)?;
    let preset_name = task
        .preset
        .clone()
        .unwrap_or_else(|| cfg.defaults_for(Some(project)).preset);
    let mut choice = opts.choice.clone();
    if choice.machine.is_none() {
        choice.machine = Some(task.machine.clone());
    }
    let preset = resolve_preset(cfg, project, &preset_name, &choice)?;
    let place = place_for(
        engine,
        project,
        preset.machine.clone(),
        &task,
        Some(&preset.agent),
        log,
    )
    .await?;
    let name = opts
        .name
        .clone()
        .unwrap_or_else(|| preset.agent.name.clone());
    let prompt = opts.prompt.clone().unwrap_or_default();
    let review = review_row(engine, &task).await;
    let s = spawn_workspace(
        engine,
        project,
        &task,
        &place,
        &name,
        checkout_for(engine, &task)?,
        Some(AgentPlan {
            preset,
            prompt,
            review,
        }),
        log,
    )
    .await?;
    if let Some(sha) = &s.reviewed_sha {
        Registry::open()?.set_reviewed(&s.workspace.id, sha).ok();
    }
    notify(
        engine,
        &task,
        &s.workspace.id,
        &format!(
            "fleet: {} joined this task on {}.",
            s.workspace.name, s.workspace.machine_name
        ),
        log,
    )
    .await;
    Ok(Created::from(&s, task.branch.clone()))
}

/// `fleet task open <task>`: your own workspace (`me`), no agent.
pub async fn open_workspace(
    engine: &Engine,
    task_name: &str,
    machine_name: Option<&str>,
    name: Option<&str>,
    log: &Progress,
) -> Result<Created> {
    let (task, _) = address::resolve_task(&Registry::open()?, task_name, Match::Exact)?;
    open_workspace_in(engine, &task, machine_name, name, log)
        .await
        .map_err(|e| {
            launch::report(
                e,
                launch::Report {
                    task: &task.name,
                    project: &task.project,
                    machine: machine_name.unwrap_or(&task.machine),
                    step: "preparing the launch",
                    retry: retry_cmd(
                        &format!("fleet task open {}", task.name),
                        None,
                        machine_name,
                    ),
                    prompt_kept: false,
                    remote: is_remote(&engine.config, machine_name.unwrap_or(&task.machine)),
                },
            )
        })
}

async fn open_workspace_in(
    engine: &Engine,
    task: &TaskRec,
    machine_name: Option<&str>,
    name: Option<&str>,
    log: &Progress,
) -> Result<Created> {
    let cfg = &engine.config;
    let task = task.clone();
    let project = project_of(cfg, &task)?;
    let profile = machine(cfg, machine_name.unwrap_or(&task.machine))?;
    let place = place_for(engine, project, profile, &task, None, log).await?;
    let s = spawn_workspace(
        engine,
        project,
        &task,
        &place,
        name.unwrap_or("me"),
        checkout_for(engine, &task)?,
        None,
        log,
    )
    .await?;
    Ok(Created::from(&s, task.branch.clone()))
}

/// `fleet task reopen <task>`: a parked or closed task gets a new workspace (and an agent
/// with `agent`).
pub async fn reopen(
    engine: &Engine,
    name: &str,
    choice: AgentChoice,
    with_agent: bool,
    log: &Progress,
) -> Result<Created> {
    let reg = Registry::open()?;
    let mut task = reg
        .task_by_any_name(name)?
        .with_context(|| format!("no task `{name}`"))?;
    let was_closed = task.closed_at.is_some();
    if was_closed {
        reg.reopen_task(&task.id)?;
        task.closed_at = None;
    }
    let machine = choice
        .machine
        .clone()
        .unwrap_or_else(|| task.machine.clone());
    let mut retry = retry_cmd(
        &format!("fleet task reopen {}", task.name),
        choice.agent.as_deref(),
        choice.machine.as_deref(),
    );
    if !with_agent {
        retry.push_str(" --mine");
    }
    let r = if with_agent {
        add_agent_to(
            engine,
            &task,
            AddAgentOpts {
                task: task.name.clone(),
                choice,
                ..Default::default()
            },
            log,
        )
        .await
    } else {
        open_workspace_in(engine, &task, choice.machine.as_deref(), None, log).await
    };
    r.map_err(|e| {
        // A failed reopen leaves the task as it found it: closed again, its name free.
        if was_closed {
            reg.close_task(&task.id).ok();
        }
        launch::report(
            e,
            launch::Report {
                task: &task.name,
                project: &task.project,
                machine: &machine,
                step: "preparing the launch",
                retry,
                prompt_kept: with_agent && task.prompt.is_some(),
                remote: is_remote(&engine.config, &machine),
            },
        )
    })
}

// ───────────────────────── terminals ─────────────────────────

/// `fleet term add <address>`: a terminal in a workspace. On a task: next to its only agent;
/// with `mine`, in your workspace on `machine` (made when missing).
pub async fn add_terminal(
    engine: &Engine,
    addr: &Address,
    mine: bool,
    machine_name: Option<&str>,
    name: Option<&str>,
    command: Option<&str>,
    log: &Progress,
) -> Result<String> {
    let cfg = &engine.config;
    let reg = Registry::open()?;
    let (target, _) = address::resolve(&reg, addr, Match::Exact)?;
    let task = target.task().clone();
    let ws = match (&target, mine) {
        (Target::Workspace(_, w) | Target::Terminal(_, w, _), _) => w.clone(),
        (Target::Task(t), false) => address::only_agent_workspace(&reg, t)?,
        (Target::Task(t), true) => {
            let want = machine_name.unwrap_or(&t.machine);
            let existing = reg
                .workspaces(&t.id, true)?
                .into_iter()
                .find(|w| w.machine == want && reg.agent_of(&w.id).ok().flatten().is_none());
            match existing {
                Some(w) => w,
                None => {
                    // A new workspace comes with its `term-1`: that is the terminal asked for.
                    let c = open_workspace(engine, &t.name, Some(want), None, log).await?;
                    if command.is_none() && name.is_none() {
                        return Ok(format!("{}/term-1", c.address));
                    }
                    let reg = Registry::open()?;
                    reg.workspaces(&t.id, true)?
                        .into_iter()
                        .find(|w| format!("{}/{}", t.name, w.name) == c.address)
                        .context("the new workspace")?
                }
            }
        }
    };
    let project = project_of(cfg, &task)?;
    let mut reg = Registry::open()?;
    let term = reg.add_terminal(&ws.id, name, command)?;
    let place = place_of(cfg, &ws, project).await?;
    let host = Tmux { on: &place.on() };
    let r = host
        .spawn(&host_ref(&ws), &term.name, &ws.path, command)
        .await;
    if let Err(e) = r {
        reg.close_terminal(&term.id).ok();
        return Err(e);
    }
    Ok(format!("{}/{}/{}", task.name, ws.name, term.name))
}

// ───────────────────────── runs: find, stop, restart, model ─────────────────────────

/// The live run of an agent record, from a snapshot.
pub fn run_of(f: &crate::model::Fleet, agent_id: &str) -> Option<AgentRow> {
    f.task_views
        .iter()
        .flat_map(|t| t.agents())
        .find(|a| a.id == agent_id)
        .and_then(|a| a.run.clone())
}

/// The task view of a task, from a snapshot.
pub fn view_of<'a>(f: &'a crate::model::Fleet, task_id: &str) -> Option<&'a TaskView> {
    f.task_views.iter().find(|t| t.id == task_id)
}

/// The workspaces an address stands for when stopping or restarting: one, or all of a task.
fn workspaces_of(reg: &Registry, t: &Target) -> Result<Vec<WorkspaceRec>> {
    Ok(match t {
        Target::Task(task) => reg.workspaces(&task.id, true)?,
        Target::Workspace(_, w) | Target::Terminal(_, w, _) => vec![w.clone()],
    })
}

/// What a restarted agent is told when an older fleet (0.4.0, `stop_agents_after_hours`)
/// stopped it while it waited on you: the wait (a Plannotator page, a question) died with
/// its process, so it has to ask again. Fleet no longer stops agents by itself.
pub fn resume_prompt(stopped_while: Option<Activity>) -> String {
    const WHY: &str = "fleet stopped you to free memory while you waited for the user.";
    match stopped_while {
        Some(Activity::WaitPlan) => format!(
            "{WHY} Your plan review was lost with the process. Submit the same plan again with submit_plan, in full."
        ),
        Some(Activity::WaitQuestion) => format!("{WHY} Ask your question again."),
        Some(Activity::WaitPermission) => {
            format!("{WHY} Continue from where you were; ask again for what needs approval.")
        }
        _ => String::new(),
    }
}

/// `fleet stop`: on a terminal, end it; on a workspace, its agent (terminals keep running);
/// on a task, every agent and terminal. Records and files stay.
pub async fn stop(engine: &Engine, addr: &Address, log: &Progress) -> Result<()> {
    let cfg = &engine.config;
    let reg = Registry::open()?;
    let (target, _) = address::resolve(&reg, addr, Match::Exact)?;
    let task = target.task().clone();
    let project = project_of(cfg, &task)?;
    for ws in workspaces_of(&reg, &target)? {
        let place = place_of(cfg, &ws, project).await?;
        let host = Tmux { on: &place.on() };
        let at = host_ref(&ws);
        match &target {
            Target::Terminal(_, _, term) => {
                log(&format!("stop {}/{}/{}", task.name, ws.name, term.name));
                host.reset(&at, &term.name).await?;
            }
            _ => {
                if let Some(a) = reg.agent_of(&ws.id)? {
                    log(&format!("stop {}/{}", task.name, ws.name));
                    host.reset(&at, AGENT).await?;
                    reg.set_stopped(&a.id, true, None)?;
                }
                if matches!(target, Target::Task(_)) {
                    for t in reg.terminals(&ws.id)? {
                        host.reset(&at, &t.name).await.ok();
                    }
                }
            }
        }
    }
    Ok(())
}

/// Start a new run of an agent that continues its conversation (and, with `model`, on that
/// model). The current run, if any, is ended first.
#[allow(clippy::too_many_arguments)]
async fn restart_agent(
    engine: &Engine,
    task: &TaskRec,
    ws: &WorkspaceRec,
    a: &AgentRec,
    mode: Option<&str>,
    model: Option<&str>,
    live_conversation: Option<String>,
    message: Option<&str>,
    log: &Progress,
) -> Result<()> {
    let cfg = &engine.config;
    let project = project_of(cfg, task)?;
    let conversation = a.conversation_id.clone().or(live_conversation).with_context(|| {
        format!(
            "no conversation recorded for {}/{} ({} never reported one); start a new agent with fleet agent add {}",
            task.name, ws.name, a.harness, task.name
        )
    })?;
    let preset_name = task
        .preset
        .clone()
        .unwrap_or_else(|| cfg.defaults_for(Some(project)).preset);
    let preset = resolve_preset(
        cfg,
        project,
        &preset_name,
        &AgentChoice {
            agent: Some(a.profile.clone()),
            mode: mode.map(str::to_string).or(a.mode.clone()),
            model: model.map(str::to_string).or(a.model.clone()),
            skills: None,
            machine: Some(ws.machine.clone()),
        },
    )?;
    let place = place_of(cfg, ws, project).await?;
    let review = review_row(engine, task).await;
    let plan = AgentPlan {
        preset,
        prompt: [
            resume_prompt(a.stopped_while),
            message.unwrap_or("").to_string(),
        ]
        .into_iter()
        .filter(|p| !p.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n"),
        review,
    };
    // The port is decided before the old run ends: the run itself is the leftover then.
    let pp = port_plan(engine, &place, ws, a, &plan, log).await?;
    let port = pp.as_ref().map(|p| p.port).or(a.port).unwrap_or(0);
    let line = launch_line(
        engine,
        project,
        task,
        ws,
        a,
        &plan,
        Some(conversation),
        port,
        &place,
        &mut vec![],
        log,
    )
    .await?;
    let host = Tmux { on: &place.on() };
    let at = host_ref(ws);
    let stopped = host.reset(&at, AGENT).await;
    // The new run must not start while the old one still holds the port (opencode 1.18 then
    // hangs without drawing its TUI).
    settle_port(
        &place,
        a,
        pp.as_ref(),
        std::time::Duration::from_secs(3),
        log,
    )
    .await?;
    // A rename that kept the folder for the old run moves it now, while nothing runs there.
    // If the old run may not have stopped, the folder stays put: the new name still reaches
    // it through its symlink, and the next restart tries again.
    let settled = match stopped {
        Ok(()) => super::rename::settle_folder(&place, ws, log).await,
        Err(e) => Err(e.context("the old run may still be running")),
    };
    if let Err(e) = settled {
        log(&format!("the folder keeps its old name for now: {e:#}"));
    }
    host.set_env(&at, WS_ENV, &ws.id).await.ok();
    log(&format!("restart {}/{}", task.name, ws.name));
    host.spawn(&at, AGENT, &ws.path, None).await?;
    host.run_saved(&at, AGENT, &line).await?;
    let reg = Registry::open()?;
    reg.set_stopped(&a.id, false, None)?;
    reg.set_agent_run(&a.id, model, mode, None)?;
    Ok(())
}

/// `fleet restart`: agents continue their conversations; terminals run their command again.
/// A running agent is restarted only with `force` (the CLI asks first).
pub async fn restart(
    engine: &Engine,
    addr: &Address,
    mode: Option<&str>,
    model: Option<&str>,
    force: bool,
    log: &Progress,
) -> Result<()> {
    let cfg = &engine.config;
    let reg = Registry::open()?;
    let (target, _) = address::resolve(&reg, addr, Match::Exact)?;
    let task = target.task().clone();
    let project = project_of(cfg, &task)?;
    if let Target::Terminal(_, ws, term) = &target {
        let place = place_of(cfg, ws, project).await?;
        let host = Tmux { on: &place.on() };
        let at = host_ref(ws);
        host.reset(&at, &term.name).await.ok();
        host.spawn(&at, &term.name, &ws.path, None).await?;
        if let Some(c) = term.command.as_deref().filter(|c| !c.is_empty()) {
            host.run_saved(&at, &term.name, c).await?;
        }
        return Ok(());
    }
    let snap = engine.snapshot(false).await;
    for ws in workspaces_of(&reg, &target)? {
        let Some(a) = reg.agent_of(&ws.id)? else {
            continue;
        };
        let run = run_of(&snap, &a.id);
        if let Some(r) = &run {
            if r.activity.is_busy() && !force {
                bail!(
                    "{}/{} is {}; restart it anyway with --yes",
                    task.name,
                    ws.name,
                    r.activity.label().to_lowercase()
                );
            }
        }
        restart_agent(
            engine,
            &task,
            &ws,
            &a,
            mode,
            model,
            run.and_then(|r| r.session_id),
            None,
            log,
        )
        .await?;
    }
    Ok(())
}

/// `fleet model <agent> <model>`: record the model and continue the conversation on it.
pub async fn set_model(
    engine: &Engine,
    addr: &Address,
    model: &str,
    force: bool,
    log: &Progress,
) -> Result<()> {
    let reg = Registry::open()?;
    let (target, _) = address::resolve(&reg, addr, Match::Exact)?;
    let ws = match &target {
        Target::Task(t) => address::only_agent_workspace(&reg, t)?,
        Target::Workspace(_, w) | Target::Terminal(_, w, _) => w.clone(),
    };
    let a = reg
        .agent_of(&ws.id)?
        .with_context(|| format!("{} has no agent", ws.name))?;
    let task = target.task().clone();
    let snap = engine.snapshot(false).await;
    let run = run_of(&snap, &a.id);
    if let Some(r) = &run {
        if r.activity.is_busy() && !force {
            bail!(
                "restart {}/{} on {model} now? it is {}; run again with --yes",
                task.name,
                ws.name,
                r.activity.label().to_lowercase()
            );
        }
    }
    // Check the model against what the harness offers (local only; a cloud CLI judges it).
    if !ws.is_remote() {
        if let Some(adapter) = engine.agent_adapter(&a.harness) {
            let repo = project_of(&engine.config, &task)?.repo.clone();
            if let Ok(c) = adapter.choices(&repo).await {
                c.check(None, Some(model))?;
            }
        }
    }
    restart_agent(
        engine,
        &task,
        &ws,
        &a,
        None,
        Some(model),
        run.and_then(|r| r.session_id),
        None,
        log,
    )
    .await
}

/// The models an agent's harness offers.
pub async fn models(engine: &Engine, addr: &Address) -> Result<Vec<String>> {
    let reg = Registry::open()?;
    let (target, _) = address::resolve(&reg, addr, Match::Prefix)?;
    let ws = match &target {
        Target::Task(t) => address::only_agent_workspace(&reg, t)?,
        Target::Workspace(_, w) | Target::Terminal(_, w, _) => w.clone(),
    };
    let a = reg
        .agent_of(&ws.id)?
        .with_context(|| format!("{} has no agent", ws.name))?;
    let adapter = engine
        .agent_adapter(&a.harness)
        .with_context(|| format!("harness `{}` is not enabled", a.harness))?;
    let dir = project_of(&engine.config, target.task())?.repo.clone();
    Ok(adapter.choices(&dir).await?.models)
}

/// `fleet send`: a message to an agent's run (its control channel, else typed in).
pub async fn send(engine: &Engine, addr: &Address, msg: &SendMsg, log: &Progress) -> Result<()> {
    let reg = Registry::open()?;
    let (target, _) = address::resolve(&reg, addr, Match::Exact)?;
    let ws = match &target {
        Target::Task(t) => address::only_agent_workspace(&reg, t)?,
        Target::Workspace(_, w) | Target::Terminal(_, w, _) => w.clone(),
    };
    let a = reg
        .agent_of(&ws.id)?
        .with_context(|| format!("{} has no agent", ws.name))?;
    let task = target.task().clone();
    let snap = engine.snapshot(false).await;
    let run = run_of(&snap, &a.id);
    send_to(engine, &task, &ws, &a, run, msg, log).await
}

async fn send_to(
    engine: &Engine,
    task: &TaskRec,
    ws: &WorkspaceRec,
    a: &AgentRec,
    run: Option<AgentRow>,
    msg: &SendMsg,
    log: &Progress,
) -> Result<()> {
    let cfg = &engine.config;
    let project = project_of(cfg, task)?;
    match run {
        Some(r) if r.machine.is_none() => {
            let adapter = engine
                .agent_adapter(&r.adapter)
                .with_context(|| format!("agent `{}` is not enabled", r.adapter))?;
            super::send::check_override(adapter, &r.cwd, msg, log).await?;
            adapter.send(&r, msg).await
        }
        Some(_) => {
            if msg.has_override() {
                bail!("a per-message mode/model is not supported for agents on cloud machines yet; send without --mode/--model, or change the model with fleet model");
            }
            let place = place_of(cfg, ws, project).await?;
            Tmux { on: &place.on() }
                .send_text(&host_ref(ws), AGENT, &msg.text)
                .await
        }
        // Stopped (by you, or by fleet to free memory): start it again on the same
        // conversation with the message as its prompt.
        None => {
            if msg.has_override() {
                log("the per-message mode/model is not used when the message restarts the agent");
            }
            log(&format!(
                "{}/{} is stopped; restarting it",
                task.name, ws.name
            ));
            restart_agent(engine, task, ws, a, None, None, None, Some(&msg.text), log).await
        }
    }
}

/// Tell every other running agent of a task something (best effort, never fails).
pub async fn notify(engine: &Engine, task: &TaskRec, except_ws: &str, text: &str, log: &Progress) {
    let Ok(reg) = Registry::open() else { return };
    let snap = engine.snapshot(false).await;
    for ws in reg.workspaces(&task.id, true).unwrap_or_default() {
        if ws.id == except_ws {
            continue;
        }
        let Some(a) = reg.agent_of(&ws.id).ok().flatten() else {
            continue;
        };
        let Some(run) = run_of(&snap, &a.id) else {
            continue;
        };
        if let Err(e) = send_to(engine, task, &ws, &a, Some(run), &SendMsg::text(text), log).await {
            log(&format!(
                "note to {}/{} not delivered: {e:#}",
                task.name, ws.name
            ));
        }
    }
}

// ───────────────────────── attach ─────────────────────────

/// `fleet attach <address>`: view an agent or terminal. A task picks its most urgent agent.
/// `viewer` = an own grouped session (an embedded client); `None` = the group itself.
pub async fn attach(engine: &Engine, addr: &Address, viewer: Option<&str>) -> Result<()> {
    let plan = attach_command(engine, addr, viewer).await?;
    if let (Some(t), true, None) = (&plan.local_target, crate::tmux::inside_tmux(), viewer) {
        // Inside tmux: switch this client instead of nesting a client.
        return crate::tmux::attach(t).await;
    }
    remote::open_tty(&plan.argv, &plan.title).await
}

/// How to view an address.
#[derive(Debug, Clone)]
pub struct AttachPlan {
    /// The local argv (local tmux, or the machine's tty command around it).
    pub argv: Vec<String>,
    pub title: String,
    /// On this computer: the tmux target (`host:window`), for clients already inside tmux.
    pub local_target: Option<String>,
}

/// The local argv that views an address (local tmux, or the machine's tty command around
/// it), and a title for it.
pub async fn attach_command(
    engine: &Engine,
    addr: &Address,
    viewer: Option<&str>,
) -> Result<AttachPlan> {
    let cfg = &engine.config;
    let reg = Registry::open()?;
    let (target, _) = address::resolve(&reg, addr, Match::Prefix)?;
    let task = target.task().clone();
    let (ws, name) = match &target {
        Target::Terminal(_, w, t) => (w.clone(), t.name.clone()),
        Target::Workspace(_, w) => {
            let n = if reg.agent_of(&w.id)?.is_some() {
                AGENT.to_string()
            } else {
                "term-1".to_string()
            };
            (w.clone(), n)
        }
        Target::Task(t) => {
            let snap = engine.snapshot(false).await;
            let ws_name = view_of(&snap, &t.id)
                .and_then(|v| v.most_urgent())
                .map(|w| w.name.clone())
                .with_context(|| format!("{} has no workspace (it is parked)", t.name))?;
            let w = reg
                .workspaces(&t.id, true)?
                .into_iter()
                .find(|w| w.name == ws_name)
                .context("workspace")?;
            let n = if reg.agent_of(&w.id)?.is_some() {
                AGENT.to_string()
            } else {
                "term-1".to_string()
            };
            (w, n)
        }
    };
    let project = project_of(cfg, &task)?;
    let place = place_of(cfg, &ws, project).await?;
    let at = host_ref(&ws);
    let argv = hosts::attach_argv(&at, &name, viewer);
    let title = format!("{}/{}", task.name, ws.name);
    if place.is_local() {
        // A gone session (e.g. after a reboot that tmux did not restore) would only give a
        // raw tmux error; say what brings it back. A cloud session is not checked here: it
        // lives on its machine, reached through the tty command below.
        if !(Tmux { on: &place.on() }).exists(&at).await {
            let whole = matches!(target, Target::Task(_));
            let again = restart_address(whole, &task.name, &ws.name, &name);
            bail!(
                "tmux session {} is gone; restart it with `fleet restart {again}`",
                at.group
            );
        }
        return Ok(AttachPlan {
            argv,
            title,
            local_target: Some(hosts::local_target(&at, &name)),
        });
    }
    if let Some(w) = refresh_credentials(cfg, &ws).await {
        eprintln!("warning: {w}");
    }
    let tty = place.adapter.tty_command(&place.id, &argv).await?;
    Ok(AttachPlan {
        argv: tty,
        title,
        local_target: None,
    })
}

/// The `fleet restart` address that brings back what an attach to `target` views: the task
/// or workspace when it is the agent, else the terminal (restarting a workspace restarts only
/// its agent).
fn restart_address(whole_task: bool, task: &str, ws: &str, name: &str) -> String {
    match (whole_task, name == AGENT) {
        (true, true) => task.to_string(),
        (false, true) => format!("{task}/{ws}"),
        (_, false) => format!("{task}/{ws}/{name}"),
    }
}

async fn refresh_credentials(cfg: &Config, ws: &WorkspaceRec) -> Option<String> {
    let profile = cfg.machine(&ws.machine)?;
    if profile.credentials.is_empty() {
        return None;
    }
    let adapter = adapter_for(&profile).ok()?;
    // Wake a paused machine first: it is about to be attached anyway.
    adapter.resume(&ws.machine_id).await.ok();
    let store = crate::credentials::store(cfg);
    crate::credentials::push(
        adapter.as_ref(),
        &ws.machine_id,
        store.as_ref(),
        &profile.credentials,
    )
    .await
    .err()
    .map(|e| format!("credentials not pushed to {}: {e:#}", ws.machine_name))
}

// ───────────────────────── task text ─────────────────────────

/// `fleet task edit`: title and context.
pub fn edit(name: &str, title: Option<&str>, context: Option<&str>) -> Result<()> {
    let reg = Registry::open()?;
    let (t, _) = address::resolve_task(&reg, name, Match::Exact)?;
    reg.update_task_text(&t.id, title, context)
}

// ───────────────────────── git between workspaces ─────────────────────────

/// `fleet push <workspace>`: push it to the task branch.
pub async fn push(engine: &Engine, addr: &Address, log: &Progress) -> Result<String> {
    let (task, ws, place) = one_workspace(engine, addr).await?;
    let b = task
        .branch
        .clone()
        .context("a review checkout has nothing to push")?;
    let local = ws.local_branch.clone().unwrap_or_else(|| b.clone());
    log(&format!("push {}/{} to origin {b}", task.name, ws.name));
    place
        .git(
            &ws.path,
            &["push", "origin", &format!("{local}:refs/heads/{b}")],
        )
        .await?;
    notify(
        engine,
        &task,
        &ws.id,
        &format!(
            "fleet: {} pushed to {b}; pull before building on it.",
            ws.name
        ),
        log,
    )
    .await;
    Ok(b)
}

/// `fleet pull <workspace> [--from <other>]`: merge the forge task branch, or another
/// workspace's commits (directly on one machine, through the forge otherwise).
pub async fn pull(
    engine: &Engine,
    addr: &Address,
    from: Option<&str>,
    force: bool,
    log: &Progress,
) -> Result<()> {
    let (task, ws, place) = one_workspace(engine, addr).await?;
    let b = task
        .branch
        .clone()
        .context("a review checkout has nothing to pull")?;
    let dirty = place.git(&ws.path, &["status", "--porcelain"]).await?;
    if !dirty.trim().is_empty() {
        bail!(
            "{}/{} has uncommitted files; commit or stash them first",
            task.name,
            ws.name
        );
    }
    let reg = Registry::open()?;
    if let Some(a) = reg.agent_of(&ws.id)? {
        let snap = engine.snapshot(false).await;
        if run_of(&snap, &a.id).is_some_and(|r| r.activity == crate::model::Activity::Working)
            && !force
        {
            bail!(
                "{}/{} is working: merging changes files under it; run again with --yes",
                task.name,
                ws.name
            );
        }
    }
    let theirs = match from {
        None => {
            place
                .git(&ws.path, &["fetch", "--quiet", "origin", &b])
                .await?;
            format!("origin/{b}")
        }
        Some(other) => {
            let o = reg
                .workspaces(&task.id, true)?
                .into_iter()
                .find(|w| w.name == other)
                .with_context(|| format!("{} has no workspace `{other}`", task.name))?;
            let ob = o.local_branch.clone().unwrap_or_else(|| b.clone());
            if o.machine_id == ws.machine_id {
                ob
            } else {
                bail!(
                    "{other} is on {}: push it first (fleet push {}/{other}), then fleet pull {}/{}",
                    o.machine_name,
                    task.name,
                    task.name,
                    ws.name
                );
            }
        }
    };
    log(&format!("merge {theirs} into {}/{}", task.name, ws.name));
    place
        .git(&ws.path, &["merge", "--no-edit", &theirs])
        .await
        .map(|_| ())
}

/// `fleet diff <workspace>`: its changes against the base branch (text).
pub async fn diff(engine: &Engine, addr: &Address) -> Result<String> {
    let (task, ws, place) = one_workspace(engine, addr).await?;
    let base = task.base.clone().unwrap_or_else(|| "main".into());
    place
        .git(&ws.path, &["fetch", "--quiet", "origin", &base])
        .await
        .ok();
    place
        .git(
            &ws.path,
            &[
                "diff",
                "--stat",
                "--patch",
                &format!("origin/{base}...HEAD"),
            ],
        )
        .await
}

/// One changed file of a workspace (the shape the review screens already render).
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct FileDiff {
    pub path: String,
    pub old_path: Option<String>,
    /// `added` | `deleted` | `renamed` | `modified`.
    pub status: String,
    pub added: u32,
    pub removed: u32,
    pub diff: String,
    pub truncated: bool,
}

/// Bytes of patch kept per file.
const DIFF_CAP: usize = 200_000;

/// Split `git diff` output into files (pure, for tests).
pub fn split_patch(patch: &str) -> Vec<FileDiff> {
    let mut out: Vec<FileDiff> = vec![];
    for chunk in patch.split("\ndiff --git ").enumerate().map(|(i, c)| {
        if i == 0 {
            c.strip_prefix("diff --git ").unwrap_or(c).to_string()
        } else {
            c.to_string()
        }
    }) {
        if chunk.trim().is_empty() {
            continue;
        }
        let head = chunk.lines().next().unwrap_or_default();
        // `a/x b/y`
        let (a, b) = match head.split_once(" b/") {
            Some((a, b)) => (a.trim_start_matches("a/").to_string(), b.to_string()),
            None => (head.to_string(), head.to_string()),
        };
        let mut f = FileDiff {
            path: b.clone(),
            old_path: (a != b).then_some(a),
            status: "modified".into(),
            added: 0,
            removed: 0,
            diff: String::new(),
            truncated: false,
        };
        let mut body = vec![];
        let mut in_hunks = false;
        for l in chunk.lines().skip(1) {
            if l.starts_with("new file mode") {
                f.status = "added".into();
            } else if l.starts_with("deleted file mode") {
                f.status = "deleted".into();
            } else if l.starts_with("rename from") {
                f.status = "renamed".into();
            }
            if l.starts_with("@@") {
                in_hunks = true;
            }
            if !in_hunks {
                continue;
            }
            if l.starts_with('+') {
                f.added += 1;
            } else if l.starts_with('-') {
                f.removed += 1;
            }
            body.push(l);
        }
        let mut d = body.join("\n");
        if d.len() > DIFF_CAP {
            let mut cut = DIFF_CAP;
            while !d.is_char_boundary(cut) {
                cut -= 1;
            }
            d.truncate(cut);
            f.truncated = true;
        }
        f.diff = d;
        out.push(f);
    }
    out
}

/// What a workspace changed against its task's base: commits and uncommitted edits, per
/// file, against the merge base with `origin/<base>`.
pub async fn changes(engine: &Engine, addr: &Address) -> Result<Vec<FileDiff>> {
    let (task, ws, place) = one_workspace(engine, addr).await?;
    let base = task.base.clone().unwrap_or_else(|| "main".into());
    place
        .git(&ws.path, &["fetch", "--quiet", "origin", &base])
        .await
        .ok();
    let base_ref = format!("origin/{base}");
    let mb = place
        .git(&ws.path, &["merge-base", &base_ref, "HEAD"])
        .await
        .map(|s| s.trim().to_string())
        .unwrap_or(base_ref);
    let patch = place
        .git(&ws.path, &["diff", "--find-renames", "--no-color", &mb])
        .await?;
    let mut files = split_patch(&patch);
    // New files nobody added yet are changes too (`git diff` leaves them out).
    let untracked = place
        .git(
            &ws.path,
            &["ls-files", "--others", "--exclude-standard", "-z"],
        )
        .await
        .unwrap_or_default();
    for f in untracked.split('\0').filter(|f| !f.is_empty()).take(200) {
        // `--no-index` exits 1 when the files differ: read its output either way.
        let out = place
            .on()
            .exec(
                &[
                    "git",
                    "diff",
                    "--no-color",
                    "--no-index",
                    "--",
                    "/dev/null",
                    f,
                ],
                Some(&ws.path),
            )
            .await;
        if let Ok(o) = out {
            for mut d in split_patch(&o.stdout) {
                d.path = f.to_string();
                d.old_path = None;
                d.status = "added".into();
                files.push(d);
            }
        }
    }
    Ok(files)
}

/// The last non-empty line on an agent's screen (the Overview's "what is going on").
pub async fn screen_line(engine: &Engine, addr: &Address) -> Result<String> {
    let (task, ws, place) = one_workspace(engine, addr).await?;
    let _ = task;
    let text = Tmux { on: &place.on() }
        .capture(&host_ref(&ws), AGENT, 40)
        .await?;
    Ok(text
        .lines()
        .map(str::trim_end)
        .rfind(|l| !l.trim().is_empty())
        .unwrap_or_default()
        .to_string())
}

/// The workspace's folder on its machine, and whether that machine is this computer.
pub async fn workspace_path(engine: &Engine, addr: &Address) -> Result<(PathBuf, bool, String)> {
    let (_, ws, place) = one_workspace(engine, addr).await?;
    Ok((ws.path.clone(), place.is_local(), place.name.clone()))
}

async fn one_workspace(engine: &Engine, addr: &Address) -> Result<(TaskRec, WorkspaceRec, Place)> {
    let cfg = &engine.config;
    let reg = Registry::open()?;
    let (target, _) = address::resolve(&reg, addr, Match::Exact)?;
    let ws = match &target {
        Target::Task(t) => match address::only_agent_workspace(&reg, t) {
            Ok(w) => w,
            Err(e) => {
                let all = reg.workspaces(&t.id, true)?;
                if all.len() == 1 {
                    all[0].clone()
                } else {
                    return Err(e);
                }
            }
        },
        Target::Workspace(_, w) | Target::Terminal(_, w, _) => w.clone(),
    };
    let task = target.task().clone();
    let project = project_of(cfg, &task)?;
    let place = place_of(cfg, &ws, project).await?;
    Ok((task, ws, place))
}

// ───────────────────────── adopt ─────────────────────────

/// The local machine profile's name (`laptop` unless config names it otherwise).
pub fn local_profile_name(cfg: &Config) -> String {
    let mut names: Vec<&String> = cfg.machines.keys().collect();
    names.sort();
    names
        .into_iter()
        .find(|n| cfg.machine(n).is_some_and(|m| m.provider == "local"))
        .cloned()
        .unwrap_or_else(|| "laptop".into())
}

/// `fleet task adopt <path>`: register an untracked worktree (and the agent running in it)
/// as a task with one workspace. The agent keeps running where it is; `fleet restart` moves
/// it into the workspace's host session.
pub async fn adopt(engine: &Engine, path: &Path, name: Option<&str>) -> Result<String> {
    let cfg = &engine.config;
    let path = crate::procs::canon(path);
    if !path.is_dir() {
        bail!("{} is not a folder", path.display());
    }
    let reg = Registry::open()?;
    if !reg.tasks_for_path(&path)?.is_empty() {
        bail!("{} is already a workspace of an open task", path.display());
    }
    let common = crate::worktrees::git::git(
        &path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .await
    .with_context(|| format!("{} is not a git checkout", path.display()))?;
    let main = PathBuf::from(common.trim())
        .parent()
        .map(Path::to_path_buf)
        .context("the main clone")?;
    let project = super::close::project_for_main(cfg, &main);
    if cfg.project(&project.name).is_none() {
        bail!(
            "{} belongs to {}, which is not a configured project (fleet project add)",
            path.display(),
            main.display()
        );
    }
    let branch = crate::worktrees::git::git(&path, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .await
        .ok()
        .map(|b| b.trim().to_string())
        .filter(|b| !b.is_empty());
    let name = match name {
        Some(n) => n.to_string(),
        None => path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .context("folder name")?,
    };
    if !slug::is_valid(&name) {
        bail!("`{name}` is not a valid task name; pass --name");
    }
    check_unique(&reg, &name)?;

    let snap = engine.snapshot(false).await;
    let run = snap
        .task_views
        .iter()
        .filter(|t| t.untracked)
        .flat_map(|t| t.workspaces.iter())
        .filter(|w| !w.remote && crate::procs::canon(&w.path) == path)
        .find_map(|w| w.agent.as_ref().and_then(|a| a.run.clone()));

    let machine = local_profile_name(cfg);
    let task = TaskRec {
        id: new_id("t"),
        name: name.clone(),
        old_names: vec![],
        project: project.name.clone(),
        kind: "start".into(),
        branch: branch.clone(),
        base: Some(project.base.clone()),
        title: run.as_ref().and_then(|r| r.title.clone()),
        prompt: None,
        context: None,
        preset: None,
        machine: machine.clone(),
        review_source: None,
        review_id: None,
        head_sha: None,
        created_at: Utc::now(),
        closed_at: None,
    };
    let ws_name = run
        .as_ref()
        .map(|r| r.adapter.clone())
        .unwrap_or_else(|| "me".into());
    let ws = WorkspaceRec {
        id: new_id("w"),
        task_id: task.id.clone(),
        name: ws_name.clone(),
        machine: machine.clone(),
        machine_id: machine.clone(),
        machine_name: machine.clone(),
        path: path.clone(),
        old_paths: vec![],
        local_branch: branch,
        host: hosts::group_name(&name, &ws_name),
        layout: Layout::Windows,
        reviewed_sha: None,
        created_at: Utc::now(),
        closed_at: None,
    };
    let agent = run.as_ref().map(|r| AgentRec {
        id: new_id("a"),
        task_id: task.id.clone(),
        workspace_id: ws.id.clone(),
        name: r.adapter.clone(),
        harness: r.adapter.clone(),
        profile: r.adapter.clone(),
        model: r.model.clone(),
        mode: r.mode.clone(),
        conversation_id: r.session_id.clone(),
        port: r.port,
        prompt: None,
        brief_sha: None,
        stopped: false,
        stopped_while: None,
        created_at: Utc::now(),
        closed_at: None,
    });
    let mut reg = reg;
    reg.create_task(
        &task,
        Some(NewWorkspace {
            ws,
            agent,
            terminals: vec![],
        }),
    )?;
    Ok(format!("{name}/{ws_name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gone_session_names_the_restart_that_brings_it_back() {
        assert_eq!(restart_address(true, "fix-a", "opencode", AGENT), "fix-a");
        assert_eq!(
            restart_address(false, "fix-a", "tester", AGENT),
            "fix-a/tester"
        );
        // A workspace without an agent (or a terminal address): its terminal, since
        // restarting a workspace restarts only its agent.
        assert_eq!(
            restart_address(true, "fix-a", "me", "term-1"),
            "fix-a/me/term-1"
        );
        assert_eq!(
            restart_address(false, "fix-a", "tester", "dev"),
            "fix-a/tester/dev"
        );
    }

    #[test]
    fn a_restart_resumes_the_wait() {
        let p = resume_prompt(Some(Activity::WaitPlan));
        assert!(
            p.contains("free memory") && p.contains("submit_plan"),
            "{p}"
        );
        assert!(resume_prompt(Some(Activity::WaitQuestion)).ends_with("Ask your question again."));
        assert!(resume_prompt(Some(Activity::WaitPermission)).contains("Continue"));
        assert_eq!(resume_prompt(Some(Activity::Idle)), "");
        assert_eq!(resume_prompt(None), "");
    }

    #[test]
    fn patches_split_per_file() {
        let p = "diff --git a/x.rs b/x.rs\nindex 1..2 100644\n--- a/x.rs\n+++ b/x.rs\n@@ -1,2 +1,2 @@\n-old\n+new\n ctx\ndiff --git a/n.md b/n.md\nnew file mode 100644\n--- /dev/null\n+++ b/n.md\n@@ -0,0 +1 @@\n+hi\ndiff --git a/o.rs b/p.rs\nsimilarity index 90%\nrename from o.rs\nrename to p.rs\n";
        let f = split_patch(p);
        assert_eq!(f.len(), 3);
        assert_eq!(
            (f[0].path.as_str(), f[0].added, f[0].removed),
            ("x.rs", 1, 1)
        );
        assert_eq!(f[0].diff, "@@ -1,2 +1,2 @@\n-old\n+new\n ctx");
        assert_eq!((f[1].status.as_str(), f[1].added), ("added", 1));
        assert_eq!(f[2].status, "renamed");
        assert_eq!(f[2].old_path.as_deref(), Some("o.rs"));
    }

    fn sh(dir: &Path, cmd: &str) -> String {
        let o = std::process::Command::new("sh")
            .arg("-c")
            .arg(cmd)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@x")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@x")
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{cmd}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    fn ws_at(path: PathBuf, local_branch: Option<&str>) -> WorkspaceRec {
        WorkspaceRec {
            id: new_id("w"),
            task_id: "t_1".into(),
            name: "opencode".into(),
            machine: "laptop".into(),
            machine_id: "laptop".into(),
            machine_name: "laptop".into(),
            path,
            old_paths: vec![],
            local_branch: local_branch.map(String::from),
            host: "x+opencode".into(),
            layout: Layout::Windows,
            reviewed_sha: None,
            created_at: Utc::now(),
            closed_at: None,
        }
    }

    /// Undo deletes only a branch the failed launch made: a new task's branch or one started
    /// again from the base, never a review's or an existing task branch.
    #[test]
    fn undo_deletes_only_a_branch_the_launch_made() {
        let _g = crate::agents::state_file::test_lock();
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(undo_cases());
    }

    async fn undo_cases() {
        let tmp = std::env::temp_dir().join(format!("fleet-undo-{}", std::process::id()));
        std::fs::remove_dir_all(&tmp).ok();
        std::fs::create_dir_all(&tmp).unwrap();
        std::env::set_var("FLEET_DATA_DIR", tmp.join("data"));
        sh(&tmp, "git init -q --bare -b main origin.git && git init -q -b main repo && cd repo && git commit -q --allow-empty -m i && git remote add origin ../origin.git && git push -q origin main && git branch feat/old && git push -q origin feat/old && git branch -D feat/old");
        let cfg = Config::shipped().unwrap();
        let profile = cfg.machine("laptop").unwrap();
        let place = Place {
            adapter: adapter_for(&profile).unwrap(),
            id: "laptop".into(),
            name: "laptop".into(),
            repo: tmp.join("repo"),
            wt_dir: tmp.join("wt"),
            profile,
        };
        let task = |kind: &str, branch: Option<&str>| TaskRec {
            id: "t_1".into(),
            name: "x".into(),
            old_names: vec![],
            project: "p".into(),
            kind: kind.into(),
            branch: branch.map(String::from),
            base: Some("main".into()),
            title: None,
            prompt: Some("p".into()),
            context: None,
            preset: None,
            machine: "laptop".into(),
            review_source: None,
            review_id: None,
            head_sha: None,
            created_at: Utc::now(),
            closed_at: None,
        };
        let repo = tmp.join("repo");
        let has = |b: &str| sh(&repo, "git branch --list").contains(b);
        let log = crate::cmd::quiet();
        let run = |t: TaskRec, ws: WorkspaceRec, c: Checkout, fresh: bool| {
            let place = &place;
            let log = &log;
            async move {
                let mut made = Made::default();
                checkout_workspace(place, &t, &ws, &c, fresh, &mut made, log)
                    .await
                    .unwrap();
                let undone = undo_launch(place, &made, log).await;
                assert!(undone.iter().all(|c| c.result.is_ok()), "{undone:?}");
                assert!(!ws.path.exists());
                made
            }
        };

        // A new task: its branch goes.
        let m = run(
            task("start", Some("feat/new")),
            ws_at(tmp.join("wt/a"), Some("feat/new")),
            Checkout::Fresh {
                base: "main".into(),
            },
            false,
        )
        .await;
        assert_eq!(m.branch.as_deref(), Some("feat/new"));
        assert!(!has("feat/new"));

        // A review: detached, no branch to delete.
        let m = run(
            task("review", None),
            ws_at(tmp.join("wt/b"), None),
            Checkout::Detached {
                refspec: "main".into(),
            },
            false,
        )
        .await;
        assert_eq!(m.branch, None);

        // An existing task branch (here and on the forge): kept.
        sh(&repo, "git branch feat/keep");
        let m = run(
            task("start", Some("feat/keep")),
            ws_at(tmp.join("wt/c"), Some("feat/keep")),
            Checkout::Branch,
            true,
        )
        .await;
        assert_eq!(m.branch, None);
        assert!(has("feat/keep"));

        // On the forge only: checked out again, the local copy is not deleted.
        let m = run(
            task("start", Some("feat/old")),
            ws_at(tmp.join("wt/d"), Some("feat/old")),
            Checkout::Branch,
            true,
        )
        .await;
        assert_eq!(m.branch, None);
        assert!(has("feat/old"));

        // Nowhere (a first launch that was undone): started again from the base, and that
        // branch is this launch's to delete.
        let m = run(
            task("start", Some("feat/gone")),
            ws_at(tmp.join("wt/e"), Some("feat/gone")),
            Checkout::Branch,
            true,
        )
        .await;
        assert_eq!(m.branch.as_deref(), Some("feat/gone"));
        assert!(
            m.notes[0].contains("starting it from origin/main"),
            "{:?}",
            m.notes
        );
        assert!(!has("feat/gone"));

        // …but not while another workspace of the task may hold it.
        let mut made = Made::default();
        let t = task("start", Some("feat/gone"));
        let ws = ws_at(tmp.join("wt/f"), Some("feat/gone"));
        let e = checkout_workspace(&place, &t, &ws, &Checkout::Branch, false, &mut made, &log)
            .await
            .unwrap_err();
        assert!(format!("{e:#}").contains("is not on the forge yet"));

        // A forge that does not answer is an error, not a missing branch to start again.
        sh(&repo, "git remote set-url origin ../nowhere.git");
        let mut made = Made::default();
        let ws = ws_at(tmp.join("wt/g"), Some("feat/gone"));
        let e = checkout_workspace(&place, &t, &ws, &Checkout::Branch, true, &mut made, &log)
            .await
            .unwrap_err();
        assert!(
            format!("{e:#}").contains("could not ask the forge"),
            "{e:#}"
        );
        assert!(made.notes.is_empty() && made.branch.is_none());
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn hook_is_posix_sh() {
        assert!(PRE_PUSH.starts_with("#!/bin/sh"));
        assert!(PRE_PUSH.contains("FLEET_ALLOW_FORCE"));
        assert!(PRE_PUSH.contains("*+*"));
    }
}
