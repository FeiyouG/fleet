//! Addresses (spec: tasks, "Addresses"): `task`, `task/workspace`, `task/workspace/terminal`,
//! the same in every client. A workspace address is also its agent's.

use crate::registry::{Registry, TaskRec, TerminalRec, WorkspaceRec};
use anyhow::{bail, Result};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub task: String,
    pub workspace: Option<String>,
    pub terminal: Option<String>,
}

impl Address {
    pub fn parse(s: &str) -> Result<Self> {
        let s = s.trim().trim_matches('/');
        if s.is_empty() {
            bail!("empty address");
        }
        let mut it = s.split('/');
        let task = it.next().unwrap().to_string();
        let workspace = it.next().map(str::to_string);
        let terminal = it.next().map(str::to_string);
        if it.next().is_some() {
            bail!("`{s}` has too many parts: an address is task[/workspace[/terminal]]");
        }
        Ok(Self {
            task,
            workspace,
            terminal,
        })
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.task)?;
        if let Some(w) = &self.workspace {
            write!(f, "/{w}")?;
        }
        if let Some(t) = &self.terminal {
            write!(f, "/{t}")?;
        }
        Ok(())
    }
}

/// What an address names, with every record on the way.
#[derive(Debug, Clone)]
pub enum Target {
    Task(TaskRec),
    Workspace(TaskRec, WorkspaceRec),
    Terminal(TaskRec, WorkspaceRec, TerminalRec),
}

impl Target {
    pub fn task(&self) -> &TaskRec {
        match self {
            Target::Task(t) | Target::Workspace(t, _) | Target::Terminal(t, _, _) => t,
        }
    }
    pub fn workspace(&self) -> Option<&WorkspaceRec> {
        match self {
            Target::Task(_) => None,
            Target::Workspace(_, w) | Target::Terminal(_, w, _) => Some(w),
        }
    }
}

/// How to look a task name up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    /// Exact names only (verbs that change things).
    Exact,
    /// A unique prefix is enough (reads, attach).
    Prefix,
}

/// The task an address starts with: its open name, an old name (with a hint), or a unique
/// prefix when allowed. Unknown or ambiguous names fail and list the candidates.
pub fn resolve_task(reg: &Registry, name: &str, how: Match) -> Result<(TaskRec, Option<String>)> {
    if let Some(t) = reg.task_by_name(name)? {
        return Ok((t, None));
    }
    let open = reg.tasks(true)?;
    if let Some(t) = open.iter().find(|t| t.old_names.iter().any(|o| o == name)) {
        let hint = format!("`{name}` is now called `{}`", t.name);
        return Ok((t.clone(), Some(hint)));
    }
    let starts: Vec<&TaskRec> = open.iter().filter(|t| t.name.starts_with(name)).collect();
    match (how, starts.as_slice()) {
        (Match::Prefix, [one]) => Ok(((*one).clone(), None)),
        (_, []) => bail!("no open task `{name}` (see `fleet ls`)"),
        (_, many) => bail!(
            "`{name}` is not an exact task name; candidates: {}",
            many.iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Resolve a whole address. Returns the target and a hint when an old name was used.
pub fn resolve(reg: &Registry, a: &Address, how: Match) -> Result<(Target, Option<String>)> {
    let (task, hint) = resolve_task(reg, &a.task, how)?;
    let Some(wname) = &a.workspace else {
        return Ok((Target::Task(task), hint));
    };
    let wss = reg.workspaces(&task.id, true)?;
    let Some(ws) = wss.iter().find(|w| &w.name == wname).cloned() else {
        bail!(
            "{} has no workspace `{wname}`; it has: {}",
            task.name,
            names(wss.iter().map(|w| w.name.as_str()))
        );
    };
    let Some(tname) = &a.terminal else {
        return Ok((Target::Workspace(task, ws), hint));
    };
    let terms = reg.terminals(&ws.id)?;
    let Some(term) = terms.iter().find(|t| &t.name == tname).cloned() else {
        bail!(
            "{}/{} has no terminal `{tname}`; it has: {}",
            task.name,
            ws.name,
            names(terms.iter().map(|t| t.name.as_str()))
        );
    };
    Ok((Target::Terminal(task, ws, term), hint))
}

fn names<'a>(it: impl Iterator<Item = &'a str>) -> String {
    let v: Vec<&str> = it.collect();
    if v.is_empty() {
        "none".into()
    } else {
        v.join(", ")
    }
}

/// The one workspace with an agent of `task`, for verbs about one agent given a task
/// address. Several fail and list them; none fails.
pub fn only_agent_workspace(reg: &Registry, task: &TaskRec) -> Result<WorkspaceRec> {
    let wss = reg.workspaces(&task.id, true)?;
    let with: Vec<WorkspaceRec> = wss
        .into_iter()
        .filter(|w| reg.agent_of(&w.id).ok().flatten().is_some())
        .collect();
    match with.as_slice() {
        [one] => Ok(one.clone()),
        [] => bail!(
            "{} has no agent (add one: fleet agent add {})",
            task.name,
            task.name
        ),
        many => bail!(
            "{} has several agents; name one: {}",
            task.name,
            many.iter()
                .map(|w| format!("{}/{}", task.name, w.name))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_print() {
        let a = Address::parse("fix-a/opencode/term-2").unwrap();
        assert_eq!(a.task, "fix-a");
        assert_eq!(a.workspace.as_deref(), Some("opencode"));
        assert_eq!(a.terminal.as_deref(), Some("term-2"));
        assert_eq!(a.to_string(), "fix-a/opencode/term-2");
        assert_eq!(Address::parse("fix-a/").unwrap().to_string(), "fix-a");
        assert!(Address::parse("a/b/c/d").is_err());
        assert!(Address::parse(" ").is_err());
    }

    #[test]
    fn resolve_rules() {
        let dir = std::env::temp_dir().join(format!("fleet-addr-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let mut r = Registry::open_at(&dir.join("t.db")).unwrap();
        let flat = |slug: &str, agent: &str| crate::registry::Task {
            slug: slug.into(),
            repo: "svc".into(),
            path: format!("/w/{slug}+{agent}").into(),
            tmux_session: format!("{slug}+{agent}"),
            agent: agent.into(),
            ..Default::default()
        };
        r.insert(&flat("fix-a", "opencode")).unwrap();
        r.insert(&flat("fix-a", "claude")).unwrap();
        r.insert(&flat("fix-b", "opencode")).unwrap();
        let (t, _) = resolve(&r, &Address::parse("fix-a").unwrap(), Match::Exact).unwrap();
        assert_eq!(t.task().name, "fix-a");
        assert!(resolve(&r, &Address::parse("fix-").unwrap(), Match::Prefix).is_err());
        let e = resolve(&r, &Address::parse("fix-").unwrap(), Match::Exact)
            .unwrap_err()
            .to_string();
        assert!(e.contains("fix-a") && e.contains("fix-b"), "{e}");
        let (t, _) = resolve(&r, &Address::parse("fix-b").unwrap(), Match::Prefix).unwrap();
        assert_eq!(t.task().name, "fix-b");
        let e = only_agent_workspace(&r, t.task()).unwrap();
        assert_eq!(e.name, "opencode");
        let a = r.task_by_name("fix-a").unwrap().unwrap();
        let err = only_agent_workspace(&r, &a).unwrap_err().to_string();
        assert!(
            err.contains("fix-a/opencode") && err.contains("fix-a/claude"),
            "{err}"
        );
        let (t, _) = resolve(
            &r,
            &Address::parse("fix-a/claude/term-1").unwrap(),
            Match::Exact,
        )
        .unwrap();
        assert!(
            matches!(t, Target::Terminal(_, ref w, ref x) if w.name == "claude" && x.name == "term-1")
        );
        assert!(resolve(&r, &Address::parse("fix-a/nope").unwrap(), Match::Exact).is_err());
        // Old names resolve with a hint.
        r.rename_task(&a.id, "fix-limit", None).unwrap();
        let (t, hint) = resolve(&r, &Address::parse("fix-a").unwrap(), Match::Exact).unwrap();
        assert_eq!(t.task().name, "fix-limit");
        assert!(hint.unwrap().contains("fix-limit"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
