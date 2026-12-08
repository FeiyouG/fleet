//! Filtering a list by query parameters (spec: server, "Filtered lists"): `project`, `status`,
//! `machine`, `task`, `q`. A pure function of the lists and the query, so the server can serve
//! any client any slice without remembering anything about it, and a filtered response is
//! cacheable by its own ETag.

use crate::lists::{self, Lists};
use crate::model::Overall;
use crate::views::StatusFilter;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The filters a list route accepts. Each applies where it means something for that list's
/// rows; an absent one keeps every row.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct ListQuery {
    /// Rows of this project; `-` for rows outside every configured project.
    pub project: Option<String>,
    /// `needs_you`, `working`, `idle`, `ready`, `failed` or `merged`.
    pub status: Option<String>,
    /// A machine name (`laptop`, `box-1`) or `provider:<name>` (`provider:instabox`).
    pub machine: Option<String>,
    /// Rows of this task (old names work too).
    pub task: Option<String>,
    /// Case-insensitive text in the row's name, title or branch.
    pub q: Option<String>,
}

impl ListQuery {
    pub fn is_empty(&self) -> bool {
        self == &ListQuery::default()
    }

    /// Check the values; the error names what is allowed.
    pub fn status_filter(&self) -> Result<Option<StatusFilter>, String> {
        match self.status.as_deref() {
            None | Some("") => Ok(None),
            Some(s) => StatusFilter::parse(s).map(Some).ok_or_else(|| {
                format!(
                    "status `{s}` is not one of needs_you, working, idle, ready, failed, merged"
                )
            }),
        }
    }
}

/// Facts a filter needs that the rows do not carry: which project a review source belongs to.
#[derive(Debug, Clone, Default)]
pub struct Context {
    /// Review source (`github:o/r`) → project name.
    pub review_projects: HashMap<String, String>,
}

impl Context {
    pub fn of(cfg: &crate::config::Config) -> Self {
        Self {
            review_projects: cfg
                .projects
                .iter()
                .filter_map(|p| p.reviews.clone().map(|r| (r, p.name.clone())))
                .collect(),
        }
    }
}

struct Ix<'a> {
    local: String,
    /// machine name → provider.
    providers: HashMap<String, String>,
    tasks_by_key: HashMap<&'a str, &'a lists::TaskItem>,
    tasks_by_name: HashMap<&'a str, &'a lists::TaskItem>,
    ws_by_key: HashMap<&'a str, &'a lists::WorkspaceItem>,
    wt_by_key: HashMap<&'a str, &'a lists::WorktreeItem>,
}

impl<'a> Ix<'a> {
    fn new(l: &'a Lists) -> Self {
        let local = l
            .machines
            .iter()
            .find(|m| m.machine.provider == "local")
            .map(|m| m.machine.name.clone())
            .unwrap_or_else(|| "laptop".into());
        let mut tasks_by_name = HashMap::new();
        for t in &l.tasks {
            tasks_by_name.insert(t.task.name.as_str(), t);
            for o in &t.task.old_names {
                tasks_by_name.entry(o.as_str()).or_insert(t);
            }
        }
        Self {
            providers: l
                .machines
                .iter()
                .map(|m| (m.machine.name.clone(), m.machine.provider.clone()))
                .collect(),
            tasks_by_key: l.tasks.iter().map(|t| (t.key.as_str(), t)).collect(),
            tasks_by_name,
            ws_by_key: l.workspaces.iter().map(|w| (w.key.as_str(), w)).collect(),
            wt_by_key: l.worktrees.iter().map(|w| (w.key.as_str(), w)).collect(),
            local,
        }
    }

    /// A row's machine name (`None` in a row = this computer).
    fn machine_name(&self, m: Option<&str>) -> String {
        m.map(str::to_string).unwrap_or_else(|| self.local.clone())
    }

    fn machine_ok(&self, want: &str, m: Option<&str>) -> bool {
        let name = self.machine_name(m);
        match want.strip_prefix("provider:") {
            Some(p) => {
                let provider = if m.is_none() {
                    "local"
                } else {
                    self.providers.get(&name).map(String::as_str).unwrap_or("?")
                };
                provider == p
            }
            None => name == want,
        }
    }

    fn task_named(&self, n: &str) -> Option<&'a lists::TaskItem> {
        self.tasks_by_name.get(n).copied()
    }

    /// The task an agent row belongs to.
    fn task_of_agent(&self, a: &crate::model::AgentRow) -> Option<&'a lists::TaskItem> {
        a.address
            .as_deref()
            .and_then(|ad| ad.split('/').next())
            .and_then(|n| self.task_named(n))
    }
}

fn project_ok(want: &str, project: Option<&str>) -> bool {
    match want {
        "-" => project.is_none(),
        p => project == Some(p),
    }
}

fn text_ok(q: &str, fields: &[Option<&str>]) -> bool {
    let q = q.to_lowercase();
    fields
        .iter()
        .flatten()
        .any(|f| f.to_lowercase().contains(&q))
}

/// Does the task (or any of its names) match `want`?
fn task_ok(want: &str, t: Option<&lists::TaskItem>) -> bool {
    t.is_some_and(|t| t.task.name == want || t.task.old_names.iter().any(|o| o == want))
}

/// The JSON body of list `name` with only the rows `q` keeps, or an error message for a bad
/// value (answered `400`). Lists without filterable rows (`meta`, `projects`) come back whole.
pub fn body(l: &Lists, name: &str, q: &ListQuery, cx: &Context) -> Result<Vec<u8>, String> {
    let status = q.status_filter()?;
    let ix = Ix::new(l);
    let mut out = Lists {
        meta: l.meta.clone(),
        projects: l.projects.clone(),
        ..Default::default()
    };
    let p = q.project.as_deref().filter(|s| !s.is_empty());
    let m = q.machine.as_deref().filter(|s| !s.is_empty());
    let t = q.task.as_deref().filter(|s| !s.is_empty());
    let text = q.q.as_deref().filter(|s| !s.is_empty());
    match name {
        "tasks" => {
            out.tasks = l
                .tasks
                .iter()
                .filter(|x| {
                    let tv = &x.task;
                    p.is_none_or(|p| project_ok(p, tv.project.as_deref()))
                        && status.is_none_or(|s| StatusFilter::of_overall(tv.state.overall()) == s)
                        && m.is_none_or(|m| {
                            tv.workspaces.iter().any(|w| {
                                ix.machine_ok(m, w.remote.then_some(w.machine_name.as_str()))
                            })
                        })
                        && t.is_none_or(|t| task_ok(t, Some(x)))
                        && text.is_none_or(|q| {
                            text_ok(
                                q,
                                &[
                                    Some(tv.name.as_str()),
                                    tv.title.as_deref(),
                                    tv.branch.as_deref(),
                                ],
                            )
                        })
                })
                .cloned()
                .collect();
        }
        "workspaces" => {
            out.workspaces =
                l.workspaces
                    .iter()
                    .filter(|w| {
                        let task = ix.tasks_by_key.get(w.task_key.as_str()).copied();
                        let wv = &w.workspace;
                        p.is_none_or(|p| {
                            project_ok(p, task.and_then(|t| t.task.project.as_deref()))
                        }) && status.is_none_or(|s| {
                            task.is_some_and(|t| {
                                StatusFilter::of_overall(t.task.state.overall()) == s
                            })
                        }) && m.is_none_or(|m| {
                            ix.machine_ok(m, wv.remote.then_some(wv.machine_name.as_str()))
                        }) && t.is_none_or(|t| task_ok(t, task))
                            && text.is_none_or(|q| {
                                text_ok(q, &[Some(wv.name.as_str()), Some(wv.address.as_str())])
                            })
                    })
                    .cloned()
                    .collect();
        }
        "terminals" => {
            out.terminals = l
                .terminals
                .iter()
                .filter(|x| {
                    let ws = ix.ws_by_key.get(x.workspace_key.as_str()).copied();
                    let task = ws.and_then(|w| ix.tasks_by_key.get(w.task_key.as_str()).copied());
                    p.is_none_or(|p| project_ok(p, task.and_then(|t| t.task.project.as_deref())))
                        && m.is_none_or(|m| {
                            ws.is_some_and(|w| {
                                ix.machine_ok(
                                    m,
                                    w.workspace
                                        .remote
                                        .then_some(w.workspace.machine_name.as_str()),
                                )
                            })
                        })
                        && t.is_none_or(|t| task_ok(t, task))
                        && text.is_none_or(|q| text_ok(q, &[Some(x.terminal.address.as_str())]))
                })
                .cloned()
                .collect();
        }
        "agents" => {
            out.agents = l
                .agents
                .iter()
                .filter(|x| {
                    let a = &x.agent;
                    let wt = x
                        .worktree_key
                        .as_deref()
                        .and_then(|k| ix.wt_by_key.get(k).copied());
                    let task = ix.task_of_agent(a);
                    let project = task
                        .and_then(|t| t.task.project.as_deref())
                        .or(wt.map(|w| w.worktree.repo.as_str()));
                    let overall = wt.map(|w| w.overall).unwrap_or(Overall::Idle);
                    p.is_none_or(|p| project_ok(p, project))
                        && status.is_none_or(|s| StatusFilter::of_agent(a.activity, overall) == s)
                        && m.is_none_or(|m| ix.machine_ok(m, a.machine.as_deref()))
                        && t.is_none_or(|t| task_ok(t, task))
                        && text
                            .is_none_or(|q| text_ok(q, &[a.title.as_deref(), a.address.as_deref()]))
                })
                .cloned()
                .collect();
        }
        "worktrees" => {
            out.worktrees = l
                .worktrees
                .iter()
                .filter(|x| {
                    let w = &x.worktree;
                    p.is_none_or(|p| project_ok(p, Some(w.repo.as_str())))
                        && status.is_none_or(|s| StatusFilter::of_overall(x.overall) == s)
                        && m.is_none_or(|m| ix.machine_ok(m, w.machine.as_deref()))
                        && t.is_none_or(|t| {
                            l.tasks.iter().any(|tk| {
                                task_ok(t, Some(tk))
                                    && tk.task.workspaces.iter().any(|ws| ws.path == w.path)
                            })
                        })
                        && text.is_none_or(|q| {
                            text_ok(q, &[Some(w.name.as_str()), w.branch.as_deref()])
                        })
                })
                .cloned()
                .collect();
        }
        "reviews" => {
            out.reviews = l
                .reviews
                .iter()
                .filter(|x| {
                    let r = &x.review;
                    let project = cx.review_projects.get(&r.source).map(String::as_str);
                    let overall = x
                        .worktree_keys
                        .first()
                        .and_then(|k| ix.wt_by_key.get(k.as_str()))
                        .map(|w| StatusFilter::of_overall(w.overall));
                    p.is_none_or(|p| project_ok(p, project))
                        && status.is_none_or(|s| {
                            overall.unwrap_or_else(|| StatusFilter::of_review(r.status)) == s
                        })
                        && m.is_none_or(|m| {
                            x.worktree_keys.iter().any(|k| {
                                ix.wt_by_key.get(k.as_str()).is_some_and(|w| {
                                    ix.machine_ok(m, w.worktree.machine.as_deref())
                                })
                            })
                        })
                        && t.is_none_or(|t| {
                            ix.task_named(t).is_some_and(|tk| {
                                tk.task
                                    .review
                                    .as_ref()
                                    .is_some_and(|rv| rv.source == r.source && rv.id == r.id)
                            })
                        })
                        && text.is_none_or(|q| {
                            text_ok(
                                q,
                                &[
                                    Some(r.title.as_str()),
                                    Some(r.display_id.as_str()),
                                    Some(r.source_branch.as_str()),
                                ],
                            )
                        })
                })
                .cloned()
                .collect();
        }
        "machines" => {
            out.machines = l
                .machines
                .iter()
                .filter(|x| {
                    let mr = &x.machine;
                    let local = mr.provider == "local";
                    m.is_none_or(|m| ix.machine_ok(m, (!local).then_some(mr.name.as_str())))
                        && t.is_none_or(|t| {
                            x.tasks.iter().any(|n| n == t)
                                || ix
                                    .task_named(t)
                                    .is_some_and(|tk| x.tasks.contains(&tk.task.name))
                        })
                        && text.is_none_or(|q| text_ok(q, &[Some(mr.name.as_str())]))
                })
                .cloned()
                .collect();
        }
        "panes" => {
            out.panes = l
                .panes
                .iter()
                .filter(|x| {
                    let wt = x
                        .worktree_key
                        .as_deref()
                        .and_then(|k| ix.wt_by_key.get(k).copied());
                    p.is_none_or(|p| project_ok(p, wt.map(|w| w.worktree.repo.as_str())))
                        && m.is_none_or(|m| ix.machine_ok(m, x.pane.machine.as_deref()))
                        && text.is_none_or(|q| text_ok(q, &[Some(x.pane.session.as_str())]))
                })
                .cloned()
                .collect();
        }
        "meta" | "projects" => return Ok(l.body(name).unwrap_or_default()),
        _ => return Err(format!("no list `{name}`")),
    }
    Ok(out.body(name).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Fleet, TaskState, TaskView};

    fn task(name: &str, project: &str, state: TaskState) -> TaskView {
        TaskView {
            id: format!("t_{name}"),
            name: name.into(),
            old_names: vec![format!("wip-{name}")],
            project: Some(project.into()),
            kind: "start".into(),
            branch: Some(format!("fix/{name}")),
            base: None,
            title: Some(format!("Title of {name}")),
            prompt: None,
            context: None,
            preset: None,
            machine: None,
            review: None,
            state,
            untracked: false,
            created_at: None,
            last_activity: None,
            workspaces: vec![],
        }
    }

    fn names(body: &[u8]) -> Vec<String> {
        let v: serde_json::Value = serde_json::from_slice(body).unwrap();
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["name"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn filters_tasks_and_never_remembers() {
        let f = Fleet {
            task_views: vec![
                task("a", "fleet", TaskState::Working),
                task("b", "fleet", TaskState::NeedsYou),
                task("c", "monid", TaskState::Working),
            ],
            ..Default::default()
        };
        let l = lists::split(&f);
        let cx = Context::default();
        let q = |s: &str| -> ListQuery { serde_urlencoded::from_str(s).unwrap() };
        assert_eq!(
            names(&body(&l, "tasks", &q(""), &cx).unwrap()),
            ["a", "b", "c"]
        );
        assert_eq!(
            names(&body(&l, "tasks", &q("project=fleet"), &cx).unwrap()),
            ["a", "b"]
        );
        assert_eq!(
            names(&body(&l, "tasks", &q("status=working"), &cx).unwrap()),
            ["a", "c"]
        );
        assert_eq!(
            names(&body(&l, "tasks", &q("project=fleet&status=needs_you"), &cx).unwrap()),
            ["b"]
        );
        // Old names and text.
        assert_eq!(
            names(&body(&l, "tasks", &q("task=wip-c"), &cx).unwrap()),
            ["c"]
        );
        assert_eq!(
            names(&body(&l, "tasks", &q("q=TITLE%20OF%20B"), &cx).unwrap()),
            ["b"]
        );
        assert!(names(&body(&l, "tasks", &q("project=-"), &cx).unwrap()).is_empty());
        // Unfiltered again: the earlier requests changed nothing.
        assert_eq!(
            names(&body(&l, "tasks", &q(""), &cx).unwrap()),
            ["a", "b", "c"]
        );
        let e = body(&l, "tasks", &q("status=busy"), &cx).unwrap_err();
        assert!(e.contains("needs_you"), "{e}");
    }
}
