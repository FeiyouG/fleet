//! Tasks tab (spec: task-ui, "Tasks first"): [project section] → task → one row per
//! workspace with its agent (or "your workspace"), machine, model, state and terminals.
//! Parked and untracked tasks are listed with their marks.

use super::{
    bucket_overall, in_machine_scope, machine_of, render_table, review_cell, sections, tree_label,
    Item, Node, NodeData, RowKey, Section, Tab, TreeNode,
};
use crate::tui::app::App;
use crate::tui::util::{self, dim, trunc};
use fleet_core::model::{TaskState, TaskView, WorkspaceView};
use fleet_core::views::Sort;
use ratatui::prelude::*;
use ratatui::widgets::{Cell, Row};

/// The task's machine, for the machine scope: its first workspace's (`None` = this computer).
fn task_machine(t: &TaskView) -> Option<&str> {
    t.workspaces
        .iter()
        .find(|w| w.remote)
        .map(|w| w.machine_name.as_str())
}

fn in_scope(app: &App, t: &TaskView) -> bool {
    let machine_ok = t.workspaces.is_empty()
        || t.workspaces
            .iter()
            .any(|w| in_machine_scope(app, w.remote.then_some(w.machine_name.as_str())));
    let project_ok = app
        .tabs
        .project
        .as_deref()
        .is_none_or(|p| t.project.as_deref() == Some(p));
    machine_ok && project_ok && super::in_task_scope(app, Some(&t.name))
}

/// Tasks of the scoped project(s) and machines, sorted.
pub fn scoped(app: &App) -> Vec<&TaskView> {
    let mut v: Vec<&TaskView> = app
        .fleet
        .task_views
        .iter()
        .filter(|t| in_scope(app, t))
        .collect();
    let created = |t: &TaskView| t.created_at.map(|c| c.timestamp()).unwrap_or(0);
    match app.prefs(Tab::Tasks).sort {
        Sort::Status => v.sort_by(|a, b| {
            a.state
                .cmp(&b.state)
                .then(b.last_activity.cmp(&a.last_activity))
                .then(a.name.cmp(&b.name))
        }),
        Sort::Updated => v.sort_by_key(|t| std::cmp::Reverse(t.last_activity)),
        Sort::Created => v.sort_by_key(|t| -created(t)),
        Sort::Name => v.sort_by(|a, b| a.name.cmp(&b.name)),
    }
    v
}

fn task_node(t: &TaskView) -> TreeNode {
    let children = t
        .workspaces
        .iter()
        .map(|w| {
            TreeNode::leaf(
                RowKey::Workspace(w.id.clone()),
                NodeData::Workspace {
                    task: t.name.clone(),
                    untracked: t.untracked,
                    review: t.review.clone(),
                    view: w.clone(),
                },
            )
        })
        .collect();
    TreeNode::new(
        RowKey::Task(t.id.clone()),
        NodeData::Task(Box::new(t.clone())),
        children,
    )
}

fn summary(tasks: &[&TaskView]) -> String {
    let needs = tasks
        .iter()
        .filter(|t| t.state == TaskState::NeedsYou)
        .count();
    let agents: usize = tasks.iter().map(|t| t.agent_count()).sum();
    format!(
        "{} tasks · {} agents · {} need you",
        tasks.len(),
        agents,
        needs
    )
}

pub fn build(app: &App) -> Vec<TreeNode> {
    let items: Vec<Item> = scoped(app)
        .into_iter()
        .map(|t| Item {
            project: t.project.clone(),
            status: bucket_overall(t.state.overall()),
            machine: machine_of(app, task_machine(t)).1,
            node: task_node(t),
        })
        .collect();
    sections(app, Tab::Tasks, items, &|_| true, &|sec, nodes| {
        let ts: Vec<&TaskView> = nodes
            .iter()
            .filter_map(|n| match &n.data {
                NodeData::Task(t) => Some(t.as_ref()),
                _ => None,
            })
            .collect();
        match sec {
            Section::Outside => format!("{} tasks outside configured projects", ts.len()),
            _ => summary(&ts),
        }
    })
}

/// `◆ needs you` in the task-state colours.
pub fn state_span(s: TaskState) -> Span<'static> {
    Span::styled(
        format!("{} {}", s.glyph(), s.label().to_lowercase()),
        util::overall_style(s.overall()),
    )
}

/// Agent cells of a workspace row: `opencode · 1.1 GB`, the model, and the state (`● working`,
/// `■ stopped`, `· your workspace`).
fn ws_agent_cells(app: &App, w: &WorkspaceView) -> (Cell<'static>, Cell<'static>, Cell<'static>) {
    match &w.agent {
        None => (
            Cell::from(Span::styled("· your workspace", dim())),
            Cell::from(""),
            Cell::from(""),
        ),
        Some(a) => {
            let style = if a.stopped.is_some() {
                dim()
            } else {
                util::activity_style(a.activity)
            };
            let paused = super::paused(app, w.remote.then_some(w.machine_name.as_str()));
            let glyph = if paused { "⏸" } else { a.glyph() };
            let agent = match a.memory_label() {
                Some(m) => Line::from(vec![
                    Span::raw(a.harness.clone()),
                    Span::styled(format!(" · {m}"), dim()),
                ]),
                None => Line::from(a.harness.clone()),
            };
            (
                Cell::from(agent),
                Cell::from(Span::styled(trunc(a.model_now().unwrap_or("—"), 22), dim())),
                Cell::from(Span::styled(format!("{glyph} {}", a.state_label()), style)),
            )
        }
    }
}

pub fn draw(f: &mut Frame, area: Rect, app: &mut App, nodes: &[Node], selected: usize) {
    let rows: Vec<Row> = nodes
        .iter()
        .map(|n| match &n.data {
            NodeData::Project { name, summary } => Row::new(vec![
                Cell::from(Line::from(vec![
                    Span::styled(if n.unfolded { "▾ " } else { "▸ " }, dim()),
                    Span::styled(
                        name.clone(),
                        Style::default()
                            .add_modifier(Modifier::BOLD)
                            .fg(Color::Cyan),
                    ),
                ])),
                Cell::from(Span::styled(summary.clone(), dim())),
            ]),
            NodeData::Task(t) => {
                let mark = if t.untracked {
                    " (untracked)"
                } else if t.state == TaskState::Parked {
                    " ▫ parked"
                } else {
                    ""
                };
                // A task with no workspace is still a top-level item, not a child row.
                let label = if n.has_children {
                    tree_label(n, &format!("{}{mark}", trunc(&t.name, 28)))
                } else {
                    Line::from(vec![
                        Span::raw("  ".repeat(n.depth as usize + 1)),
                        Span::raw(format!("{}{mark}", trunc(&t.name, 28))),
                    ])
                };
                Row::new(vec![
                    Cell::from(label),
                    Cell::from(Line::from(state_span(t.state))),
                    Cell::from(Span::raw(trunc(
                        t.title.as_deref().or(t.prompt.as_deref()).unwrap_or(""),
                        40,
                    ))),
                    review_cell(t.review.as_ref()),
                    Cell::from(Span::styled(
                        match t.agent_count() {
                            0 => "no agent".to_string(),
                            1 => "1 agent".to_string(),
                            k => format!("{k} agents"),
                        },
                        dim(),
                    )),
                    Cell::from(Span::styled(
                        t.created_at
                            .map(|c| format!("{} old", util::ago(Some(c))))
                            .unwrap_or_default(),
                        dim(),
                    )),
                    Cell::from(""),
                ])
            }
            NodeData::Workspace { view: w, .. } => {
                let (agent, model, state) = ws_agent_cells(app, w);
                let terms: Vec<String> = w
                    .terminals
                    .iter()
                    .map(|t| {
                        if t.running {
                            t.name.clone()
                        } else {
                            format!("{}(ended)", t.name)
                        }
                    })
                    .collect();
                let machine = format!("{} {}", if w.remote { "☁" } else { "▣" }, w.machine_name);
                Row::new(vec![
                    Cell::from(tree_label(n, &trunc(&w.name, 24))),
                    state,
                    agent,
                    model,
                    Cell::from(Span::styled(trunc(&machine, 24), dim())),
                    Cell::from(Span::styled(trunc(&terms.join(" "), 24), dim())),
                    Cell::from(Span::styled(
                        w.pending.first().cloned().unwrap_or_default(),
                        Style::default().fg(Color::Yellow),
                    )),
                ])
            }
            _ => Row::new(vec![Cell::from("")]),
        })
        .collect();
    render_table(
        f,
        area,
        vec![
            "TASK",
            "STATE",
            "TITLE / AGENT",
            "REVIEW / MODEL",
            "AGENTS / MACHINE",
            "AGE / TERMINALS",
            "",
        ],
        vec![
            Constraint::Length(34),
            Constraint::Length(18),
            Constraint::Length(42),
            Constraint::Length(24),
            Constraint::Length(26),
            Constraint::Length(26),
            Constraint::Min(10),
        ],
        rows,
        selected,
    );
}

/// The detail panel of a task row: its Overview in brief.
pub fn detail(t: &TaskView) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(vec![
        Span::raw(" "),
        state_span(t.state),
        Span::styled(format!("  {}", t.name), util::accent()),
        Span::raw(format!(
            "  {}",
            t.title.as_deref().unwrap_or("(no title yet)")
        )),
    ])];
    let mut facts = vec![];
    if let Some(b) = &t.branch {
        facts.push(format!("{b} → {}", t.base.as_deref().unwrap_or("main")));
    }
    if let Some(p) = &t.preset {
        facts.push(format!("preset {p}"));
    }
    if let Some(r) = &t.review {
        facts.push(format!(
            "{} {} · CI {} · {} open threads · {} approvals",
            r.display_id,
            r.status.label(),
            r.ci.glyph(),
            r.threads.unresolved,
            r.approvals.len()
        ));
    }
    lines.push(Line::from(Span::styled(
        format!("   {}", facts.join(" · ")),
        dim(),
    )));
    if let Some(c) = t.context.as_deref().filter(|c| !c.trim().is_empty()) {
        lines.push(Line::from(Span::styled(
            format!("   context: {}", trunc(&c.replace('\n', " "), 160)),
            dim(),
        )));
    }
    if let Some(p) = t.prompt.as_deref() {
        lines.push(Line::from(Span::styled(
            format!("   prompt: {}", trunc(&p.replace('\n', " "), 160)),
            dim(),
        )));
    }
    lines
}

/// The detail panel of a workspace row.
pub fn ws_detail(task: &str, w: &WorkspaceView) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(vec![
        Span::styled(format!(" {task}/{} ", w.name), util::accent()),
        Span::raw(format!(
            "on {} · {}",
            w.machine_name,
            w.local_branch.as_deref().unwrap_or("(detached)")
        )),
        Span::styled(format!(" · {}", w.path.display()), dim()),
    ])];
    if let Some(a) = &w.agent {
        lines.push(Line::from(vec![
            Span::styled(
                format!("   {} {} ", a.glyph(), a.state_label()),
                util::activity_style(a.activity),
            ),
            Span::raw(format!(
                "{} · {} · {}",
                a.harness,
                a.model_now().unwrap_or("model ?"),
                a.conversation_id
                    .as_deref()
                    .unwrap_or("no conversation yet")
            )),
        ]));
        if let Some(run) = &a.run {
            if let Some(u) = &run.plan_url {
                lines.push(Line::from(Span::styled(format!("   plan {u}"), dim())));
            }
        }
    }
    if let Some(wt) = &w.worktree {
        lines.push(Line::from(Span::styled(
            format!(
                "   {} · {}{}",
                wt.sync_glyph(),
                if wt.dirty { "modified" } else { "clean" },
                if w.terminals.is_empty() {
                    String::new()
                } else {
                    format!(
                        " · terminals {}",
                        w.terminals
                            .iter()
                            .map(|t| t.name.clone())
                            .collect::<Vec<_>>()
                            .join(" ")
                    )
                }
            ),
            dim(),
        )));
    }
    for p in &w.pending {
        lines.push(Line::from(Span::styled(
            format!("   pending: {p}"),
            Style::default().fg(Color::Yellow),
        )));
    }
    lines
}

/// Header counts for the Tasks tab.
pub fn header(app: &App) -> String {
    let ts = scoped(app);
    let count = |s: TaskState| ts.iter().filter(|t| t.state == s).count();
    format!(
        "{} tasks · {} need you · {} failed · {} ready · {} parked",
        ts.len(),
        count(TaskState::NeedsYou),
        count(TaskState::Failed),
        count(TaskState::Ready),
        count(TaskState::Parked)
    )
}
