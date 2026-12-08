//! How a client shows each view: grouping, sort order, status filter, folded sections, and
//! its scopes (spec: views, "Client-owned view settings"). These belong to the client that
//! shows them: a change in the desktop app never changes the TUI. The TUI remembers its own in
//! `<state dir>/tui.json` ([`ClientState`]); the desktop app in its web storage.
//!
//! The order and pins of projects ([`Projects`]) are fleet state: they live in the registry
//! (`Registry::project_order`) and are served as the `projects` list.
//!
//! `<data dir>/views.json` is where all of this was shared before 0.5. It is only read now: to
//! seed a client that has no store yet, and once to import the project order.
//!
//! Missing settings give the defaults: group by project, sort by status, projects in config
//! order.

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
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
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
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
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
    /// The wire name (`needs_you`, …), as in query strings.
    pub fn parse(s: &str) -> Option<StatusFilter> {
        serde_json::from_value(serde_json::Value::String(s.to_string())).ok()
    }

    /// A worktree's or task's overall status.
    pub fn of_overall(o: crate::model::Overall) -> StatusFilter {
        use crate::model::Overall;
        match o {
            Overall::NeedsYou => StatusFilter::NeedsYou,
            Overall::Failed => StatusFilter::Failed,
            Overall::Ready => StatusFilter::Ready,
            Overall::Merged => StatusFilter::Merged,
            Overall::Working => StatusFilter::Working,
            Overall::Idle | Overall::Dead => StatusFilter::Idle,
        }
    }

    /// An agent's own state first (waiting, working), else its worktree's.
    pub fn of_agent(a: crate::model::Activity, overall: crate::model::Overall) -> StatusFilter {
        if a.is_waiting() {
            StatusFilter::NeedsYou
        } else if a == crate::model::Activity::Working {
            StatusFilter::Working
        } else {
            match Self::of_overall(overall) {
                StatusFilter::NeedsYou | StatusFilter::Working => StatusFilter::Idle,
                b => b,
            }
        }
    }

    /// A review on its own (no local worktree).
    pub fn of_review(s: crate::model::ReviewStatus) -> StatusFilter {
        use crate::model::ReviewStatus;
        match s {
            ReviewStatus::Merged => StatusFilter::Merged,
            ReviewStatus::CiFailed | ReviewStatus::Conflicts => StatusFilter::Failed,
            ReviewStatus::Approved | ReviewStatus::Mergeable => StatusFilter::Ready,
            ReviewStatus::Closed => StatusFilter::Idle,
            ReviewStatus::Open | ReviewStatus::Draft => StatusFilter::Working,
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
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

/// The shared file of 0.4 (read-only now).
pub fn path() -> PathBuf {
    crate::config::data_dir().join("views.json")
}

/// Where a client keeps what is its own: `$FLEET_STATE_DIR`, else `$FLEET_DATA_DIR` (tests and
/// scratch setups keep everything in one place), else `$XDG_STATE_HOME/fleet`, else
/// `~/.local/state/fleet`.
pub fn state_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("FLEET_STATE_DIR") {
        return PathBuf::from(p);
    }
    if let Some(p) = std::env::var_os("FLEET_DATA_DIR") {
        return PathBuf::from(p);
    }
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| crate::config::home().join(".local/state"))
        .join("fleet")
}

/// The TUI's own settings.
pub fn tui_path() -> PathBuf {
    state_dir().join("tui.json")
}

/// What one client remembers of how it shows fleet: its view settings and scopes. Never sent
/// to the server, never read by another client.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct ClientState {
    /// Per-view settings. `views.projects` is not used (the registry has the project order).
    #[serde(deserialize_with = "lenient")]
    pub views: Views,
    /// Project scope (`None`: all projects).
    #[serde(deserialize_with = "lenient")]
    pub project: Option<String>,
    /// Machine scope, as the client spells it (`None`: all machines).
    #[serde(deserialize_with = "lenient")]
    pub machine: Option<String>,
}

/// A client's state from `p`; when `p` does not exist, seeded from `views.json` (`seed`). A
/// file that does not parse gives the defaults and a reason; the caller must not save over it
/// until the user changes something.
pub fn load_client(p: &Path, seed: &Path) -> (ClientState, Option<String>) {
    match std::fs::read(p) {
        Ok(b) => match serde_json::from_slice::<ClientState>(&b) {
            Ok(s) => (s, None),
            Err(e) => (
                ClientState::default(),
                Some(format!("{} is not valid, using defaults: {e}", p.display())),
            ),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let (views, why) = load_from(seed);
            (
                ClientState {
                    views,
                    ..Default::default()
                },
                why,
            )
        }
        Err(e) => (
            ClientState::default(),
            Some(format!("reading {}: {e}", p.display())),
        ),
    }
}

/// Save a client's state atomically.
pub fn save_client(p: &Path, s: &ClientState) -> Result<()> {
    write_atomic(p, &serde_json::to_vec_pretty(s)?)
}

fn write_atomic(p: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    let tmp = p.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, p).with_context(|| format!("rename to {}", p.display()))?;
    Ok(())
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
    fn load_and_defaults() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("views.json");
        let load = || load_from(&path);
        assert_eq!(load(), (Views::default(), None));
        std::fs::write(&path, "{").unwrap();
        let (got, why) = load();
        assert_eq!(got, Views::default());
        assert!(why.unwrap().contains("not valid"));
        // Unknown and missing fields are tolerated (another frontend's newer file), and so is
        // an unknown value: only that field falls back.
        std::fs::write(
            &path,
            r#"{"agents":{"sort":"name","group":"team","x":1},"y":2,"projects":{"pinned":["p"]}}"#,
        )
        .unwrap();
        let v = load().0;
        assert_eq!(v.agents.sort, Sort::Name);
        assert_eq!(v.agents.group, Group::Project);
        assert_eq!(v.projects.pinned, vec!["p".to_string()]);
    }

    #[test]
    fn a_client_keeps_its_own_state_seeded_once_from_views_json() {
        let d = tempfile::tempdir().unwrap();
        let shared = d.path().join("views.json");
        let mine = d.path().join("tui.json");
        std::fs::write(&shared, r#"{"agents":{"group":"machine"}}"#).unwrap();
        let before = std::fs::read(&shared).unwrap();
        // No store yet: seeded from views.json.
        let (mut s, why) = load_client(&mine, &shared);
        assert!(why.is_none());
        assert_eq!(s.views.agents.group, Group::Machine);
        // Its own changes go to its own file only.
        s.views.agents.status = Some(StatusFilter::Working);
        s.project = Some("fleet".into());
        save_client(&mine, &s).unwrap();
        assert_eq!(
            std::fs::read(&shared).unwrap(),
            before,
            "views.json untouched"
        );
        assert_eq!(load_client(&mine, &shared).0, s);
        // Another client seeded from the same file does not see the filter.
        let other = d.path().join("other.json");
        assert_eq!(load_client(&other, &shared).0.views.agents.status, None);
        // A broken store gives defaults and says why.
        std::fs::write(&mine, "{").unwrap();
        let (s, why) = load_client(&mine, &shared);
        assert_eq!(s, ClientState::default());
        assert!(why.unwrap().contains("not valid"));
    }
}
