//! The task layer of a snapshot (spec: tasks, agents): every task with its workspaces, each
//! workspace with its agent (joined to its live run) and terminals, and the state rolled up
//! from the agents. Worktrees and agents fleet did not start become untracked tasks, so
//! nothing disappears.

use crate::hosts::AGENT;
use crate::model::*;
use crate::procs::canon;
use crate::registry::{AgentRec, Layout, Registry, TaskRec, TerminalRec, WorkspaceRec};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// The registry rows the layer joins (read once per snapshot).
#[derive(Debug, Clone, Default)]
pub struct Records {
    pub tasks: Vec<TaskRec>,
    pub workspaces: Vec<WorkspaceRec>,
    pub agents: Vec<AgentRec>,
    pub terminals: Vec<TerminalRec>,
    /// `record id -> pending step kinds`.
    pub pending: HashMap<String, Vec<String>>,
}

impl Records {
    pub fn load(reg: &Registry) -> Self {
        let tasks = reg.tasks(true).unwrap_or_default();
        let workspaces = reg.all_open_workspaces().unwrap_or_default();
        let agents = reg.all_open_agents().unwrap_or_default();
        let terminals = reg.all_open_terminals().unwrap_or_default();
        let mut pending: HashMap<String, Vec<String>> = HashMap::new();
        for p in reg.pending().unwrap_or_default() {
            let label = p.label();
            pending.entry(p.record_id).or_default().push(label);
        }
        Self {
            tasks,
            workspaces,
            agents,
            terminals,
            pending,
        }
    }
}

/// A task branch without the workspace part: `fix/a+claude` -> `fix/a`.
pub fn task_branch(b: &str) -> &str {
    b.split_once('+').map(|(t, _)| t).unwrap_or(b)
}

fn agent_rows(f: &Fleet) -> Vec<AgentRow> {
    let mut seen = HashSet::new();
    let mut out = vec![];
    for r in &f.overview {
        for a in &r.agents {
            if seen.insert((a.machine.clone(), a.pid)) {
                out.push(a.clone());
            }
        }
    }
    out
}

/// Which pane a pane target is, with its window name.
fn pane_by_target<'a>(f: &'a Fleet, machine: &Option<String>, t: &str) -> Option<&'a PaneRow> {
    f.panes
        .iter()
        .map(|p| &p.pane)
        .find(|p| p.machine == *machine && p.target() == t)
}

/// The run of an agent record among the live rows: first through the host (the process in the
/// workspace's agent window), then, in its path with its harness, by conversation id or port,
/// or the only such run when neither side knows a conversation that could contradict it.
fn find_run<'a>(
    f: &Fleet,
    rows: &'a [AgentRow],
    taken: &HashSet<u32>,
    ws: &WorkspaceRec,
    a: &AgentRec,
) -> Option<&'a AgentRow> {
    let machine = if ws.is_remote() {
        Some(ws.machine_name.clone())
    } else {
        None
    };
    let free = |r: &&AgentRow| r.machine == machine && !taken.contains(&r.pid);
    // Remote rows are built from the registry and carry the id already.
    if let Some(r) = rows
        .iter()
        .filter(free)
        .find(|r| r.agent_id.as_deref() == Some(a.id.as_str()))
    {
        return Some(r);
    }
    let in_host = |r: &&AgentRow| {
        let Some(t) = r.pane_target.as_deref() else {
            return false;
        };
        let (sess, rest) = t.split_once(':').unwrap_or((t, ""));
        if sess != ws.host {
            return false;
        }
        match ws.layout {
            Layout::Panes => rest.ends_with(".1"),
            Layout::Windows => pane_by_target(f, &machine, t)
                .map(|p| p.window_name == AGENT)
                .unwrap_or(false),
        }
    };
    if let Some(r) = rows.iter().filter(free).find(in_host) {
        return Some(r);
    }
    // Outside its host, a run is this agent's only when nothing says otherwise: a run with
    // another conversation is someone else's (an agent started by hand in the same checkout,
    // or in a worktree an old path now links to), and is listed as untracked instead.
    let root = canon(&ws.path);
    let in_path: Vec<&AgentRow> = rows
        .iter()
        .filter(free)
        .filter(|r| r.cwd.starts_with(&root) || r.cwd.starts_with(&ws.path))
        .filter(|r| r.adapter == a.harness)
        .collect();
    if let Some(r) = in_path.iter().find(|r| {
        (a.conversation_id.is_some() && r.session_id == a.conversation_id)
            || (a.port.is_some() && r.port == a.port)
    }) {
        return Some(r);
    }
    match in_path.as_slice() {
        [one] if a.conversation_id.is_none() || one.session_id.is_none() => Some(one),
        _ => None,
    }
}

fn machine_paused(f: &Fleet, ws: &WorkspaceRec) -> bool {
    ws.is_remote()
        && f.machines.iter().any(|m| {
            m.row.id == ws.machine_id
                && matches!(m.row.state, crate::machines::MachineState::Paused { .. })
        })
}

/// The worktree row of a workspace (by path, on its machine).
fn worktree_of<'a>(f: &'a Fleet, ws: &WorkspaceRec) -> Option<&'a WorktreeView> {
    let machine = if ws.is_remote() {
        Some(ws.machine_name.clone())
    } else {
        None
    };
    let root = canon(&ws.path);
    f.worktrees.iter().find(|w| {
        w.worktree.machine == machine && (w.worktree.path == root || w.worktree.path == ws.path)
    })
}

/// The review of a task: a review task's own, else the one on its branch.
fn review_of(f: &Fleet, t: &TaskRec, wts: &[&WorktreeView]) -> Option<ReviewRow> {
    if let (Some(src), Some(id)) = (&t.review_source, t.review_id) {
        return f
            .reviews
            .iter()
            .map(|r| &r.review)
            .find(|r| &r.source == src && r.id == id)
            .cloned();
    }
    let open = wts.iter().find_map(|w| w.review.clone());
    open.or_else(|| {
        let b = t.branch.as_deref()?;
        f.reviews
            .iter()
            .map(|r| &r.review)
            .find(|r| r.source_branch == b)
            .cloned()
    })
}

/// `stopped`, or `stopped · plan` when fleet stopped it while it waited on a plan (question,
/// permission): the wait is still yours to answer after a restart.
pub fn stopped_label(while_: Option<Activity>) -> String {
    match while_.and_then(Activity::wait_word) {
        Some(w) => format!("stopped · {w}"),
        None => "stopped".to_string(),
    }
}

/// Roll a task's state up (spec: tasks, "Status roll-up").
pub fn roll_up(
    agents: &[&AgentView],
    review: Option<&ReviewRow>,
    workspaces: &[WorkspaceView],
) -> TaskState {
    if workspaces.is_empty() {
        return TaskState::Parked;
    }
    if agents
        .iter()
        .any(|a| a.stopped.is_none() && a.activity.is_waiting())
    {
        return TaskState::NeedsYou;
    }
    if let Some(r) = review {
        if matches!(r.status, ReviewStatus::CiFailed | ReviewStatus::Conflicts) {
            return TaskState::Failed;
        }
    }
    let quiet = agents
        .iter()
        .all(|a| a.stopped.is_some() || matches!(a.activity, Activity::Idle | Activity::None));
    if let Some(r) = review {
        let clean = workspaces.iter().all(|w| {
            w.worktree
                .as_ref()
                .map(|t| !t.dirty && t.sync() == Sync::Synced)
                .unwrap_or(true)
        });
        if quiet && clean && !r.status.is_done() && r.ci == Ci::Passed {
            return TaskState::Ready;
        }
        if r.status == ReviewStatus::Merged {
            return TaskState::Merged;
        }
    }
    if agents
        .iter()
        .any(|a| a.stopped.is_none() && a.activity == Activity::Working)
    {
        return TaskState::Working;
    }
    if agents
        .iter()
        .any(|a| a.stopped.is_none() && a.activity == Activity::Idle)
    {
        return TaskState::Idle;
    }
    TaskState::Stopped
}

/// Build the task layer onto a joined snapshot. Stamps every run of a fleet agent with its
/// agent id and address (every copy in the snapshot), and returns the conversation ids seen
/// for agents that had none recorded (`agent id -> conversation id`).
pub fn build(f: &mut Fleet, rec: &Records) -> Vec<(String, String)> {
    let rows = agent_rows(f);
    let mut taken: HashSet<u32> = HashSet::new();
    let mut stamp: HashMap<(Option<String>, u32), (String, String)> = HashMap::new();
    let mut learned = vec![];
    let mut claimed_paths: Vec<(Option<String>, std::path::PathBuf)> = vec![];
    let mut views = vec![];

    for t in &rec.tasks {
        let wss: Vec<&WorkspaceRec> = rec
            .workspaces
            .iter()
            .filter(|w| w.task_id == t.id)
            .collect();
        let mut wviews = vec![];
        let mut wts = vec![];
        for ws in &wss {
            let wt = worktree_of(f, ws);
            if let Some(w) = wt {
                wts.push(w);
            }
            claimed_paths.push((
                if ws.is_remote() {
                    Some(ws.machine_name.clone())
                } else {
                    None
                },
                canon(&ws.path),
            ));
            let address = format!("{}/{}", t.name, ws.name);
            let paused = machine_paused(f, ws);
            let agent = rec
                .agents
                .iter()
                .find(|a| a.workspace_id == ws.id)
                .map(|a| {
                    let run = find_run(f, &rows, &taken, ws, a).cloned();
                    if let Some(r) = &run {
                        taken.insert(r.pid);
                        stamp.insert((r.machine.clone(), r.pid), (a.id.clone(), address.clone()));
                        if a.conversation_id.is_none() {
                            if let Some(sid) = &r.session_id {
                                learned.push((a.id.clone(), sid.clone()));
                            }
                        }
                    }
                    let mut run = run;
                    if let Some(r) = run.as_mut() {
                        r.agent_id = Some(a.id.clone());
                        r.address = Some(address.clone());
                    }
                    let stopped = match (&run, paused) {
                        (Some(_), _) | (None, true) => None,
                        (None, false) if a.stopped => Some(stopped_label(a.stopped_while)),
                        (None, false) => Some("crashed".to_string()),
                    };
                    // A remote agent with no published state is unknown, not crashed.
                    let stopped = if ws.is_remote() && run.is_none() && !a.stopped {
                        Some("unknown".to_string())
                    } else {
                        stopped
                    };
                    AgentView {
                        id: a.id.clone(),
                        name: a.name.clone(),
                        address: address.clone(),
                        harness: a.harness.clone(),
                        profile: a.profile.clone(),
                        model: a.model.clone(),
                        mode: a.mode.clone(),
                        conversation_id: a
                            .conversation_id
                            .clone()
                            .or_else(|| run.as_ref().and_then(|r| r.session_id.clone())),
                        activity: run.as_ref().map(|r| r.activity).unwrap_or(Activity::None),
                        stopped,
                        paused,
                        untracked: false,
                        run,
                    }
                });
            let machine = if ws.is_remote() {
                Some(ws.machine_name.clone())
            } else {
                None
            };
            let terminals = rec
                .terminals
                .iter()
                .filter(|x| x.workspace_id == ws.id)
                .map(|x| TerminalView {
                    id: x.id.clone(),
                    name: x.name.clone(),
                    address: format!("{address}/{}", x.name),
                    command: x.command.clone(),
                    running: terminal_running(f, &machine, ws, &x.name),
                })
                .collect();
            let mut pending = rec.pending.get(&ws.id).cloned().unwrap_or_default();
            pending.extend(rec.pending.get(&t.id).cloned().unwrap_or_default());
            let published = f.remote_ws.get(&ws.id).cloned().unwrap_or_default();
            if let Some(r) = published.rename.as_ref().filter(|r| **r != t.name) {
                pending.push(format!("rename to {r} (asked in the sandbox)"));
            }
            wviews.push(WorkspaceView {
                id: ws.id.clone(),
                task_id: t.id.clone(),
                name: ws.name.clone(),
                address,
                machine: ws.machine.clone(),
                machine_id: ws.machine_id.clone(),
                machine_name: ws.machine_name.clone(),
                remote: ws.is_remote(),
                path: ws.path.clone(),
                local_branch: ws.local_branch.clone(),
                worktree: wt.map(|w| w.worktree.clone()),
                agent,
                terminals,
                pending,
                screen_line: published.line.clone(),
                host: ws.host.clone(),
                layout: ws.layout,
            });
        }
        let review = review_of(f, t, &wts);
        let agents: Vec<&AgentView> = wviews.iter().filter_map(|w| w.agent.as_ref()).collect();
        let state = roll_up(&agents, review.as_ref(), &wviews);
        let last_activity = agents
            .iter()
            .filter_map(|a| a.run.as_ref().and_then(|r| r.last_activity))
            .max();
        views.push(TaskView {
            id: t.id.clone(),
            name: t.name.clone(),
            old_names: t.old_names.clone(),
            project: Some(t.project.clone()),
            kind: t.kind.clone(),
            branch: t.branch.clone(),
            base: t.base.clone(),
            title: t.title.clone().or_else(|| {
                agents
                    .iter()
                    .find_map(|a| a.run.as_ref().and_then(|r| r.title.clone()))
            }),
            prompt: t.prompt.clone(),
            context: t.context.clone(),
            preset: t.preset.clone(),
            machine: Some(t.machine.clone()),
            review,
            state,
            untracked: false,
            created_at: Some(t.created_at),
            last_activity,
            workspaces: wviews,
        });
    }

    // Untracked: worktree rows and outside-repo groups with agents fleet did not start, and
    // agents fleet did not start inside a workspace (listed under that task).
    for row in &f.overview {
        let free: Vec<&AgentRow> = row
            .agents
            .iter()
            .filter(|a| !stamp.contains_key(&(a.machine.clone(), a.pid)))
            .collect();
        if free.is_empty() {
            continue;
        }
        let machine = row.worktree.as_ref().and_then(|w| w.machine.clone());
        let dir = row
            .worktree
            .as_ref()
            .map(|w| w.path.clone())
            .unwrap_or_else(|| row.dir.clone());
        let mut agent_views: Vec<AgentView> = free
            .iter()
            .map(|a| AgentView {
                id: String::new(),
                name: a.adapter.clone(),
                address: String::new(),
                harness: a.adapter.clone(),
                profile: a.adapter.clone(),
                model: a.model.clone(),
                mode: a.mode.clone(),
                conversation_id: a.session_id.clone(),
                activity: a.activity,
                stopped: None,
                paused: false,
                untracked: true,
                run: Some((*a).clone()),
            })
            .collect();
        // Inside a fleet workspace: its task lists them as untracked agents. A workspace holds
        // one agent, so the ones that do not fit get an untracked task of their own rather
        // than disappearing (a second agent started by hand in the same checkout).
        let owner = views.iter_mut().find(|v| {
            v.workspaces.iter().any(|w| {
                let wm = if w.remote {
                    Some(w.machine_name.clone())
                } else {
                    None
                };
                wm == machine && under(&dir, &w.path)
            })
        });
        if let Some(v) = owner {
            let ws = v
                .workspaces
                .iter_mut()
                .find(|w| under(&dir, &w.path))
                .unwrap();
            let mut rest = vec![];
            for mut a in agent_views {
                a.address = format!("{} (untracked)", ws.address);
                if ws.agent.is_none() {
                    ws.agent = Some(a);
                } else {
                    rest.push(a);
                }
            }
            if rest.is_empty() {
                continue;
            }
            agent_views = rest;
        } else if claimed_paths
            .iter()
            .any(|(m, p)| *m == machine && under(&dir, p))
        {
            continue;
        }
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| dir.to_string_lossy().into_owned());
        let id = format!(
            "{}:{}",
            machine.clone().unwrap_or_else(|| "local".into()),
            dir.display()
        );
        let workspaces: Vec<WorkspaceView> = agent_views
            .into_iter()
            .enumerate()
            .map(|(i, a)| WorkspaceView {
                id: format!("{id}#{i}"),
                task_id: id.clone(),
                name: a.name.clone(),
                address: String::new(),
                machine: machine.clone().unwrap_or_else(|| "local".into()),
                machine_id: machine.clone().unwrap_or_else(|| "local".into()),
                machine_name: machine.clone().unwrap_or_else(|| "local".into()),
                remote: machine.is_some(),
                path: dir.clone(),
                local_branch: row.worktree.as_ref().and_then(|w| w.branch.clone()),
                worktree: row.worktree.clone(),
                agent: Some(a),
                terminals: vec![],
                pending: vec![],
                screen_line: None,
                host: String::new(),
                layout: Layout::Windows,
            })
            .collect();
        let agents: Vec<&AgentView> = workspaces.iter().filter_map(|w| w.agent.as_ref()).collect();
        let review = row.reviews.iter().find(|r| !r.status.is_done()).cloned();
        let state = roll_up(&agents, review.as_ref(), &workspaces);
        views.push(TaskView {
            id,
            name,
            old_names: vec![],
            project: row.repo().map(str::to_string),
            kind: "untracked".into(),
            branch: row.worktree.as_ref().and_then(|w| w.branch.clone()),
            base: None,
            title: free.iter().find_map(|a| a.title.clone()),
            prompt: None,
            context: None,
            preset: None,
            machine,
            review,
            state,
            untracked: true,
            created_at: None,
            last_activity: row.last_activity,
            workspaces,
        });
    }

    // Stamp every copy of each fleet run.
    let fix = |a: &mut AgentRow| {
        if let Some((id, addr)) = stamp.get(&(a.machine.clone(), a.pid)) {
            a.agent_id = Some(id.clone());
            a.address = Some(addr.clone());
        }
    };
    for r in &mut f.overview {
        r.agents.iter_mut().for_each(fix);
    }
    for w in &mut f.worktrees {
        w.agents.iter_mut().for_each(fix);
    }
    for r in &mut f.reviews {
        r.agents.iter_mut().for_each(fix);
    }
    for p in &mut f.panes {
        if let Some(a) = p.agent.as_mut() {
            fix(a);
        }
    }
    f.task_views = views;
    learned
}

fn under(p: &Path, root: &Path) -> bool {
    p.starts_with(root) || canon(p).starts_with(canon(root))
}

/// A terminal's window is there. A sandbox's terminals come from what it published (fleet
/// never runs anything on a cloud machine during a refresh); unpublished, they count as running.
fn terminal_running(f: &Fleet, machine: &Option<String>, ws: &WorkspaceRec, name: &str) -> bool {
    if ws.is_remote() {
        return f
            .remote_ws
            .get(&ws.id)
            .and_then(|p| p.terminals.iter().find(|(n, _)| n == name))
            .map(|(_, r)| *r)
            .unwrap_or(true);
    }
    let pane = f.panes.iter().map(|p| &p.pane).find(|p| {
        p.machine == *machine
            && p.session == ws.host
            && match ws.layout {
                Layout::Panes if name == "term-1" => p.pane == 0,
                _ => p.window_name == name,
            }
    });
    pane.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(act: Activity, stopped: Option<&str>) -> AgentView {
        AgentView {
            id: "a".into(),
            name: "x".into(),
            address: "t/x".into(),
            harness: "opencode".into(),
            profile: "opencode".into(),
            model: None,
            mode: None,
            conversation_id: None,
            activity: act,
            stopped: stopped.map(str::to_string),
            paused: false,
            untracked: false,
            run: None,
        }
    }

    fn ws() -> WorkspaceView {
        WorkspaceView {
            id: "w".into(),
            task_id: "t".into(),
            name: "x".into(),
            address: "t/x".into(),
            machine: "laptop".into(),
            machine_id: "laptop".into(),
            machine_name: "laptop".into(),
            remote: false,
            path: "/w".into(),
            local_branch: None,
            worktree: None,
            agent: None,
            terminals: vec![],
            pending: vec![],
            screen_line: None,
            host: "t+x".into(),
            layout: Layout::Windows,
        }
    }

    #[test]
    fn roll_up_rules() {
        let w = vec![ws()];
        let working = agent(Activity::Working, None);
        let asks = agent(Activity::WaitQuestion, None);
        let stopped = agent(Activity::None, Some("stopped"));
        assert_eq!(roll_up(&[&working, &asks], None, &w), TaskState::NeedsYou);
        assert_eq!(roll_up(&[&working, &stopped], None, &w), TaskState::Working);
        assert_eq!(roll_up(&[&stopped], None, &w), TaskState::Stopped);
        assert_eq!(
            roll_up(&[], None, &w),
            TaskState::Stopped,
            "only your own workspace"
        );
        assert_eq!(roll_up(&[], None, &[]), TaskState::Parked);
        assert_eq!(task_branch("fix/a+claude"), "fix/a");
        assert_eq!(task_branch("fix/a"), "fix/a");
    }

    #[test]
    fn stopped_labels() {
        assert_eq!(stopped_label(None), "stopped");
        assert_eq!(stopped_label(Some(Activity::Idle)), "stopped");
        assert_eq!(stopped_label(Some(Activity::WaitPlan)), "stopped · plan");
        assert_eq!(
            stopped_label(Some(Activity::WaitQuestion)),
            "stopped · question"
        );
        let a = agent(
            Activity::None,
            Some(&stopped_label(Some(Activity::WaitPlan))),
        );
        assert_eq!(roll_up(&[&a], None, &[ws()]), TaskState::Stopped);
    }

    fn run(pid: u32, cwd: &str, session: Option<&str>) -> AgentRow {
        AgentRow {
            machine: None,
            adapter: "opencode".into(),
            pid,
            cwd: cwd.into(),
            session_id: session.map(str::to_string),
            title: None,
            mode: None,
            model: None,
            activity: Activity::Idle,
            running_tool: None,
            plan_url: None,
            plan_title: None,
            port: None,
            last_activity: None,
            pane_target: Some(format!("other:1.{pid}")),
            pending: vec![],
            control_url: None,
            control_token: None,
            agent_id: None,
            address: None,
            memory_bytes: None,
            api: None,
        }
    }

    fn ws_rec(path: &str) -> WorkspaceRec {
        WorkspaceRec {
            id: "w".into(),
            task_id: "t".into(),
            name: "opencode".into(),
            machine: "laptop".into(),
            machine_id: "laptop".into(),
            machine_name: "laptop".into(),
            path: path.into(),
            old_paths: vec![],
            local_branch: None,
            host: "t+opencode".into(),
            layout: Layout::Windows,
            reviewed_sha: None,
            created_at: chrono::Utc::now(),
            closed_at: None,
        }
    }

    fn agent_rec(conversation: Option<&str>) -> AgentRec {
        AgentRec {
            id: "a".into(),
            task_id: "t".into(),
            workspace_id: "w".into(),
            name: "opencode".into(),
            harness: "opencode".into(),
            profile: "opencode".into(),
            model: None,
            mode: None,
            conversation_id: conversation.map(str::to_string),
            port: None,
            prompt: None,
            brief_sha: None,
            stopped: false,
            stopped_while: None,
            created_at: chrono::Utc::now(),
            closed_at: None,
        }
    }

    /// Outside its host window, a run in the agent's checkout is its own only when no
    /// conversation contradicts it (a hand-started agent there stays untracked).
    #[test]
    fn find_run_outside_the_host_needs_a_matching_conversation() {
        let f = Fleet::default();
        let none = HashSet::new();
        let w = ws_rec("/no/such/wt");
        let other = [run(1, "/no/such/wt", Some("ses_other"))];
        let mine = [
            run(1, "/no/such/wt", Some("ses_other")),
            run(2, "/no/such/wt/sub", Some("ses_mine")),
        ];
        // Its own conversation, among others: found.
        let a = agent_rec(Some("ses_mine"));
        assert_eq!(find_run(&f, &mine, &none, &w, &a).map(|r| r.pid), Some(2));
        // Only a run with another conversation: not this agent's (was: taken anyway).
        assert!(find_run(&f, &other, &none, &w, &a).is_none());
        // Several runs, none of them its conversation: none (was: the first one).
        let two = [
            run(1, "/no/such/wt", Some("ses_x")),
            run(2, "/no/such/wt", Some("ses_y")),
        ];
        assert!(find_run(&f, &two, &none, &w, &a).is_none());
        // No conversation recorded yet: the only run is its (it learns the id from it).
        let fresh = agent_rec(None);
        assert_eq!(
            find_run(&f, &other, &none, &w, &fresh).map(|r| r.pid),
            Some(1)
        );
        // A run whose conversation is not known yet cannot contradict it.
        let unknown = [run(3, "/no/such/wt", None)];
        assert_eq!(
            find_run(&f, &unknown, &none, &w, &a).map(|r| r.pid),
            Some(3)
        );
    }

    /// A second run in a workspace that already shows its agent gets an untracked task
    /// instead of disappearing.
    #[test]
    fn second_agent_in_a_workspace_is_listed() {
        let mut f = Fleet::default();
        f.overview.push(OverviewRow {
            overall: Overall::Idle,
            worktree: None,
            dir: "/no/such/wt".into(),
            agents: vec![
                run(1, "/no/such/wt", Some("ses_mine")),
                run(2, "/no/such/wt", Some("ses_hand")),
            ],
            panes: vec![],
            reviews: vec![],
            last_activity: None,
        });
        let rec = Records {
            tasks: vec![TaskRec {
                id: "t".into(),
                name: "t".into(),
                old_names: vec![],
                project: "p".into(),
                kind: "start".into(),
                branch: Some("b".into()),
                base: None,
                title: None,
                prompt: None,
                context: None,
                preset: None,
                machine: "laptop".into(),
                review_source: None,
                review_id: None,
                head_sha: None,
                created_at: chrono::Utc::now(),
                closed_at: None,
            }],
            workspaces: vec![ws_rec("/no/such/wt")],
            agents: vec![agent_rec(Some("ses_mine"))],
            ..Default::default()
        };
        build(&mut f, &rec);
        let shown: Vec<(String, u32)> = f
            .task_views
            .iter()
            .flat_map(|t| t.agents())
            .filter_map(|a| a.run.as_ref().map(|r| (a.address.clone(), r.pid)))
            .collect();
        assert!(shown.contains(&("t/opencode".into(), 1)), "{shown:?}");
        assert!(
            shown.contains(&("t/opencode (untracked)".into(), 2)),
            "{shown:?}"
        );
    }
}
