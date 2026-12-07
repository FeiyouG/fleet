//! How you like to see each view: grouping, sort order, status filter, folded sections, and
//! the order and pins of projects. Saved once in `<data dir>/views.json` and shared by every
//! frontend (the TUI and the desktop app read and write the same file), so a project pinned
//! in one shows pinned in the other.
//!
//! A missing file gives the defaults, which match the TUI before this file existed: group by
//! project, sort by status, projects in config order.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Sections of a view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    #[default]
    Project,
    Status,
    Machine,
    None,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::Project, Group::Status, Group::Machine, Group::None];
    pub fn next(self) -> Group {
        let i = Self::ALL.iter().position(|g| *g == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn label(self) -> &'static str {
        match self {
            Group::Project => "project",
            Group::Status => "status",
            Group::Machine => "machine",
            Group::None => "none",
        }
    }
}

/// Row order inside a section.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// Needs-you first, then the most recently active.
    #[default]
    Status,
    /// Most recently active (agents, worktrees) or updated (reviews) first.
    Updated,
    /// Newest first: when fleet created the task (reviews: the newest review).
    Created,
    Name,
}

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Status, Sort::Updated, Sort::Created, Sort::Name];
    pub fn next(self) -> Sort {
        let i = Self::ALL.iter().position(|g| *g == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn label(self) -> &'static str {
        match self {
            Sort::Status => "status",
            Sort::Updated => "updated",
            Sort::Created => "created",
            Sort::Name => "name",
        }
    }
}

/// The status a view can be filtered to. Rows map onto these from their own state (an
/// agent's activity, a worktree's overall status, a review's status).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusFilter {
    NeedsYou,
    Working,
    Idle,
    Ready,
    Failed,
    Merged,
}

impl StatusFilter {
    pub const ALL: [StatusFilter; 6] = [
        StatusFilter::NeedsYou,
        StatusFilter::Working,
        StatusFilter::Idle,
        StatusFilter::Ready,
        StatusFilter::Failed,
        StatusFilter::Merged,
    ];
    /// `None` → needs you → … → merged → `None`.
    pub fn cycle(cur: Option<StatusFilter>) -> Option<StatusFilter> {
        match cur {
            None => Some(Self::ALL[0]),
            Some(s) => {
                let i = Self::ALL.iter().position(|x| *x == s).unwrap_or(0);
                Self::ALL.get(i + 1).copied()
            }
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            StatusFilter::NeedsYou => "needs you",
            StatusFilter::Working => "working",
            StatusFilter::Idle => "idle",
            StatusFilter::Ready => "ready",
            StatusFilter::Failed => "failed",
            StatusFilter::Merged => "merged",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewPrefs {
    pub group: Group,
    pub sort: Sort,
    pub status: Option<StatusFilter>,
    /// Section labels that are folded (a project name, a status label, a machine name).
    pub collapsed: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Projects {
    /// Project names in the order you put them; projects not listed follow in config order.
    pub order: Vec<String>,
    /// Pinned projects come first.
    pub pinned: Vec<String>,
}

impl Projects {
    /// `names` (config order) in display order: pinned first, then `order`, then the rest.
    pub fn arrange(&self, names: &[String]) -> Vec<String> {
        let rank = |n: &String| {
            let pinned = !self.pinned.contains(n);
            let pos = self.order.iter().position(|o| o == n).unwrap_or(usize::MAX);
            let cfg = names.iter().position(|o| o == n).unwrap_or(usize::MAX);
            (pinned, pos, cfg)
        };
        let mut v = names.to_vec();
        v.sort_by_key(rank);
        v
    }

    pub fn toggle_pin(&mut self, name: &str) -> bool {
        if let Some(i) = self.pinned.iter().position(|p| p == name) {
            self.pinned.remove(i);
            false
        } else {
            self.pinned.push(name.to_string());
            true
        }
    }

    /// Move `name` one place up (`delta` -1) or down (+1) in the displayed order of `names`.
    pub fn shift(&mut self, names: &[String], name: &str, delta: i32) {
        let mut cur = self.arrange(names);
        let Some(i) = cur.iter().position(|n| n == name) else {
            return;
        };
        let j = i as i32 + delta;
        if j < 0 || j as usize >= cur.len() {
            return;
        }
        cur.swap(i, j as usize);
        // Keep a pin with its project: a pinned one moved below an unpinned one stays pinned
        // and `arrange` puts it back on top, which is what a pin means.
        self.order = cur;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Views {
    pub agents: ViewPrefs,
    pub worktrees: ViewPrefs,
    pub reviews: ViewPrefs,
    pub machines: ViewPrefs,
    pub projects: Projects,
}

impl Views {
    pub fn view(&self, name: &str) -> Option<&ViewPrefs> {
        match name {
            "agents" => Some(&self.agents),
            "worktrees" => Some(&self.worktrees),
            "reviews" => Some(&self.reviews),
            "machines" => Some(&self.machines),
            _ => None,
        }
    }
    pub fn view_mut(&mut self, name: &str) -> Option<&mut ViewPrefs> {
        match name {
            "agents" => Some(&mut self.agents),
            "worktrees" => Some(&mut self.worktrees),
            "reviews" => Some(&mut self.reviews),
            "machines" => Some(&mut self.machines),
            _ => None,
        }
    }
}

pub fn path() -> PathBuf {
    crate::config::data_dir().join("views.json")
}

/// The saved views, or the defaults with a reason when the file is missing or unreadable.
pub fn load() -> (Views, Option<String>) {
    load_from(&path())
}

pub fn load_from(p: &std::path::Path) -> (Views, Option<String>) {
    match std::fs::read(p) {
        Ok(b) => match serde_json::from_slice(&b) {
            Ok(v) => (v, None),
            Err(e) => (
                Views::default(),
                Some(format!("{} is not valid, using defaults: {e}", p.display())),
            ),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Views::default(), None),
        Err(e) => (
            Views::default(),
            Some(format!("reading {}: {e}", p.display())),
        ),
    }
}

/// Write atomically (a temp file, then rename), so two frontends saving at once never leave
/// a half-written file. The last write wins.
pub fn save(v: &Views) -> Result<()> {
    save_to(&path(), v)
}

pub fn save_to(p: &std::path::Path, v: &Views) -> Result<()> {
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    let tmp = p.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec_pretty(v)?)
        .with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, p).with_context(|| format!("rename to {}", p.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        vec!["a".into(), "b".into(), "c".into()]
    }

    #[test]
    fn arrange_pins_then_order_then_config() {
        let mut p = Projects::default();
        assert_eq!(p.arrange(&names()), names());
        p.toggle_pin("c");
        assert_eq!(p.arrange(&names()), vec!["c", "a", "b"]);
        p.shift(&names(), "b", -1);
        assert_eq!(p.arrange(&names()), vec!["c", "b", "a"]);
        // A project missing from config is ignored; a new one goes last.
        p.order.push("gone".into());
        let more = vec!["a".into(), "b".into(), "c".into(), "d".into()];
        assert_eq!(p.arrange(&more), vec!["c", "b", "a", "d"]);
        assert!(!p.toggle_pin("c"));
    }

    #[test]
    fn cycles() {
        assert_eq!(Group::None.next(), Group::Project);
        assert_eq!(Sort::Name.next(), Sort::Status);
        assert_eq!(StatusFilter::cycle(None), Some(StatusFilter::NeedsYou));
        assert_eq!(StatusFilter::cycle(Some(StatusFilter::Merged)), None);
    }

    #[test]
    fn save_load_and_defaults() {
        let d = tempfile::tempdir().unwrap();
        let path = || d.path().join("views.json");
        let load = || load_from(&path());
        let save = |v: &Views| save_to(&path(), v);
        assert_eq!(load(), (Views::default(), None));
        let mut v = Views::default();
        v.worktrees.group = Group::Status;
        v.worktrees.sort = Sort::Created;
        v.projects.pinned.push("fleet".into());
        save(&v).unwrap();
        assert_eq!(load().0, v);
        std::fs::write(path(), "{").unwrap();
        let (got, why) = load();
        assert_eq!(got, Views::default());
        assert!(why.unwrap().contains("not valid"));
        // Unknown and missing fields are tolerated (another frontend's newer file).
        std::fs::write(path(), r#"{"agents":{"sort":"name","x":1},"y":2}"#).unwrap();
        assert_eq!(load().0.agents.sort, Sort::Name);
    }
}
