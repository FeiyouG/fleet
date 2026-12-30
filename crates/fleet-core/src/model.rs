//! The frontend contract: every type here is `Serialize`, so the exact same
//! data that the TUI renders can leave the process as `fleet status --json`
//! (and later `fleet serve`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

// ───────────────────────── collector rows ─────────────────────────

/// One tmux pane. `pid` is the pane's shell pid (ancestor of whatever runs in it).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct PaneRow {
    /// The machine it is on; `None` = this computer.
    #[serde(default)]
    pub machine: Option<String>,
    pub session: String,
    pub window: u32,
    pub window_name: String,
    pub pane: u32,
    pub pid: u32,
    pub cwd: PathBuf,
    pub command: String,
    pub title: String,
    pub attached: bool,
}

impl PaneRow {
    pub fn target(&self) -> String {
        format!("{}:{}.{}", self.session, self.window, self.pane)
    }
}

/// What an agent is doing right now, as far as we can tell.
#[derive(
    Debug,
    Clone,
    Copy,
    Serialize,
    Deserialize,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    /// A Plannotator server is up inside the agent process: a plan awaits you.
    WaitPlan,
    /// The agent called the `question` tool and is blocked on your answer.
    WaitQuestion,
    /// A permission prompt is pending (fleet-started agents only, via HTTP).
    WaitPermission,
    /// Last assistant message not completed: the model or a tool is running.
    Working,
    /// Last assistant message completed: waiting for your next message.
    Idle,
    /// No process.
    None,
}

impl Activity {
    /// Working, or waiting on you (plan, question, permission): stopping it cuts work off.
    /// Idle agents are not busy: `close` and gc stop them (the conversation resumes later).
    pub fn is_busy(self) -> bool {
        !matches!(self, Activity::Idle | Activity::None)
    }
    pub fn is_waiting(self) -> bool {
        matches!(
            self,
            Activity::WaitPlan | Activity::WaitQuestion | Activity::WaitPermission
        )
    }
    /// The stored name (the serde one): `wait_plan`, `idle`, …
    pub fn key(self) -> &'static str {
        match self {
            Activity::WaitPlan => "wait_plan",
            Activity::WaitQuestion => "wait_question",
            Activity::WaitPermission => "wait_permission",
            Activity::Working => "working",
            Activity::Idle => "idle",
            Activity::None => "none",
        }
    }
    pub fn from_key(s: &str) -> Option<Activity> {
        [
            Activity::WaitPlan,
            Activity::WaitQuestion,
            Activity::WaitPermission,
            Activity::Working,
            Activity::Idle,
            Activity::None,
        ]
        .into_iter()
        .find(|a| a.key() == s)
    }
    /// What a stopped agent's state adds after `stopped` (`plan`, `question`, `permission`).
    pub fn wait_word(self) -> Option<&'static str> {
        match self {
            Activity::WaitPlan => Some("plan"),
            Activity::WaitQuestion => Some("question"),
            Activity::WaitPermission => Some("permission"),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Activity::WaitPlan => "WAIT:plan",
            Activity::WaitQuestion => "WAIT:question",
            Activity::WaitPermission => "WAIT:perm",
            Activity::Working => "WORKING",
            Activity::Idle => "IDLE",
            Activity::None => "NONE",
        }
    }
    /// The shared state vocabulary (spec: tui-machines, "One state vocabulary"): one glyph
    /// per meaning, the same in every tab.
    pub fn glyph(self) -> &'static str {
        match self {
            Activity::WaitPlan => "◆",
            Activity::WaitQuestion => "?",
            Activity::WaitPermission => "!",
            Activity::Working => "●",
            Activity::Idle => "○",
            Activity::None => "■",
        }
    }
}

/// One running agent process (opencode today).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct AgentRow {
    /// The machine it runs on; `None` = this computer.
    #[serde(default)]
    pub machine: Option<String>,
    pub adapter: String,
    pub pid: u32,
    /// Canonicalised working directory of the process.
    pub cwd: PathBuf,
    pub session_id: Option<String>,
    pub title: Option<String>,
    /// `plan` / `build` for opencode.
    pub mode: Option<String>,
    /// `provider/model` the session last used.
    #[serde(default)]
    pub model: Option<String>,
    pub activity: Activity,
    /// The tool currently running, when `activity == Working`.
    pub running_tool: Option<String>,
    pub plan_url: Option<String>,
    pub plan_title: Option<String>,
    /// HTTP port when started by fleet (`--port`).
    pub port: Option<u16>,
    pub last_activity: Option<DateTime<Utc>>,
    /// tmux target (`sess:w.p`) of the pane hosting this process, filled by the joiner.
    #[serde(default)]
    pub pane_target: Option<String>,
    /// Pending permission prompts (titles), from the fleet opencode plugin.
    #[serde(default)]
    pub pending: Vec<String>,
    /// The fleet plugin's control endpoint in this process (messages, model switches).
    #[serde(default)]
    pub control_url: Option<String>,
    /// Bearer token for `control_url`. Never serialised (`fleet status --json` is public).
    #[serde(skip)]
    pub control_token: Option<String>,
    /// The agent record this process runs (fleet-started), filled by the task layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// Its address (`task/workspace`), when fleet started it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// Memory the process owns, in bytes (physical footprint on macOS), read every tick for
    /// local agents. `None` for remote agents or when it could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
    /// How to reach the harness's HTTP API (`port`) of an agent on a cloud machine: the
    /// provider's private link to that port. Filled by the chat when it needs it; never
    /// serialised (it holds a token).
    #[serde(skip)]
    pub api: Option<ApiProxy>,
}

/// A private link to a port on a cloud machine: requests go to `base` with `token` as a
/// bearer token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiProxy {
    pub base: String,
    pub token: String,
}

impl ApiProxy {
    /// From a provider link carrying its token as `?_token=` (InstaBox's private port URL).
    pub fn from_link(link: &str) -> Option<Self> {
        let (base, query) = link.split_once('?')?;
        let token = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("_token="))?
            .to_string();
        (!token.is_empty()).then(|| Self {
            base: base.trim_end_matches('/').to_string(),
            token,
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Ci {
    Passed,
    Failed,
    Running,
    None,
}

impl Ci {
    pub fn glyph(self) -> &'static str {
        match self {
            Ci::Passed => "✓",
            Ci::Failed => "✗",
            Ci::Running => "⟳",
            Ci::None => "–",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    Draft,
    Open,
    Approved,
    Mergeable,
    Conflicts,
    CiFailed,
    Merged,
    Closed,
}

impl ReviewStatus {
    pub fn label(self) -> &'static str {
        match self {
            ReviewStatus::Draft => "draft",
            ReviewStatus::Open => "open",
            ReviewStatus::Approved => "approved",
            ReviewStatus::Mergeable => "mergeable",
            ReviewStatus::Conflicts => "conflicts",
            ReviewStatus::CiFailed => "ci failed",
            ReviewStatus::Merged => "merged",
            ReviewStatus::Closed => "closed",
        }
    }
    pub fn is_done(self) -> bool {
        matches!(self, ReviewStatus::Merged | ReviewStatus::Closed)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct Threads {
    pub total: u32,
    pub resolved: u32,
    pub unresolved: u32,
}

/// One review (MR on GitLab, PR on GitHub).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct ReviewRow {
    /// `gitlab:group/project`
    pub source: String,
    /// The forge's own id (iid on GitLab).
    pub id: u64,
    /// `!514` or `#12`
    pub display_id: String,
    pub title: String,
    pub author: String,
    pub source_branch: String,
    pub target_branch: String,
    pub draft: bool,
    pub ci: Ci,
    pub approvals: Vec<String>,
    pub threads: Threads,
    pub status: ReviewStatus,
    pub head_sha: String,
    pub url: String,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Sync {
    Synced,
    Ahead,
    Behind,
    Diverged,
    NoUpstream,
    Detached,
    Missing,
}

/// One git worktree (the main clone included).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct WorktreeRow {
    /// The machine it is on; `None` = this computer.
    #[serde(default)]
    pub machine: Option<String>,
    pub repo: String,
    pub path: PathBuf,
    /// Folder name.
    pub name: String,
    pub branch: Option<String>,
    pub head: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub dirty: bool,
    pub detached: bool,
    pub is_main: bool,
    pub missing: bool,
    /// The branch tip is in the project's base branch (local or remote-tracking): merged with
    /// a merge commit, fast-forwarded, or no commits of its own yet.
    #[serde(default)]
    pub in_base: bool,
}

impl WorktreeRow {
    pub fn sync(&self) -> Sync {
        if self.missing {
            Sync::Missing
        } else if self.detached {
            Sync::Detached
        } else if self.upstream.is_none() {
            Sync::NoUpstream
        } else {
            match (self.ahead, self.behind) {
                (0, 0) => Sync::Synced,
                (_, 0) => Sync::Ahead,
                (0, _) => Sync::Behind,
                _ => Sync::Diverged,
            }
        }
    }
    pub fn sync_glyph(&self) -> String {
        match self.sync() {
            Sync::Synced => "=".into(),
            Sync::Ahead => format!("↑{}", self.ahead),
            Sync::Behind => format!("↓{}", self.behind),
            Sync::Diverged => format!("↕{}/{}", self.ahead, self.behind),
            Sync::NoUpstream => "⊘".into(),
            Sync::Detached => "(detached)".into(),
            Sync::Missing => "✗".into(),
        }
    }
}

// ───────────────────────── joined rows ─────────────────────────

#[derive(
    Debug,
    Clone,
    Copy,
    Serialize,
    Deserialize,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Overall {
    NeedsYou,
    Failed,
    Ready,
    Merged,
    Working,
    Idle,
    Dead,
}

impl Overall {
    pub fn label(self) -> &'static str {
        match self {
            Overall::NeedsYou => "NEEDS YOU",
            Overall::Failed => "FAILED",
            Overall::Ready => "READY",
            Overall::Merged => "MERGED",
            Overall::Working => "WORKING",
            Overall::Idle => "IDLE",
            Overall::Dead => "DEAD",
        }
    }
}

/// One Overview row: a worktree with everything joined onto it.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct OverviewRow {
    pub overall: Overall,
    /// `None` for the "outside repos" group (an agent in a directory that is no worktree).
    pub worktree: Option<WorktreeRow>,
    /// Directory shown when there is no worktree.
    pub dir: PathBuf,
    pub agents: Vec<AgentRow>,
    pub panes: Vec<PaneRow>,
    pub reviews: Vec<ReviewRow>,
    pub last_activity: Option<DateTime<Utc>>,
}

impl OverviewRow {
    pub fn name(&self) -> String {
        match &self.worktree {
            Some(w) => w.name.clone(),
            None => self.dir.to_string_lossy().into_owned(),
        }
    }
    pub fn repo(&self) -> Option<&str> {
        self.worktree.as_ref().map(|w| w.repo.as_str())
    }
    /// The pane that hosts the first agent, else the first pane in the dir.
    pub fn primary_pane(&self) -> Option<&PaneRow> {
        self.agents
            .first()
            .and_then(|a| {
                self.panes
                    .iter()
                    .find(|p| p.pid == a.pid || p.command == a.adapter)
            })
            .or_else(|| self.panes.first())
    }
}

/// Joined pane: the pane plus what we know runs inside it.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PaneView {
    pub pane: PaneRow,
    pub worktree: Option<WorktreeRow>,
    pub agent: Option<AgentRow>,
}

/// Joined review: the review plus local worktrees/agents on its branch.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ReviewView {
    pub review: ReviewRow,
    pub worktrees: Vec<WorktreeRow>,
    pub agents: Vec<AgentRow>,
}

/// Joined worktree: the worktree plus its agents and review.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorktreeView {
    pub worktree: WorktreeRow,
    pub overall: Overall,
    pub agents: Vec<AgentRow>,
    pub panes: Vec<PaneRow>,
    pub review: Option<ReviewRow>,
    pub gc: GcVerdict,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", tag = "verdict", content = "reason")]
pub enum GcVerdict {
    Yes(String),
    No(String),
}

impl GcVerdict {
    pub fn label(&self) -> String {
        match self {
            GcVerdict::Yes(r) => format!("yes: {r}"),
            GcVerdict::No(r) => format!("no: {r}"),
        }
    }
}

// ───────────────────────── tasks (spec: tasks, agents) ─────────────────────────

/// A task's state, rolled up from its agents with the review's verdict on top.
#[derive(
    Debug,
    Clone,
    Copy,
    Serialize,
    Deserialize,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    NeedsYou,
    Failed,
    Ready,
    Merged,
    Working,
    Idle,
    Parked,
    Stopped,
}

impl TaskState {
    pub fn label(self) -> &'static str {
        match self {
            TaskState::NeedsYou => "NEEDS YOU",
            TaskState::Failed => "FAILED",
            TaskState::Ready => "READY",
            TaskState::Merged => "MERGED",
            TaskState::Working => "WORKING",
            TaskState::Idle => "IDLE",
            TaskState::Parked => "PARKED",
            TaskState::Stopped => "STOPPED",
        }
    }
    pub fn glyph(self) -> &'static str {
        match self {
            TaskState::NeedsYou => "◆",
            TaskState::Failed => "✕",
            TaskState::Ready | TaskState::Merged => "✓",
            TaskState::Working => "●",
            TaskState::Idle => "○",
            TaskState::Parked => "▫",
            TaskState::Stopped => "■",
        }
    }
    /// The `Overall` the older views use for the same meaning.
    pub fn overall(self) -> Overall {
        match self {
            TaskState::NeedsYou => Overall::NeedsYou,
            TaskState::Failed => Overall::Failed,
            TaskState::Ready => Overall::Ready,
            TaskState::Merged => Overall::Merged,
            TaskState::Working => Overall::Working,
            TaskState::Idle => Overall::Idle,
            TaskState::Parked | TaskState::Stopped => Overall::Dead,
        }
    }
}

/// An agent: a conversation on one harness, with its live run if any.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct AgentView {
    /// The record id; empty for an agent fleet did not start.
    pub id: String,
    pub name: String,
    pub address: String,
    pub harness: String,
    pub profile: String,
    /// The model it was started or last restarted on; the run may report another.
    pub model: Option<String>,
    pub mode: Option<String>,
    pub conversation_id: Option<String>,
    /// What it does now; `None` when there is no run.
    pub activity: Activity,
    /// No run: `stopped` (by you) or `crashed`.
    pub stopped: Option<String>,
    /// Its machine is paused (the state is the last one known).
    #[serde(default)]
    pub paused: bool,
    pub untracked: bool,
    /// The live process (key `agent:<id>` in `/v1/agents`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<AgentRow>,
}

impl AgentView {
    pub fn glyph(&self) -> &'static str {
        if self.paused {
            "⏸"
        } else {
            self.activity.glyph()
        }
    }
    /// The model the run reports, else the recorded one.
    pub fn model_now(&self) -> Option<&str> {
        self.run
            .as_ref()
            .and_then(|r| r.model.as_deref())
            .or(self.model.as_deref())
    }
    /// The run's memory as `1.1 GB`, `None` without a run or a reading.
    pub fn memory_label(&self) -> Option<String> {
        self.run
            .as_ref()
            .and_then(|r| r.memory_bytes)
            .map(crate::procs::human_bytes)
    }
    pub fn state_label(&self) -> String {
        match &self.stopped {
            Some(r) => r.clone(),
            None if self.paused => format!("paused ({})", self.activity.label().to_lowercase()),
            None => match self.activity {
                Activity::WaitPlan => "plan waits".into(),
                Activity::WaitQuestion => "question".into(),
                Activity::WaitPermission => "permission".into(),
                Activity::Working => "working".into(),
                Activity::Idle => "idle".into(),
                Activity::None => "unknown".into(),
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct TerminalView {
    pub id: String,
    pub name: String,
    pub address: String,
    pub command: Option<String>,
    /// The program is still running (else the shell is back, or the window is gone).
    pub running: bool,
}

/// One checkout of the task's branch on one machine, with its agent and terminals.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct WorkspaceView {
    pub id: String,
    pub task_id: String,
    pub name: String,
    pub address: String,
    /// Machine profile, the machine's id and its display name.
    pub machine: String,
    pub machine_id: String,
    pub machine_name: String,
    pub remote: bool,
    pub path: PathBuf,
    pub local_branch: Option<String>,
    /// The checkout as git sees it (dirty, ahead, behind), when known.
    pub worktree: Option<WorktreeRow>,
    pub agent: Option<AgentView>,
    pub terminals: Vec<TerminalView>,
    /// Steps waiting for an unreachable machine (`rename`, `close`).
    #[serde(default)]
    pub pending: Vec<String>,
    /// The last line on the agent's screen, as a sandbox published it (local workspaces are
    /// asked when a client shows them).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_line: Option<String>,
    /// The host session (for clients that attach: the TUI, the desktop terminal).
    pub host: String,
    /// `windows` | `panes`.
    pub layout: crate::registry::Layout,
}

/// A task with everything joined onto it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct TaskView {
    /// The record id; `<machine>:<path>` for an untracked task.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub old_names: Vec<String>,
    pub project: Option<String>,
    /// `start` | `review` | `untracked`
    pub kind: String,
    pub branch: Option<String>,
    pub base: Option<String>,
    pub title: Option<String>,
    pub prompt: Option<String>,
    pub context: Option<String>,
    pub preset: Option<String>,
    pub machine: Option<String>,
    pub review: Option<ReviewRow>,
    pub state: TaskState,
    pub untracked: bool,
    pub created_at: Option<DateTime<Utc>>,
    pub last_activity: Option<DateTime<Utc>>,
    pub workspaces: Vec<WorkspaceView>,
}

impl TaskView {
    pub fn agents(&self) -> impl Iterator<Item = &AgentView> {
        self.workspaces.iter().filter_map(|w| w.agent.as_ref())
    }
    pub fn agent_count(&self) -> usize {
        self.agents().count()
    }
    /// The workspace whose agent decides the state (needs you first, then working, …).
    pub fn most_urgent(&self) -> Option<&WorkspaceView> {
        self.workspaces
            .iter()
            .filter(|w| w.agent.is_some())
            .min_by_key(|w| {
                let a = w.agent.as_ref().unwrap();
                (a.stopped.is_some(), a.activity)
            })
            .or_else(|| self.workspaces.first())
    }
}

/// A registry task, as the views need it.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskBrief {
    pub slug: String,
    /// The task preset it was started with (`start`, `review`, …).
    pub preset: Option<String>,
    /// Machine profile and the machine's id.
    pub machine: String,
    pub machine_id: String,
    pub path: PathBuf,
    pub tmux_session: String,
    /// When fleet created the task (sort by created). Absent from older servers.
    #[serde(default)]
    pub created_at: Option<DateTime<Utc>>,
    /// The workspace's name and address (`task/workspace`).
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub address: String,
}

/// A machine with the profile that reaches it and the open tasks on it.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MachineView {
    pub profile: String,
    #[serde(flatten)]
    pub row: crate::machines::MachineRow,
    /// Slugs of the open tasks on it.
    pub tasks: Vec<String>,
}

/// The whole snapshot.
#[derive(Debug, Clone, Serialize, Deserialize, Default, schemars::JsonSchema)]
pub struct Fleet {
    pub taken_at: Option<DateTime<Utc>>,
    pub reviews_fetched_at: Option<DateTime<Utc>>,
    pub overview: Vec<OverviewRow>,
    pub panes: Vec<PaneView>,
    pub worktrees: Vec<WorktreeView>,
    pub reviews: Vec<ReviewView>,
    /// Every machine of every machine profile (the laptop first).
    #[serde(default)]
    pub machines: Vec<MachineView>,
    /// Open fleet workspaces (registry), for the task preset and machine of each agent.
    #[serde(default)]
    pub tasks: Vec<TaskBrief>,
    /// Every task (fleet's and untracked ones) with its workspaces, agents and terminals.
    #[serde(default)]
    pub task_views: Vec<TaskView>,
    /// Project pins and the user's project order (registry; spec: views, "Project order is
    /// fleet state").
    #[serde(default)]
    pub projects: crate::views::Projects,
    /// Non-fatal collector problems, shown in the status line.
    pub warnings: Vec<String>,
    /// What sandboxes published per workspace (screen line, terminals, a requested rename),
    /// by workspace id. Folded into `task_views`; not sent.
    #[serde(skip)]
    pub remote_ws: std::collections::HashMap<String, crate::machines::state::WsPublished>,
}

impl Fleet {
    /// Only what is on this computer: the view gc and close plan from (a remote task is
    /// closed through its machine, never by local path logic).
    pub fn local_only(&self) -> Fleet {
        let mut f = self.clone();
        f.overview.retain(|r| {
            r.worktree
                .as_ref()
                .map(|w| w.machine.is_none())
                .unwrap_or(true)
                && r.agents.iter().all(|a| a.machine.is_none())
        });
        f.worktrees.retain(|w| w.worktree.machine.is_none());
        f.panes.retain(|p| p.pane.machine.is_none());
        for r in &mut f.reviews {
            r.worktrees.retain(|w| w.machine.is_none());
            r.agents.retain(|a| a.machine.is_none());
        }
        f
    }

    pub fn counts(&self) -> Counts {
        let mut c = Counts::default();
        for r in &self.overview {
            match r.overall {
                Overall::NeedsYou => c.needs_you += 1,
                Overall::Failed => c.failed += 1,
                Overall::Ready => c.ready += 1,
                _ => {}
            }
        }
        c.agents = self.overview.iter().map(|r| r.agents.len()).sum();
        c.worktrees = self.worktrees.len();
        c.reviews = self.reviews.len();
        c
    }
}

#[derive(Debug, Clone, Default, Serialize, schemars::JsonSchema)]
pub struct Counts {
    pub agents: usize,
    pub worktrees: usize,
    pub reviews: usize,
    pub needs_you: usize,
    pub failed: usize,
    pub ready: usize,
}

impl AgentRow {
    /// The model without its provider (`anthropic/claude-opus-5-5` -> `claude-opus-5-5`),
    /// for narrow columns.
    pub fn model_short(&self) -> Option<&str> {
        self.model
            .as_deref()
            .map(|m| m.split_once('/').map(|(_, n)| n).unwrap_or(m))
    }
}
