//! Worktrees tab: [project section] → worktree, plus "outside projects" (agents in no
//! project's worktree).

use super::{
    bucket_agent, bucket_overall, created_at, in_machine_scope, machine_cell, machine_of,
    overall_cell, render_table, review_cell, sections, state_cell, state_spans, tree_label,
    where_cell, Item, Node, NodeData, RowKey, Section, Tab, TreeNode,
};
use crate::tui::app::App;
use crate::tui::util::{self, dim, trunc};
use fleet_core::model::{Overall, WorktreeView};
use fleet_core::views::Sort;
use ratatui::prelude::*;
use ratatui::widgets::{Cell, Row};

/// Worktrees of the scoped project(s), sorted.
pub fn scoped(app: &App) -> Vec<&WorktreeView> {
    let mut v: Vec<&WorktreeView> = app
        .fleet
        .worktrees
        .iter()
        .filter(|w| in_machine_scope(app, w.worktree.machine.as_deref()))
        .filter(|w| {
            app.tabs
                .project
                .as_deref()
                .map(|p| w.worktree.repo == p)
                .unwrap_or(true)
        })
        .collect();
    let last = |w: &WorktreeView| w.agents.iter().filter_map(|x| x.last_activity).max();
    match app.prefs(Tab::Worktrees).sort {
        Sort::Status => v.sort_by(|a, b| {
            a.overall
                .cmp(&b.overall)
                .then(last(b).cmp(&last(a)))
                .then(a.worktree.name.cmp(&b.worktree.name))
        }),
        Sort::Updated => v.sort_by_key(|w| std::cmp::Reverse(last(w))),
        Sort::Created => v.sort_by_key(|w| -created_at(app, Some(w.worktree.path.as_path()))),
        Sort::Name => v.sort_by(|a, b| a.worktree.name.cmp(&b.worktree.name)),
    }
    v
}

fn worktree_node(v: &WorktreeView) -> TreeNode {
    TreeNode::leaf(
        RowKey::Dir(v.worktree.path.clone()),
        NodeData::Worktree(v.clone()),
    )
}

fn section_summary(wts: &[&WorktreeView]) -> String {
    let needs = wts
        .iter()
        .filter(|w| w.overall == Overall::NeedsYou)
        .count();
    let agents: usize = wts.iter().map(|w| w.agents.len()).sum();
    format!(
        "{} worktrees · {} agents · {} need you",
        wts.len(),
        agents,
        needs
    )
}

pub fn build(app: &App) -> Vec<TreeNode> {
    let mut items: Vec<Item> = scoped(app)
        .into_iter()
        .map(|v| Item {
            project: Some(v.worktree.repo.clone()),
            status: bucket_overall(v.overall),
            machine: machine_of(app, v.worktree.machine.as_deref()).1,
            node: worktree_node(v),
        })
        .collect();
    // Agents outside every project (no project scope): listed as agents.
    if app.tabs.project.is_none() {
        for r in app.fleet.overview.iter().filter(|r| r.worktree.is_none()) {
            for a in r
                .agents
                .iter()
                .filter(|a| in_machine_scope(app, a.machine.as_deref()))
            {
                let pane = a
                    .pane_target
                    .as_ref()
                    .and_then(|t| r.panes.iter().find(|p| p.target() == *t))
                    .cloned();
                items.push(Item {
                    project: None,
                    status: bucket_agent(a.activity, r.overall),
                    machine: machine_of(app, a.machine.as_deref()).1,
                    node: TreeNode::leaf(
                        RowKey::Agent(a.pid),
                        NodeData::Agent {
                            agent: a.clone(),
                            worktree: None,
                            review: None,
                            pane,
                            project: None,
                        },
                    ),
                });
            }
        }
    }
    sections(app, Tab::Worktrees, items, &|_| true, &|sec, nodes| {
        let wts: Vec<&WorktreeView> = nodes
            .iter()
            .filter_map(|n| match &n.data {
                NodeData::Worktree(v) => Some(v),
                _ => None,
            })
            .collect();
        match sec {
            Section::Outside => format!(
                "{} agents in directories of no configured project",
                nodes.len()
            ),
            _ if wts.is_empty() && !nodes.is_empty() => format!("{} agents", nodes.len()),
            _ => section_summary(&wts),
        }
    })
}

pub fn draw(f: &mut Frame, area: Rect, app: &mut App, nodes: &[Node], selected: usize) {
    let show_paths = app.tabs.show_paths;
    let home = fleet_core::config::home().to_string_lossy().into_owned();
    let name_w = if show_paths { 48 } else { 28 };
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
            NodeData::Worktree(v) => {
                let w = &v.worktree;
                let name = if show_paths {
                    w.path.to_string_lossy().replace(&home, "~")
                } else {
                    w.name.clone()
                };
                let agents = match v.agents.first() {
                    Some(a) => {
                        let mut c = vec![Span::styled(
                            format!("{:<5} ", a.mode.as_deref().unwrap_or("?")),
                            dim(),
                        )];
                        c.extend(state_spans(app, a));
                        if v.agents.len() > 1 {
                            c.push(Span::styled(format!(" +{}", v.agents.len() - 1), dim()));
                        }
                        Cell::from(Line::from(c))
                    }
                    None => Cell::from(Span::styled("—", dim())),
                };
                Row::new(vec![
                    Cell::from(tree_label(n, &trunc(&name, name_w))),
                    Cell::from(Span::raw(trunc(
                        w.branch.as_deref().unwrap_or("(detached)"),
                        30,
                    ))),
                    Cell::from(Span::styled(w.sync_glyph(), dim())),
                    Cell::from(if w.dirty {
                        Span::styled("modified", Style::default().fg(Color::Yellow))
                    } else {
                        Span::styled("clean", dim())
                    }),
                    overall_cell(v.overall, &v.gc),
                    review_cell(v.review.as_ref()),
                    agents,
                    machine_cell(app, w.machine.as_deref()),
                ])
            }
            NodeData::Agent { agent, pane, .. } => Row::new(vec![
                Cell::from(tree_label(
                    n,
                    &trunc(agent.title.as_deref().unwrap_or("(no title)"), name_w),
                )),
                Cell::from(""),
                Cell::from(""),
                Cell::from(Span::styled(
                    format!("{} ago", util::ago(agent.last_activity)),
                    dim(),
                )),
                state_cell(app, agent),
                Cell::from(""),
                Cell::from(Span::styled(
                    agent.mode.as_deref().unwrap_or("?").to_string(),
                    dim(),
                )),
                where_cell(
                    app,
                    agent.machine.as_deref(),
                    agent.pane_target.as_deref(),
                    pane.as_ref().map(|p| p.attached).unwrap_or(false),
                ),
            ]),
            _ => Row::new(vec![Cell::from("")]),
        })
        .collect();
    render_table(
        f,
        area,
        vec![
            if show_paths { "PATH" } else { "WORKTREE" },
            "BRANCH",
            "SYNC",
            "CHANGES",
            "STATE",
            "REVIEW",
            "AGENTS",
            "MACHINE",
        ],
        vec![
            Constraint::Length(name_w as u16 + 4),
            Constraint::Length(30),
            Constraint::Length(9),
            Constraint::Length(9),
            Constraint::Length(16),
            Constraint::Min(22),
            Constraint::Length(20),
            Constraint::Length(30),
        ],
        rows,
        selected,
    );
}
