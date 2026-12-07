//! How you like to see each view: grouping, sort order, status filter, folded sections, and
//! the order and pins of projects. Saved once in `<data dir>/views.json` and shared by every
//! frontend (the TUI and the desktop app read and write the same file), so a project pinned
//! in one shows pinned in the other.
//!
//! A missing file gives the defaults, which match the TUI before this file existed: group by
//! project, sort by status, projects in config order.

use anyhow::{Context, Result};
use serde::de::{DeserializeOwned, Deserializer};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Read one field; a value this build does not know (a newer frontend wrote it) becomes the
/// field's default instead of failing the whole file.
fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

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
    #[serde(deserialize_with = "lenient")]
    pub group: Group,
    #[serde(deserialize_with = "lenient")]
    pub sort: Sort,
    #[serde(deserialize_with = "lenient")]
    pub status: Option<StatusFilter>,
    /// Section labels that are folded (a project name, a status label, a machine name).
    #[serde(deserialize_with = "lenient")]
    pub collapsed: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Projects {
    /// Project names in the order you put them; projects not listed follow in config order.
    #[serde(deserialize_with = "lenient")]
    pub order: Vec<String>,
    /// Pinned projects come first.
    #[serde(deserialize_with = "lenient")]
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
    /// The Tasks view (0.4). Starts as a copy of `worktrees`, the view it replaces.
    #[serde(deserialize_with = "lenient")]
    pub tasks: ViewPrefs,
    #[serde(deserialize_with = "lenient")]
    pub agents: ViewPrefs,
    #[serde(deserialize_with = "lenient")]
    pub worktrees: ViewPrefs,
    #[serde(deserialize_with = "lenient")]
    pub reviews: ViewPrefs,
    #[serde(deserialize_with = "lenient")]
    pub machines: ViewPrefs,
    #[serde(deserialize_with = "lenient")]
    pub projects: Projects,
}

impl Views {
    pub fn view(&self, name: &str) -> Option<&ViewPrefs> {
        match name {
            "tasks" => Some(&self.tasks),
            "agents" => Some(&self.agents),
            "worktrees" => Some(&self.worktrees),
            "reviews" => Some(&self.reviews),
            "machines" => Some(&self.machines),
            _ => None,
        }
    }
    pub fn view_mut(&mut self, name: &str) -> Option<&mut ViewPrefs> {
        match name {
            "tasks" => Some(&mut self.tasks),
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
        Ok(b) => match serde_json::from_slice::<Views>(&b) {
            Ok(mut v) => {
                // Before 0.4 the Tasks view was the Worktrees view: keep its settings.
                let has_tasks = serde_json::from_slice::<serde_json::Value>(&b)
                    .ok()
                    .is_some_and(|j| j.get("tasks").is_some());
                if !has_tasks {
                    v.tasks = v.worktrees.clone();
                }
                (v, None)
            }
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

/// Change the saved views: re-read the file, apply `f`, write it back, return the result. Only
/// what `f` changes is written, so a frontend never writes back its stale copy of another
/// frontend's changes (the TUI and the app share the file). A file that exists but is not
/// valid JSON is left alone and reported: the user's settings are never replaced by defaults.
pub fn update(f: impl FnOnce(&mut Views)) -> Result<Views> {
    update_at(&path(), f)
}

pub fn update_at(p: &Path, f: impl FnOnce(&mut Views)) -> Result<Views> {
    let mut v: Views = match std::fs::read(p) {
        Ok(b) => serde_json::from_slice(&b).with_context(|| {
            format!(
                "{} is not valid JSON; fix or delete it (not saving over it)",
                p.display()
            )
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Views::default(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", p.display())),
    };
    f(&mut v);
    save_to(p, &v)?;
    Ok(v)
}

/// When the file last changed (`None`: no file), to notice another frontend's writes.
pub fn modified() -> Option<std::time::SystemTime> {
    std::fs::metadata(path()).and_then(|m| m.modified()).ok()
}

/// Write atomically (a temp file, then rename), so two frontends saving at once never leave
/// a half-written file. Prefer [`update`], which writes only a change.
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
    fn tasks_view_starts_from_the_worktrees_view() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("views.json");
        std::fs::write(&f, r#"{"worktrees":{"group":"status"}}"#).unwrap();
        let (v, err) = load_from(&f);
        assert!(err.is_none());
        assert_eq!(v.tasks.group, Group::Status);
        std::fs::write(
            &f,
            r#"{"worktrees":{"group":"status"},"tasks":{"group":"none"}}"#,
        )
        .unwrap();
        assert_eq!(load_from(&f).0.tasks.group, Group::None);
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
        // Unknown and missing fields are tolerated (another frontend's newer file), and so is
        // an unknown value: only that field falls back.
        std::fs::write(
            path(),
            r#"{"agents":{"sort":"name","group":"team","x":1},"y":2,"projects":{"pinned":["p"]}}"#,
        )
        .unwrap();
        let v = load().0;
        assert_eq!(v.agents.sort, Sort::Name);
        assert_eq!(v.agents.group, Group::Project);
        assert_eq!(v.projects.pinned, vec!["p".to_string()]);
    }

    #[test]
    fn update_changes_only_what_it_changes() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("views.json");
        // The app pins a project...
        update_at(&p, |v| {
            v.projects.toggle_pin("monid");
        })
        .unwrap();
        // ...then the TUI, which loaded before the pin, changes its sort.
        let after = update_at(&p, |v| v.agents.sort = Sort::Created).unwrap();
        assert_eq!(after.projects.pinned, vec!["monid".to_string()]);
        assert_eq!(load_from(&p).0, after);
        // A broken file is reported and left exactly as it was.
        std::fs::write(&p, "{").unwrap();
        let e = update_at(&p, |v| v.agents.sort = Sort::Name).unwrap_err();
        assert!(format!("{e:#}").contains("not valid JSON"));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{");
    }
}
