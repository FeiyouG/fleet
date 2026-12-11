//! The snapshot as REST lists: one list per kind of thing (agents, panes, worktrees, reviews,
//! machines, tasks, plus `meta`), each row once, rows pointing at each other by `key`.
//!
//! The server serves each list at `GET /v1/<name>` with an ETag, and tells clients which
//! lists changed after a tick. [`split`] turns a [`Fleet`] into lists; [`assemble`] joins
//! lists back into the exact same `Fleet`, so the TUI's tabs (built on `Fleet`) keep working
//! unchanged on top of the lists.
//!
//! Keys are strings that stay stable across ticks: `agent:<id>` for a run of an agent fleet
//! started (`agent:<machine>:<pid>` for one it did not), `pane:<machine>:<session:w.p>`,
//! `wt:<machine>:<path>`, `<source>!<id>` for a review, `<profile>:<id>` for a machine,
//! `task:<id>`, `ws:<id>` and `term:<id>` for tasks, workspaces and terminals (ids never change
//! on rename). `<machine>` is `local` for this computer. The field is `key`, not `id`, because review and machine rows already carry an
//! `id` of their own (the forge's number, the provider's id).

use crate::join::{overview_order, pane_of, sort_agents};
use crate::machines::MachineRow;
use crate::model::*;
use crate::status;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// Every list the server serves, in a fixed order (also the order of `changed` events).
pub const RESOURCES: [&str; 10] = [
    "meta",
    "agents",
    "panes",
    "worktrees",
    "reviews",
    "machines",
    "tasks",
    "workspaces",
    "terminals",
    "projects",
];

/// `GET /v1/meta`: when the snapshot was taken and what went wrong collecting it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct Meta {
    pub taken_at: Option<DateTime<Utc>>,
    pub reviews_fetched_at: Option<DateTime<Utc>>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentItem {
    pub key: String,
    /// The worktree it works in; `None` = outside every configured repo.
    pub worktree_key: Option<String>,
    /// The tmux pane hosting it.
    pub pane_key: Option<String>,
    #[serde(flatten)]
    pub agent: AgentRow,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PaneItem {
    pub key: String,
    pub worktree_key: Option<String>,
    pub agent_key: Option<String>,
    #[serde(flatten)]
    pub pane: PaneRow,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorktreeItem {
    pub key: String,
    pub overall: Overall,
    pub gc: GcVerdict,
    /// Its agents, needs-you first (the order the tabs show).
    pub agent_keys: Vec<String>,
    pub pane_keys: Vec<String>,
    /// The open reviews matched to it (rows of `/v1/reviews`).
    pub review_keys: Vec<String>,
    /// The one review that decides its status: the first open one, else the first. Points
    /// into `/v1/reviews` when it is open; a merged one is in `merged_reviews`.
    pub review_key: Option<String>,
    /// When no open review is on its branch: the merged one(s) the forge reports for it.
    /// They are not open reviews, so `/v1/reviews` does not list them.
    #[serde(default)]
    pub merged_reviews: Vec<ReviewRow>,
    pub last_activity: Option<DateTime<Utc>>,
    #[serde(flatten)]
    pub worktree: WorktreeRow,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ReviewItem {
    pub key: String,
    pub worktree_keys: Vec<String>,
    pub agent_keys: Vec<String>,
    #[serde(flatten)]
    pub review: ReviewRow,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MachineItem {
    pub key: String,
    pub profile: String,
    pub tasks: Vec<String>,
    #[serde(flatten)]
    pub machine: MachineRow,
}

/// `GET /v1/tasks`: a task with its rolled-up state; its workspaces are in `/v1/workspaces`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskItem {
    pub key: String,
    pub address: String,
    pub workspace_keys: Vec<String>,
    /// Its agents' runs in `/v1/agents`.
    pub agent_keys: Vec<String>,
    pub review_key: Option<String>,
    #[serde(flatten)]
    pub task: TaskView,
}

/// `GET /v1/workspaces`: one checkout on one machine, its agent record (with `run_key`
/// pointing at its live run) and its terminals.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorkspaceItem {
    pub key: String,
    pub task_key: String,
    pub worktree_key: Option<String>,
    /// The agent's live run in `/v1/agents`.
    pub run_key: Option<String>,
    pub terminal_keys: Vec<String>,
    #[serde(flatten)]
    pub workspace: WorkspaceView,
}

/// `GET /v1/terminals`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TerminalItem {
    pub key: String,
    pub workspace_key: String,
    #[serde(flatten)]
    pub terminal: TerminalView,
}

/// `GET /v1/projects`: a project's pin and place in the user's order (spec: views, "Project
/// order is fleet state"). Every project with a pin or a place is listed, configured or not.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct ProjectItem {
    pub key: String,
    pub name: String,
    pub pinned: bool,
    pub position: usize,
}

/// One list as served: `{"items": [...]}` (an object, so fields can be added later).
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "{T}List")]
pub struct Items<T> {
    pub items: Vec<T>,
}

/// All lists of one snapshot.
#[derive(Debug, Clone, Default)]
pub struct Lists {
    pub meta: Meta,
    pub agents: Vec<AgentItem>,
    pub panes: Vec<PaneItem>,
    pub worktrees: Vec<WorktreeItem>,
    pub reviews: Vec<ReviewItem>,
    pub machines: Vec<MachineItem>,
    pub tasks: Vec<TaskItem>,
    pub workspaces: Vec<WorkspaceItem>,
    pub terminals: Vec<TerminalItem>,
    pub projects: Vec<ProjectItem>,
}

fn machine_part(m: &Option<String>) -> &str {
    m.as_deref().unwrap_or("local")
}

pub fn agent_key(a: &AgentRow) -> String {
    match &a.agent_id {
        Some(id) => format!("agent:{id}"),
        None => format!("agent:{}:{}", machine_part(&a.machine), a.pid),
    }
}
pub fn task_key(t: &TaskView) -> String {
    format!("task:{}", t.id)
}
pub fn workspace_key(w: &WorkspaceView) -> String {
    format!("ws:{}", w.id)
}
pub fn terminal_key(t: &TerminalView) -> String {
    format!("term:{}", t.id)
}
pub fn pane_key(p: &PaneRow) -> String {
    format!("pane:{}:{}", machine_part(&p.machine), p.target())
}
pub fn worktree_key(w: &WorktreeRow) -> String {
    format!("wt:{}:{}", machine_part(&w.machine), w.path.display())
}
pub fn review_key(r: &ReviewRow) -> String {
    format!("{}!{}", r.source, r.id)
}
pub fn machine_key(m: &MachineView) -> String {
    format!("{}:{}", m.profile, m.row.id)
}

impl Lists {
    /// The JSON body of one list (`meta` is the object itself, the others `{"items": …}`).
    pub fn body(&self, name: &str) -> Option<Vec<u8>> {
        #[derive(Serialize, schemars::JsonSchema)]
        struct Out<'a, T> {
            items: &'a [T],
        }
        fn out<T: Serialize>(items: &[T]) -> serde_json::Result<Vec<u8>> {
            serde_json::to_vec(&Out { items })
        }
        let v = match name {
            "meta" => serde_json::to_vec(&self.meta),
            "agents" => out(&self.agents),
            "panes" => out(&self.panes),
            "worktrees" => out(&self.worktrees),
            "reviews" => out(&self.reviews),
            "machines" => out(&self.machines),
            "tasks" => out(&self.tasks),
            "workspaces" => out(&self.workspaces),
            "terminals" => out(&self.terminals),
            "projects" => out(&self.projects),
            _ => return None,
        };
        v.ok()
    }

    /// Fill one list from its JSON body (the inverse of [`Lists::body`]).
    pub fn set(&mut self, name: &str, body: &[u8]) -> serde_json::Result<()> {
        match name {
            "meta" => self.meta = serde_json::from_slice(body)?,
            "agents" => self.agents = serde_json::from_slice::<Items<_>>(body)?.items,
            "panes" => self.panes = serde_json::from_slice::<Items<_>>(body)?.items,
            "worktrees" => self.worktrees = serde_json::from_slice::<Items<_>>(body)?.items,
            "reviews" => self.reviews = serde_json::from_slice::<Items<_>>(body)?.items,
            "machines" => self.machines = serde_json::from_slice::<Items<_>>(body)?.items,
            "tasks" => self.tasks = serde_json::from_slice::<Items<_>>(body)?.items,
            "workspaces" => self.workspaces = serde_json::from_slice::<Items<_>>(body)?.items,
            "terminals" => self.terminals = serde_json::from_slice::<Items<_>>(body)?.items,
            "projects" => self.projects = serde_json::from_slice::<Items<_>>(body)?.items,
            _ => {}
        }
        Ok(())
    }
}

/// Split a snapshot into lists. Every agent sits in exactly one Overview row (its
/// worktree's, or an outside-repo group), which gives its `worktree_key`.
pub fn split(f: &Fleet) -> Lists {
    let listed: HashSet<String> = f.reviews.iter().map(|r| review_key(&r.review)).collect();
    let mut agents = vec![];
    let mut seen_agents = HashSet::new();
    let mut overview_by_wt: HashMap<String, &OverviewRow> = HashMap::new();
    for row in &f.overview {
        let wk = row.worktree.as_ref().map(worktree_key);
        if let Some(k) = &wk {
            overview_by_wt.insert(k.clone(), row);
        }
        for a in &row.agents {
            let k = agent_key(a);
            if seen_agents.insert(k.clone()) {
                agents.push(AgentItem {
                    pane_key: a
                        .pane_target
                        .as_ref()
                        .map(|t| format!("pane:{}:{t}", machine_part(&a.machine))),
                    key: k,
                    worktree_key: wk.clone(),
                    agent: a.clone(),
                });
            }
        }
    }

    let panes = f
        .panes
        .iter()
        .map(|pv| PaneItem {
            key: pane_key(&pv.pane),
            worktree_key: pv.worktree.as_ref().map(worktree_key),
            agent_key: pv.agent.as_ref().map(agent_key),
            pane: pv.pane.clone(),
        })
        .collect();

    let worktrees = f
        .worktrees
        .iter()
        .map(|wv| {
            let key = worktree_key(&wv.worktree);
            let row = overview_by_wt.get(&key);
            WorktreeItem {
                overall: wv.overall,
                gc: wv.gc.clone(),
                agent_keys: wv.agents.iter().map(agent_key).collect(),
                pane_keys: wv.panes.iter().map(pane_key).collect(),
                review_keys: row
                    .map(|r| {
                        r.reviews
                            .iter()
                            .map(review_key)
                            .filter(|k| listed.contains(k))
                            .collect()
                    })
                    .unwrap_or_default(),
                merged_reviews: row
                    .map(|r| {
                        r.reviews
                            .iter()
                            .filter(|x| !listed.contains(&review_key(x)))
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default(),
                review_key: wv.review.as_ref().map(review_key),
                last_activity: row.and_then(|r| r.last_activity),
                worktree: wv.worktree.clone(),
                key,
            }
        })
        .collect();

    let reviews: Vec<ReviewItem> = f
        .reviews
        .iter()
        .map(|rv| ReviewItem {
            key: review_key(&rv.review),
            worktree_keys: rv.worktrees.iter().map(worktree_key).collect(),
            agent_keys: rv.agents.iter().map(agent_key).collect(),
            review: rv.review.clone(),
        })
        .collect();

    Lists {
        meta: Meta {
            taken_at: f.taken_at,
            reviews_fetched_at: f.reviews_fetched_at,
            warnings: f.warnings.clone(),
        },
        agents,
        panes,
        worktrees,
        reviews,
        machines: f
            .machines
            .iter()
            .map(|m| MachineItem {
                key: machine_key(m),
                profile: m.profile.clone(),
                tasks: m.tasks.clone(),
                machine: m.row.clone(),
            })
            .collect(),
        tasks: f
            .task_views
            .iter()
            .map(|t| {
                let mut task = t.clone();
                task.workspaces = vec![];
                TaskItem {
                    key: task_key(t),
                    address: t.name.clone(),
                    workspace_keys: t.workspaces.iter().map(workspace_key).collect(),
                    agent_keys: t
                        .agents()
                        .filter_map(|a| a.run.as_ref())
                        .map(agent_key)
                        .collect(),
                    review_key: t.review.as_ref().map(review_key),
                    task,
                }
            })
            .collect(),
        workspaces: f
            .task_views
            .iter()
            .flat_map(|t| {
                t.workspaces.iter().map(move |w| {
                    let mut ws = w.clone();
                    ws.terminals = vec![];
                    let run_key = ws
                        .agent
                        .as_mut()
                        .and_then(|a| a.run.take())
                        .map(|r| agent_key(&r));
                    WorkspaceItem {
                        key: workspace_key(w),
                        task_key: task_key(t),
                        worktree_key: w.worktree.as_ref().map(worktree_key),
                        run_key,
                        terminal_keys: w.terminals.iter().map(terminal_key).collect(),
                        workspace: ws,
                    }
                })
            })
            .collect(),
        terminals: f
            .task_views
            .iter()
            .flat_map(|t| t.workspaces.iter())
            .flat_map(|w| {
                w.terminals.iter().map(move |x| TerminalItem {
                    key: terminal_key(x),
                    workspace_key: workspace_key(w),
                    terminal: x.clone(),
                })
            })
            .collect(),
        projects: f
            .projects
            .order
            .iter()
            .enumerate()
            .map(|(i, n)| ProjectItem {
                key: format!("project:{n}"),
                name: n.clone(),
                pinned: f.projects.pinned.contains(n),
                position: i,
            })
            .collect(),
    }
}

/// Join lists back into a [`Fleet`]: `assemble(&split(f))` equals `f`. A key that points
/// at nothing (lists fetched at slightly different ticks) is skipped.
pub fn assemble(l: &Lists) -> Fleet {
    let agents: HashMap<&str, &AgentRow> = l
        .agents
        .iter()
        .map(|a| (a.key.as_str(), &a.agent))
        .collect();
    let panes: HashMap<&str, &PaneRow> =
        l.panes.iter().map(|p| (p.key.as_str(), &p.pane)).collect();
    let wts: HashMap<&str, &WorktreeRow> = l
        .worktrees
        .iter()
        .map(|w| (w.key.as_str(), &w.worktree))
        .collect();
    let reviews: HashMap<&str, &ReviewRow> = l
        .reviews
        .iter()
        .map(|r| (r.key.as_str(), &r.review))
        .collect();
    fn pick<T: Clone>(m: &HashMap<&str, &T>, keys: &[String]) -> Vec<T> {
        keys.iter()
            .filter_map(|k| m.get(k.as_str()).map(|v| (*v).clone()))
            .collect()
    }

    let mut overview = vec![];
    let mut worktree_views = vec![];
    for w in &l.worktrees {
        let ags = pick(&agents, &w.agent_keys);
        let pns = pick(&panes, &w.pane_keys);
        let mut rvs = pick(&reviews, &w.review_keys);
        rvs.extend(w.merged_reviews.iter().cloned());
        // The joiner's rule (join.rs), so a merged review keeps deciding gc.
        let primary = rvs
            .iter()
            .find(|r| !r.status.is_done())
            .or(rvs.first())
            .cloned();
        overview.push(OverviewRow {
            overall: w.overall,
            worktree: Some(w.worktree.clone()),
            dir: w.worktree.path.clone(),
            agents: ags.clone(),
            panes: pns.clone(),
            reviews: rvs,
            last_activity: w.last_activity,
        });
        worktree_views.push(WorktreeView {
            worktree: w.worktree.clone(),
            overall: w.overall,
            agents: ags,
            panes: pns,
            review: primary,
            gc: w.gc.clone(),
        });
    }

    // Agents outside every repo: one group per working directory, as the joiner builds them.
    let mut outside: Vec<(PathBuf, Vec<&AgentItem>)> = vec![];
    for a in l.agents.iter().filter(|a| a.worktree_key.is_none()) {
        match outside.iter_mut().find(|(d, _)| *d == a.agent.cwd) {
            Some((_, v)) => v.push(a),
            None => outside.push((a.agent.cwd.clone(), vec![a])),
        }
    }
    outside.sort_by(|a, b| a.0.cmp(&b.0));
    for (dir, items) in outside {
        let ags = sort_agents(items.iter().map(|a| a.agent.clone()).collect());
        let all_panes: Vec<PaneRow> = l.panes.iter().map(|p| p.pane.clone()).collect();
        let pns: Vec<PaneRow> = ags.iter().filter_map(|a| pane_of(a, &all_panes)).collect();
        overview.push(OverviewRow {
            overall: status::overall(None, &ags, None),
            worktree: None,
            dir,
            last_activity: ags.iter().filter_map(|a| a.last_activity).max(),
            agents: ags,
            panes: pns,
            reviews: vec![],
        });
    }
    overview_order(&mut overview);

    Fleet {
        taken_at: l.meta.taken_at,
        reviews_fetched_at: l.meta.reviews_fetched_at,
        overview,
        panes: l
            .panes
            .iter()
            .map(|p| PaneView {
                pane: p.pane.clone(),
                worktree: p
                    .worktree_key
                    .as_deref()
                    .and_then(|k| wts.get(k).map(|w| (*w).clone())),
                agent: p
                    .agent_key
                    .as_deref()
                    .and_then(|k| agents.get(k).map(|a| (*a).clone())),
            })
            .collect(),
        worktrees: worktree_views,
        reviews: l
            .reviews
            .iter()
            .map(|r| ReviewView {
                review: r.review.clone(),
                worktrees: pick(&wts, &r.worktree_keys),
                agents: pick(&agents, &r.agent_keys),
            })
            .collect(),
        machines: l
            .machines
            .iter()
            .map(|m| MachineView {
                profile: m.profile.clone(),
                row: m.machine.clone(),
                tasks: m.tasks.clone(),
            })
            .collect(),
        task_views: task_views(l, &agents),
        tasks: vec![],
        projects: {
            let mut ps: Vec<&ProjectItem> = l.projects.iter().collect();
            ps.sort_by_key(|p| p.position);
            crate::views::Projects {
                order: ps.iter().map(|p| p.name.clone()).collect(),
                pinned: ps
                    .iter()
                    .filter(|p| p.pinned)
                    .map(|p| p.name.clone())
                    .collect(),
            }
        },
        warnings: l.meta.warnings.clone(),
        remote_ws: Default::default(),
    }
    .with_briefs()
}

/// The task layer from its three lists, agents' runs put back from `/v1/agents`.
fn task_views(l: &Lists, agents: &HashMap<&str, &AgentRow>) -> Vec<TaskView> {
    let terms: HashMap<&str, &TerminalView> = l
        .terminals
        .iter()
        .map(|t| (t.key.as_str(), &t.terminal))
        .collect();
    let wss: HashMap<&str, &WorkspaceItem> =
        l.workspaces.iter().map(|w| (w.key.as_str(), w)).collect();
    l.tasks
        .iter()
        .map(|t| {
            let mut v = t.task.clone();
            v.workspaces = t
                .workspace_keys
                .iter()
                .filter_map(|k| wss.get(k.as_str()))
                .map(|w| {
                    let mut ws = w.workspace.clone();
                    if let (Some(a), Some(k)) = (ws.agent.as_mut(), &w.run_key) {
                        a.run = agents.get(k.as_str()).map(|r| (*r).clone());
                    }
                    ws.terminals = w
                        .terminal_keys
                        .iter()
                        .filter_map(|k| terms.get(k.as_str()).map(|x| (*x).clone()))
                        .collect();
                    ws
                })
                .collect();
            v
        })
        .collect()
}

impl Fleet {
    fn with_briefs(mut self) -> Self {
        self.tasks = crate::snapshot::briefs(&self.task_views);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        Activity, AgentView, Overall, OverviewRow, TaskState, TerminalView, WorkspaceView,
    };
    use crate::registry::Layout;

    fn run(pid: u32, id: &str) -> AgentRow {
        AgentRow {
            machine: None,
            adapter: "opencode".into(),
            pid,
            cwd: format!("/w/fix-a+{id}").into(),
            session_id: Some(format!("ses_{pid}")),
            title: Some("t".into()),
            mode: Some("plan".into()),
            model: Some("m".into()),
            activity: Activity::Working,
            running_tool: None,
            plan_url: None,
            plan_title: None,
            port: None,
            last_activity: None,
            pane_target: Some(format!("fix-a+{id}:agent.0")),
            pending: vec![],
            control_url: None,
            control_token: None,
            agent_id: Some(format!("a_{id}")),
            address: Some(format!("fix-a/{id}")),
            memory_bytes: None,
            api: None,
        }
    }

    fn ws(id: &str, r: Option<AgentRow>, terms: &[&str]) -> WorkspaceView {
        WorkspaceView {
            id: format!("w_{id}"),
            task_id: "t_1".into(),
            name: id.into(),
            address: format!("fix-a/{id}"),
            machine: "laptop".into(),
            machine_id: "laptop".into(),
            machine_name: "laptop".into(),
            remote: false,
            path: format!("/w/fix-a+{id}").into(),
            local_branch: Some(format!("fix/a+{id}")),
            worktree: None,
            agent: r.map(|r| AgentView {
                id: format!("a_{id}"),
                name: id.into(),
                address: format!("fix-a/{id}"),
                harness: "opencode".into(),
                profile: "opencode".into(),
                model: Some("m".into()),
                mode: Some("plan".into()),
                conversation_id: r.session_id.clone(),
                activity: r.activity,
                stopped: None,
                paused: false,
                untracked: false,
                run: Some(r),
            }),
            terminals: terms
                .iter()
                .map(|t| TerminalView {
                    id: format!("x_{id}{t}"),
                    name: t.to_string(),
                    address: format!("fix-a/{id}/{t}"),
                    command: None,
                    running: true,
                })
                .collect(),
            pending: vec![],
            screen_line: None,
            host: format!("fix-a+{id}"),
            layout: Layout::Windows,
        }
    }

    /// The task lists round-trip: `assemble(split(f))` gives back the same task views, with
    /// each agent's live run put back from `/v1/agents`.
    #[test]
    fn task_lists_round_trip() {
        let (a, b) = (run(11, "opencode"), run(12, "claude"));
        let task = TaskView {
            id: "t_1".into(),
            name: "fix-a".into(),
            old_names: vec!["wip-x7k2".into()],
            project: Some("demo".into()),
            kind: "start".into(),
            branch: Some("fix/a".into()),
            base: Some("main".into()),
            title: Some("Fix the limiter".into()),
            prompt: Some("fix it".into()),
            context: Some("ctx".into()),
            preset: Some("start".into()),
            machine: Some("laptop".into()),
            review: None,
            state: TaskState::Working,
            untracked: false,
            created_at: None,
            last_activity: None,
            workspaces: vec![
                ws("opencode", Some(a.clone()), &["term-1", "term-2"]),
                ws("claude", Some(b.clone()), &["term-1"]),
                ws("me", None, &["term-1"]),
            ],
        };
        let parked = TaskView {
            id: "t_2".into(),
            name: "parked".into(),
            workspaces: vec![],
            state: TaskState::Parked,
            ..task.clone()
        };
        let f = Fleet {
            overview: vec![OverviewRow {
                overall: Overall::Working,
                worktree: None,
                dir: "/w".into(),
                agents: vec![a, b],
                panes: vec![],
                reviews: vec![],
                last_activity: None,
            }],
            task_views: vec![task, parked],
            ..Default::default()
        };
        let l = split(&f);
        assert_eq!(l.tasks.len(), 2);
        assert_eq!(l.workspaces.len(), 3);
        assert_eq!(l.terminals.len(), 4);
        assert_eq!(l.tasks[0].key, "task:t_1");
        assert_eq!(
            l.tasks[0].agent_keys,
            vec!["agent:a_opencode", "agent:a_claude"]
        );
        assert!(l.tasks[0].task.workspaces.is_empty(), "not sent twice");
        assert!(l.workspaces[0]
            .workspace
            .agent
            .as_ref()
            .unwrap()
            .run
            .is_none());
        assert_eq!(l.workspaces[0].run_key.as_deref(), Some("agent:a_opencode"));
        // Through JSON, as the server sends it.
        let mut back = Lists::default();
        for n in RESOURCES {
            back.set(n, &l.body(n).unwrap()).unwrap();
        }
        let g = assemble(&back);
        assert_eq!(g.task_views, f.task_views);
        assert_eq!(g.tasks.len(), 3, "a brief per workspace");
    }
}
