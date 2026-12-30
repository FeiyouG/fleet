//! `~/.local/share/fleet/fleet.db`: what fleet itself created. Discovery never needs it;
//! delete it and the lists still work (everything shows as untracked).
//!
//! Five tables (spec: tasks, agents):
//! - `tasks`: what you are doing (one branch or one review, a goal, context);
//! - `workspaces`: one checkout of the task's branch on one machine;
//! - `agents`: one conversation on one harness, in one workspace;
//! - `terminals`: shells in a workspace;
//! - `pending`: a rename or close step a machine could not take yet.
//!
//! Every row has a random id that never changes; names are labels people type. Only open
//! rows' names must be unique (within their parent). `PRAGMA user_version` is 4 once the
//! 0.3 `task` table has been migrated (it is kept, renamed `task_v03`).
//!
//! [`Task`] is the flattened view of one open workspace with its task and agent, for the
//! code paths that act on "a checkout and what runs in it" (close plans, gc, discovery).

use crate::config::data_dir;
use anyhow::{bail, Context, Result};
use chrono::{DateTime, TimeZone, Utc};
use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const USER_VERSION: i64 = 4;

/// A new random id with a prefix per kind (`t_` task, `w_` workspace, `a_` agent, `x_`
/// terminal, `p_` pending).
pub fn new_id(prefix: &str) -> String {
    const ALPHA: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut r = rand::thread_rng();
    let s: String = (0..8)
        .map(|_| ALPHA[r.gen_range(0..ALPHA.len())] as char)
        .collect();
    format!("{prefix}_{s}")
}

/// How a workspace's processes are laid out in its host session.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// One window per process (`agent`, `term-1`, …). Everything made since 0.4.
    #[default]
    Windows,
    /// Made before 0.4: one window with two panes, `.0` = `term-1`, `.1` = the agent.
    Panes,
}

impl Layout {
    fn as_str(self) -> &'static str {
        match self {
            Layout::Windows => "windows",
            Layout::Panes => "panes",
        }
    }
    fn parse(s: &str) -> Self {
        if s == "panes" {
            Layout::Panes
        } else {
            Layout::Windows
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRec {
    pub id: String,
    pub name: String,
    pub old_names: Vec<String>,
    pub project: String,
    /// `start` | `review`
    pub kind: String,
    /// The task branch (none for a review: its checkouts are detached).
    pub branch: Option<String>,
    pub base: Option<String>,
    pub title: Option<String>,
    /// The first prompt.
    pub prompt: Option<String>,
    /// Context every agent added later gets in its brief.
    pub context: Option<String>,
    /// The preset (`presets.<name>`) it came from.
    pub preset: Option<String>,
    /// The default machine profile for new workspaces.
    pub machine: String,
    pub review_source: Option<String>,
    pub review_id: Option<u64>,
    /// The review head last fetched.
    pub head_sha: Option<String>,
    pub created_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceRec {
    pub id: String,
    pub task_id: String,
    pub name: String,
    /// Machine profile (`laptop`, `instabox`).
    pub machine: String,
    /// The machine's id at its provider (`laptop` locally, `box_…` on InstaBox).
    pub machine_id: String,
    /// The machine's display name (`laptop`, `instabox-fix-a`).
    pub machine_name: String,
    pub path: PathBuf,
    pub old_paths: Vec<PathBuf>,
    /// The branch checked out here: the task branch, or `<branch>+<name>` (spec: tasks,
    /// "Workspaces"). None for a detached review checkout.
    pub local_branch: Option<String>,
    /// The host session name, stored and never derived again.
    pub host: String,
    pub layout: Layout,
    /// Review tasks: the commit this workspace last reviewed.
    pub reviewed_sha: Option<String>,
    pub created_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
}

impl WorkspaceRec {
    /// Runs on a machine other than this computer. The local machine's id is its profile
    /// name (`laptop`); a cloud machine's id is its provider id.
    pub fn is_remote(&self) -> bool {
        self.machine_id != self.machine
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRec {
    pub id: String,
    pub task_id: String,
    pub workspace_id: String,
    pub name: String,
    /// `opencode` | `claude` | `codex`: fixed for the agent's life.
    pub harness: String,
    /// The agent profile (`agents.<name>`) it was started from.
    pub profile: String,
    pub model: Option<String>,
    pub mode: Option<String>,
    /// The harness's own conversation id, once seen.
    pub conversation_id: Option<String>,
    pub port: Option<u16>,
    pub prompt: Option<String>,
    /// Hash of the stable part of the brief it last received.
    pub brief_sha: Option<String>,
    /// The user stopped it (`fleet stop`): no run is then "stopped", not "crashed".
    pub stopped: bool,
    /// What it was waiting on when fleet 0.4.0 stopped it (`stop_agents_after_hours`, since
    /// removed): its next restart asks it to pick that up again. `None` once it runs again.
    pub stopped_while: Option<crate::model::Activity>,
    pub created_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalRec {
    pub id: String,
    pub workspace_id: String,
    pub name: String,
    pub command: Option<String>,
    pub created_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
}

/// How often a pending step is tried before fleet stops retrying it on its own.
pub const PENDING_MAX_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingRec {
    pub id: String,
    /// The task or workspace the step is about.
    pub record_id: String,
    pub machine_id: String,
    /// `rename` | `close`
    pub kind: String,
    pub args: String,
    pub attempts: u32,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl PendingRec {
    /// Failed too often to be retried automatically.
    pub fn stuck(&self) -> bool {
        self.attempts >= PENDING_MAX_ATTEMPTS
    }

    /// What clients show: `rename`, or `rename failed 3 times: <error>; rename again to retry`.
    pub fn label(&self) -> String {
        match (&self.last_error, self.stuck()) {
            (Some(e), true) => format!(
                "{} failed {} times: {e}; {} again to retry",
                self.kind, self.attempts, self.kind
            ),
            (Some(e), false) => format!("{} (retrying: {e})", self.kind),
            (None, _) => self.kind.clone(),
        }
    }
}

/// One open workspace with its task and agent, flattened: "a checkout and what runs in it".
/// `slug` is the task's name.
#[derive(Debug, Clone)]
pub struct Task {
    pub slug: String,
    /// `start` | `review`
    pub kind: String,
    pub repo: String,
    /// The task branch.
    pub branch: Option<String>,
    pub path: PathBuf,
    pub old_paths: Vec<PathBuf>,
    /// The workspace's host session.
    pub tmux_session: String,
    pub port: Option<u16>,
    /// The agent profile that was launched; empty for a workspace without an agent.
    pub agent: String,
    pub mode: Option<String>,
    /// The preset it was started with.
    pub task: Option<String>,
    pub review_source: Option<String>,
    pub review_id: Option<u64>,
    pub head_sha: Option<String>,
    pub first_prompt: Option<String>,
    pub created_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
    /// The machine profile it runs on (`laptop`, `instabox`).
    pub machine: String,
    /// The machine's id at its provider (`laptop` locally, `box_…` on InstaBox).
    pub machine_id: String,
    /// The machine's display name (`laptop`, `instabox-fix-a`).
    pub machine_name: String,
    pub task_id: String,
    pub workspace_id: String,
    /// The workspace's name.
    pub workspace: String,
    pub agent_id: Option<String>,
    pub layout: Layout,
    pub local_branch: Option<String>,
}

impl Default for Task {
    fn default() -> Self {
        Self {
            slug: String::new(),
            kind: "start".into(),
            repo: String::new(),
            branch: None,
            path: PathBuf::new(),
            old_paths: vec![],
            tmux_session: String::new(),
            port: None,
            agent: String::new(),
            mode: None,
            task: None,
            review_source: None,
            review_id: None,
            head_sha: None,
            first_prompt: None,
            created_at: Utc::now(),
            closed_at: None,
            machine: "laptop".into(),
            machine_id: "laptop".into(),
            machine_name: "laptop".into(),
            task_id: String::new(),
            workspace_id: String::new(),
            workspace: String::new(),
            agent_id: None,
            layout: Layout::Windows,
            local_branch: None,
        }
    }
}

impl Task {
    /// Runs on a machine other than this computer.
    pub fn is_remote(&self) -> bool {
        self.machine_id != self.machine
    }
    /// `task/workspace`.
    pub fn address(&self) -> String {
        format!("{}/{}", self.slug, self.workspace)
    }
    /// The host target of the agent process (for code that still speaks tmux targets).
    pub fn agent_target(&self) -> String {
        match self.layout {
            Layout::Panes => format!("{}:1.1", self.tmux_session),
            Layout::Windows => format!("{}:agent", self.tmux_session),
        }
    }
}

fn ms(d: DateTime<Utc>) -> i64 {
    d.timestamp_millis()
}
fn from_ms(v: i64) -> DateTime<Utc> {
    Utc.timestamp_millis_opt(v)
        .single()
        .unwrap_or_else(Utc::now)
}
fn from_ms_opt(v: Option<i64>) -> Option<DateTime<Utc>> {
    v.and_then(|m| Utc.timestamp_millis_opt(m).single())
}
fn join_lines<T: AsRef<str>>(v: &[T]) -> String {
    v.iter().map(|s| s.as_ref()).collect::<Vec<_>>().join("\n")
}
fn split_lines(s: String) -> Vec<String> {
    s.lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}
fn paths_str(v: &[PathBuf]) -> String {
    v.iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

const SCHEMA: &str = "
create table if not exists tasks (
    id text primary key,
    name text not null,
    old_names text not null default '',
    project text not null,
    kind text not null,
    branch text,
    base text,
    title text,
    prompt text,
    context text,
    preset text,
    machine text not null,
    review_source text,
    review_id integer,
    head_sha text,
    created_at integer not null,
    closed_at integer
);
create table if not exists workspaces (
    id text primary key,
    task_id text not null,
    name text not null,
    machine text not null,
    machine_id text not null,
    machine_name text not null default '',
    path text not null,
    old_paths text not null default '',
    local_branch text,
    host text not null,
    layout text not null default 'windows',
    reviewed_sha text,
    created_at integer not null,
    closed_at integer
);
create table if not exists agents (
    id text primary key,
    task_id text not null,
    workspace_id text not null,
    name text not null,
    harness text not null,
    profile text not null,
    model text,
    mode text,
    conversation_id text,
    port integer,
    prompt text,
    brief_sha text,
    stopped integer not null default 0,
    created_at integer not null,
    closed_at integer,
    stopped_while text
);
create table if not exists terminals (
    id text primary key,
    workspace_id text not null,
    name text not null,
    command text,
    created_at integer not null,
    closed_at integer
);
create table if not exists pending (
    id text primary key,
    record_id text not null,
    machine_id text not null,
    kind text not null,
    args text not null,
    attempts integer not null default 0,
    last_error text,
    created_at integer not null
);
create table if not exists project_order (
    name text primary key,
    pinned integer not null default 0,
    position integer
);
create table if not exists settings (
    key text primary key,
    value text not null
);
create index if not exists workspaces_task on workspaces(task_id);
create index if not exists agents_ws on agents(workspace_id);
create index if not exists terminals_ws on terminals(workspace_id);
";

const TASK_COLS: &str = "id, name, old_names, project, kind, branch, base, title, prompt, context, preset, machine, review_source, review_id, head_sha, created_at, closed_at";
const WS_COLS: &str = "id, task_id, name, machine, machine_id, machine_name, path, old_paths, local_branch, host, layout, reviewed_sha, created_at, closed_at";
const AGENT_COLS: &str = "id, task_id, workspace_id, name, harness, profile, model, mode, conversation_id, port, prompt, brief_sha, stopped, created_at, closed_at, stopped_while";
const TERM_COLS: &str = "id, workspace_id, name, command, created_at, closed_at";

fn task_row(r: &Row) -> rusqlite::Result<TaskRec> {
    Ok(TaskRec {
        id: r.get(0)?,
        name: r.get(1)?,
        old_names: split_lines(r.get(2)?),
        project: r.get(3)?,
        kind: r.get(4)?,
        branch: r.get(5)?,
        base: r.get(6)?,
        title: r.get(7)?,
        prompt: r.get(8)?,
        context: r.get(9)?,
        preset: r.get(10)?,
        machine: r.get(11)?,
        review_source: r.get(12)?,
        review_id: r.get(13)?,
        head_sha: r.get(14)?,
        created_at: from_ms(r.get(15)?),
        closed_at: from_ms_opt(r.get(16)?),
    })
}
fn ws_row(r: &Row) -> rusqlite::Result<WorkspaceRec> {
    Ok(WorkspaceRec {
        id: r.get(0)?,
        task_id: r.get(1)?,
        name: r.get(2)?,
        machine: r.get(3)?,
        machine_id: r.get(4)?,
        machine_name: r.get(5)?,
        path: PathBuf::from(r.get::<_, String>(6)?),
        old_paths: split_lines(r.get(7)?)
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        local_branch: r.get(8)?,
        host: r.get(9)?,
        layout: Layout::parse(&r.get::<_, String>(10)?),
        reviewed_sha: r.get(11)?,
        created_at: from_ms(r.get(12)?),
        closed_at: from_ms_opt(r.get(13)?),
    })
}
fn agent_row(r: &Row) -> rusqlite::Result<AgentRec> {
    Ok(AgentRec {
        id: r.get(0)?,
        task_id: r.get(1)?,
        workspace_id: r.get(2)?,
        name: r.get(3)?,
        harness: r.get(4)?,
        profile: r.get(5)?,
        model: r.get(6)?,
        mode: r.get(7)?,
        conversation_id: r.get(8)?,
        port: r.get(9)?,
        prompt: r.get(10)?,
        brief_sha: r.get(11)?,
        stopped: r.get::<_, i64>(12)? != 0,
        created_at: from_ms(r.get(13)?),
        closed_at: from_ms_opt(r.get(14)?),
        stopped_while: r
            .get::<_, Option<String>>(15)?
            .as_deref()
            .and_then(crate::model::Activity::from_key),
    })
}
fn term_row(r: &Row) -> rusqlite::Result<TerminalRec> {
    Ok(TerminalRec {
        id: r.get(0)?,
        workspace_id: r.get(1)?,
        name: r.get(2)?,
        command: r.get(3)?,
        created_at: from_ms(r.get(4)?),
        closed_at: from_ms_opt(r.get(5)?),
    })
}

/// `name`, else `name-2`, `name-3`, … : the first not in `taken`.
pub fn free_name(name: &str, taken: &[String]) -> String {
    if !taken.iter().any(|t| t == name) {
        return name.to_string();
    }
    (2..)
        .map(|n| format!("{name}-{n}"))
        .find(|c| !taken.iter().any(|t| t == c))
        .unwrap()
}

/// The next free `term-N`.
pub fn next_terminal_name(taken: &[String]) -> String {
    (1..)
        .map(|n| format!("term-{n}"))
        .find(|c| !taken.iter().any(|t| t == c))
        .unwrap()
}

/// What a new workspace starts with: its record, its agent (if any) and its terminals.
pub struct NewWorkspace {
    pub ws: WorkspaceRec,
    pub agent: Option<AgentRec>,
    pub terminals: Vec<TerminalRec>,
}

pub struct Registry {
    conn: Connection,
}

impl Registry {
    pub fn open() -> Result<Self> {
        let dir = data_dir();
        std::fs::create_dir_all(&dir)?;
        Self::open_at(&dir.join("fleet.db"))
    }

    pub fn open_at(path: &Path) -> Result<Self> {
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(5)).ok();
        let version: i64 = conn.query_row("pragma user_version", [], |r| r.get(0))?;
        if version < USER_VERSION {
            migrate(&conn, path)?;
        } else {
            conn.execute_batch(SCHEMA)?;
        }
        // Columns added after 0.4, in place: older binaries keep reading the file.
        if !has_column(&conn, "agents", "stopped_while")? {
            conn.execute_batch("alter table agents add column stopped_while text;")?;
        }
        Ok(Self { conn })
    }

    // ───────────────────────── tasks ─────────────────────────

    pub fn tasks(&self, open_only: bool) -> Result<Vec<TaskRec>> {
        let sql = format!(
            "select {TASK_COLS} from tasks {} order by created_at",
            if open_only {
                "where closed_at is null"
            } else {
                ""
            }
        );
        let mut st = self.conn.prepare(&sql)?;
        let v = st.query_map([], task_row)?.collect::<Result<_, _>>()?;
        Ok(v)
    }

    pub fn task_by_id(&self, id: &str) -> Result<Option<TaskRec>> {
        Ok(self
            .conn
            .query_row(
                &format!("select {TASK_COLS} from tasks where id = ?1"),
                [id],
                task_row,
            )
            .optional()?)
    }

    /// The open task named `name`.
    pub fn task_by_name(&self, name: &str) -> Result<Option<TaskRec>> {
        Ok(self
            .conn
            .query_row(
                &format!("select {TASK_COLS} from tasks where name = ?1 and closed_at is null"),
                [name],
                task_row,
            )
            .optional()?)
    }

    /// The newest task, open or closed, that is or was called `name` (reopen, old names).
    pub fn task_by_any_name(&self, name: &str) -> Result<Option<TaskRec>> {
        if let Some(t) = self.task_by_name(name)? {
            return Ok(Some(t));
        }
        let mut all = self.tasks(false)?;
        all.reverse();
        Ok(all
            .into_iter()
            .find(|t| t.name == name || t.old_names.iter().any(|o| o == name)))
    }

    /// The open review task for `source!id`.
    pub fn review_task(&self, source: &str, id: u64) -> Result<Option<TaskRec>> {
        Ok(self.tasks(true)?.into_iter().find(|t| {
            t.kind == "review"
                && t.review_source.as_deref() == Some(source)
                && t.review_id == Some(id)
        }))
    }

    /// Insert a task with its first workspace, in one transaction. Fails when an open task
    /// has the name.
    pub fn create_task(&mut self, t: &TaskRec, first: Option<NewWorkspace>) -> Result<()> {
        let tx = self.conn.transaction()?;
        let taken: i64 = tx.query_row(
            "select count(*) from tasks where name = ?1 and closed_at is null",
            [&t.name],
            |r| r.get(0),
        )?;
        if taken > 0 {
            bail!("`{}` is already an open task", t.name);
        }
        insert_task(&tx, t)?;
        if let Some(n) = first {
            insert_ws(&tx, &n)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Add a workspace to a task. Its name (and its agent's) is reserved in the same
    /// transaction: a taken name gets `-2`, `-3`, …. Returns the names used.
    pub fn add_workspace(&mut self, mut n: NewWorkspace) -> Result<NewWorkspace> {
        let tx = self.conn.transaction()?;
        let taken: Vec<String> = {
            let mut st =
                tx.prepare("select name from workspaces where task_id = ?1 and closed_at is null")?;
            let v = st
                .query_map([&n.ws.task_id], |r| r.get::<_, String>(0))?
                .collect::<Result<_, _>>()?;
            v
        };
        let name = free_name(&n.ws.name, &taken);
        if name != n.ws.name {
            // The folder and host names were derived from the wanted name: follow the rename.
            let old = n.ws.name.clone();
            n.ws.host = n.ws.host.replace(&old, &name);
            n.ws.path = rename_leaf(&n.ws.path, &old, &name);
            if let Some(b) = n.ws.local_branch.as_mut() {
                if b.ends_with(&format!("+{old}")) {
                    *b = format!("{}+{name}", b.trim_end_matches(&format!("+{old}")));
                }
            }
            n.ws.name = name.clone();
        }
        if let Some(a) = n.agent.as_mut() {
            a.name = name.clone();
        }
        insert_ws(&tx, &n)?;
        tx.commit()?;
        Ok(n)
    }

    pub fn workspaces(&self, task_id: &str, open_only: bool) -> Result<Vec<WorkspaceRec>> {
        let sql = format!(
            "select {WS_COLS} from workspaces where task_id = ?1 {} order by created_at",
            if open_only {
                "and closed_at is null"
            } else {
                ""
            }
        );
        let mut st = self.conn.prepare(&sql)?;
        let v = st.query_map([task_id], ws_row)?.collect::<Result<_, _>>()?;
        Ok(v)
    }

    /// The host session of the newest open workspace checked out at `path` on one of
    /// `machines` (this computer's machine ids: a cloud workspace can have the same path).
    /// The TUI's shell action: the snapshot may not have seen its agent yet.
    pub fn host_for_path(&self, path: &Path, machines: &[String]) -> Result<Option<String>> {
        let mut st = self.conn.prepare(
            "select host, machine_id from workspaces where path = ?1 and closed_at is null \
             order by created_at desc",
        )?;
        let rows = st
            .query_map([path.to_string_lossy()], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .find(|(_, m)| machines.contains(m))
            .map(|(h, _)| h))
    }

    pub fn all_open_workspaces(&self) -> Result<Vec<WorkspaceRec>> {
        let mut st = self.conn.prepare(&format!(
            "select {WS_COLS} from workspaces where closed_at is null order by created_at"
        ))?;
        let v = st.query_map([], ws_row)?.collect::<Result<_, _>>()?;
        Ok(v)
    }

    pub fn workspace(&self, id: &str) -> Result<Option<WorkspaceRec>> {
        Ok(self
            .conn
            .query_row(
                &format!("select {WS_COLS} from workspaces where id = ?1"),
                [id],
                ws_row,
            )
            .optional()?)
    }

    pub fn agents(&self, task_id: &str, open_only: bool) -> Result<Vec<AgentRec>> {
        let sql = format!(
            "select {AGENT_COLS} from agents where task_id = ?1 {} order by created_at",
            if open_only {
                "and closed_at is null"
            } else {
                ""
            }
        );
        let mut st = self.conn.prepare(&sql)?;
        let v = st
            .query_map([task_id], agent_row)?
            .collect::<Result<_, _>>()?;
        Ok(v)
    }

    pub fn all_open_agents(&self) -> Result<Vec<AgentRec>> {
        let mut st = self.conn.prepare(&format!(
            "select {AGENT_COLS} from agents where closed_at is null order by created_at"
        ))?;
        let v = st.query_map([], agent_row)?.collect::<Result<_, _>>()?;
        Ok(v)
    }

    /// The open agent of a workspace.
    pub fn agent_of(&self, workspace_id: &str) -> Result<Option<AgentRec>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "select {AGENT_COLS} from agents where workspace_id = ?1 and closed_at is null"
                ),
                [workspace_id],
                agent_row,
            )
            .optional()?)
    }

    pub fn terminals(&self, workspace_id: &str) -> Result<Vec<TerminalRec>> {
        let mut st = self.conn.prepare(&format!(
            "select {TERM_COLS} from terminals where workspace_id = ?1 and closed_at is null order by created_at"
        ))?;
        let v = st
            .query_map([workspace_id], term_row)?
            .collect::<Result<_, _>>()?;
        Ok(v)
    }

    pub fn all_open_terminals(&self) -> Result<Vec<TerminalRec>> {
        let mut st = self.conn.prepare(&format!(
            "select {TERM_COLS} from terminals where closed_at is null order by created_at"
        ))?;
        let v = st.query_map([], term_row)?.collect::<Result<_, _>>()?;
        Ok(v)
    }

    /// Reserve the next `term-N` (or `name`, made unique) in a workspace.
    pub fn add_terminal(
        &mut self,
        workspace_id: &str,
        name: Option<&str>,
        command: Option<&str>,
    ) -> Result<TerminalRec> {
        let tx = self.conn.transaction()?;
        let taken: Vec<String> = {
            let mut st = tx.prepare(
                "select name from terminals where workspace_id = ?1 and closed_at is null",
            )?;
            let v = st
                .query_map([workspace_id], |r| r.get::<_, String>(0))?
                .collect::<Result<_, _>>()?;
            v
        };
        let name = match name {
            Some(n) => free_name(n, &taken),
            None => next_terminal_name(&taken),
        };
        let t = TerminalRec {
            id: new_id("x"),
            workspace_id: workspace_id.to_string(),
            name,
            command: command.map(str::to_string),
            created_at: Utc::now(),
            closed_at: None,
        };
        insert_term(&tx, &t)?;
        tx.commit()?;
        Ok(t)
    }

    pub fn close_terminal(&self, id: &str) -> Result<()> {
        self.conn.execute(
            "update terminals set closed_at = ?1 where id = ?2",
            params![ms(Utc::now()), id],
        )?;
        Ok(())
    }

    pub fn close_agent(&self, id: &str) -> Result<()> {
        self.conn.execute(
            "update agents set closed_at = ?1 where id = ?2",
            params![ms(Utc::now()), id],
        )?;
        Ok(())
    }

    /// Close a workspace with its agent and terminals.
    pub fn close_workspace(&self, id: &str) -> Result<()> {
        let now = ms(Utc::now());
        self.conn.execute(
            "update workspaces set closed_at = ?1 where id = ?2 and closed_at is null",
            params![now, id],
        )?;
        self.conn.execute(
            "update agents set closed_at = ?1 where workspace_id = ?2 and closed_at is null",
            params![now, id],
        )?;
        self.conn.execute(
            "update terminals set closed_at = ?1 where workspace_id = ?2 and closed_at is null",
            params![now, id],
        )?;
        Ok(())
    }

    /// Undo of [`close_workspace`](Self::close_workspace) (a failed close transaction).
    pub fn reopen_workspace(&self, id: &str) -> Result<()> {
        let closed: Option<i64> = self
            .conn
            .query_row(
                "select closed_at from workspaces where id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let Some(at) = closed else { return Ok(()) };
        self.conn
            .execute("update workspaces set closed_at = null where id = ?1", [id])?;
        self.conn.execute(
            "update agents set closed_at = null where workspace_id = ?1 and closed_at = ?2",
            params![id, at],
        )?;
        self.conn.execute(
            "update terminals set closed_at = null where workspace_id = ?1 and closed_at = ?2",
            params![id, at],
        )?;
        Ok(())
    }

    /// Close a task and everything in it.
    pub fn close_task(&self, task_id: &str) -> Result<()> {
        for w in self.workspaces(task_id, true)? {
            self.close_workspace(&w.id)?;
        }
        self.conn.execute(
            "update tasks set closed_at = ?1 where id = ?2 and closed_at is null",
            params![ms(Utc::now()), task_id],
        )?;
        Ok(())
    }

    /// Reopen a closed task (its workspaces stay closed: `task reopen` makes a new one).
    pub fn reopen_task(&self, task_id: &str) -> Result<()> {
        let t = self
            .task_by_id(task_id)?
            .with_context(|| format!("no task {task_id}"))?;
        if self.task_by_name(&t.name)?.is_some_and(|o| o.id != t.id) {
            bail!("another open task is called `{}`", t.name);
        }
        self.conn
            .execute("update tasks set closed_at = null where id = ?1", [task_id])?;
        Ok(())
    }

    pub fn update_task_text(
        &self,
        task_id: &str,
        title: Option<&str>,
        context: Option<&str>,
    ) -> Result<()> {
        if let Some(t) = title {
            self.conn.execute(
                "update tasks set title = ?1 where id = ?2",
                params![t, task_id],
            )?;
        }
        if let Some(c) = context {
            self.conn.execute(
                "update tasks set context = ?1 where id = ?2",
                params![c, task_id],
            )?;
        }
        Ok(())
    }

    /// Fill a title only when none is set (the agent's harness title).
    pub fn set_title_if_empty(&self, task_id: &str, title: &str) -> Result<()> {
        self.conn.execute(
            "update tasks set title = ?1 where id = ?2 and (title is null or title = '')",
            params![title, task_id],
        )?;
        Ok(())
    }

    pub fn set_head(&self, task_id: &str, sha: &str) -> Result<()> {
        self.conn.execute(
            "update tasks set head_sha = ?1 where id = ?2",
            params![sha, task_id],
        )?;
        Ok(())
    }

    pub fn set_reviewed(&self, workspace_id: &str, sha: &str) -> Result<()> {
        self.conn.execute(
            "update workspaces set reviewed_sha = ?1 where id = ?2",
            params![sha, workspace_id],
        )?;
        Ok(())
    }

    pub fn set_conversation(&self, agent_id: &str, conversation: &str) -> Result<()> {
        self.conn.execute(
            "update agents set conversation_id = ?1 where id = ?2",
            params![conversation, agent_id],
        )?;
        Ok(())
    }

    pub fn set_agent_run(
        &self,
        agent_id: &str,
        model: Option<&str>,
        mode: Option<&str>,
        port: Option<u16>,
    ) -> Result<()> {
        if let Some(m) = model {
            self.conn.execute(
                "update agents set model = ?1 where id = ?2",
                params![m, agent_id],
            )?;
        }
        if let Some(m) = mode {
            self.conn.execute(
                "update agents set mode = ?1 where id = ?2",
                params![m, agent_id],
            )?;
        }
        if let Some(p) = port {
            self.conn.execute(
                "update agents set port = ?1 where id = ?2",
                params![p, agent_id],
            )?;
        }
        Ok(())
    }

    /// Mark an agent stopped or running again. `while_` is what it was waiting on when fleet
    /// stopped it by itself; a restart clears it.
    pub fn set_stopped(
        &self,
        agent_id: &str,
        stopped: bool,
        while_: Option<crate::model::Activity>,
    ) -> Result<()> {
        self.conn.execute(
            "update agents set stopped = ?1, stopped_while = ?2 where id = ?3",
            params![stopped as i64, while_.map(|w| w.key()), agent_id],
        )?;
        Ok(())
    }

    pub fn set_brief(&self, agent_id: &str, sha: &str) -> Result<()> {
        self.conn.execute(
            "update agents set brief_sha = ?1 where id = ?2",
            params![sha, agent_id],
        )?;
        Ok(())
    }

    /// Rename a task: its name (old names kept), its branch when given.
    pub fn rename_task(&self, task_id: &str, new: &str, new_branch: Option<&str>) -> Result<()> {
        let t = self
            .task_by_id(task_id)?
            .with_context(|| format!("no task {task_id}"))?;
        if self.task_by_name(new)?.is_some_and(|o| o.id != t.id) {
            bail!("`{new}` is already an open task");
        }
        let mut old = t.old_names.clone();
        old.push(t.name.clone());
        self.conn.execute(
            "update tasks set name = ?1, old_names = ?2, branch = ?3 where id = ?4",
            params![
                new,
                join_lines(&old),
                new_branch.map(str::to_string).or(t.branch),
                task_id
            ],
        )?;
        Ok(())
    }

    /// Move a workspace's folder (old path kept for symlink aliasing) and/or host / branch.
    pub fn move_workspace(
        &self,
        ws_id: &str,
        new_path: Option<&Path>,
        new_host: Option<&str>,
        new_branch: Option<&str>,
    ) -> Result<()> {
        let w = self
            .workspace(ws_id)?
            .with_context(|| format!("no workspace {ws_id}"))?;
        if let Some(p) = new_path {
            let mut old = w.old_paths.clone();
            // Renamed back to an old name: that path is the folder again, not an alias.
            old.retain(|o| o != p && o != &w.path);
            if w.path != p {
                old.push(w.path.clone());
            }
            self.conn.execute(
                "update workspaces set path = ?1, old_paths = ?2 where id = ?3",
                params![p.to_string_lossy(), paths_str(&old), ws_id],
            )?;
        }
        if let Some(h) = new_host {
            self.conn.execute(
                "update workspaces set host = ?1 where id = ?2",
                params![h, ws_id],
            )?;
        }
        if let Some(b) = new_branch {
            self.conn.execute(
                "update workspaces set local_branch = ?1 where id = ?2",
                params![b, ws_id],
            )?;
        }
        Ok(())
    }

    // ───────────────────────── project order ─────────────────────────

    /// Project pins and order (spec: views, "Project order is fleet state"). The first read
    /// imports the `projects` block of `views.json`, where they lived before.
    pub fn project_order(&self) -> Result<crate::views::Projects> {
        self.import_project_order(&crate::views::path())?;
        let mut st = self
            .conn
            .prepare("select name, pinned from project_order order by position, name")?;
        let mut p = crate::views::Projects::default();
        for r in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (name, pinned) = r?;
            if pinned != 0 {
                p.pinned.push(name.clone());
            }
            p.order.push(name);
        }
        Ok(p)
    }

    /// Replace the project pins and order.
    pub fn set_project_order(&mut self, p: &crate::views::Projects) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("delete from project_order", [])?;
        let mut names: Vec<&String> = p.order.iter().collect();
        for n in &p.pinned {
            if !names.contains(&n) {
                names.push(n);
            }
        }
        for (i, n) in names.iter().enumerate() {
            tx.execute(
                "insert into project_order (name, pinned, position) values (?1, ?2, ?3)",
                params![n, p.pinned.contains(n) as i64, i as i64],
            )?;
        }
        tx.execute(
            "insert or replace into settings (key, value) values ('projects_imported', '1')",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Once: take the order from an old `views.json`.
    fn import_project_order(&self, views: &Path) -> Result<()> {
        let done: Option<String> = self
            .conn
            .query_row(
                "select value from settings where key = 'projects_imported'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if done.is_some() {
            return Ok(());
        }
        let (v, err) = crate::views::load_from(views);
        if let Some(e) = err {
            // Unreadable now (half written, a bad edit): try again next time rather than
            // marking it imported and losing the pins and order for good.
            tracing::warn!("project order not imported yet: {e}");
            return Ok(());
        }
        let mut names: Vec<&String> = v.projects.order.iter().collect();
        for n in &v.projects.pinned {
            if !names.contains(&n) {
                names.push(n);
            }
        }
        for (i, n) in names.iter().enumerate() {
            self.conn.execute(
                "insert or ignore into project_order (name, pinned, position) values (?1, ?2, ?3)",
                params![n, v.projects.pinned.contains(n) as i64, i as i64],
            )?;
        }
        self.conn.execute(
            "insert or replace into settings (key, value) values ('projects_imported', '1')",
            [],
        )?;
        Ok(())
    }

    // ───────────────────────── pending ─────────────────────────

    pub fn add_pending(
        &self,
        record_id: &str,
        machine_id: &str,
        kind: &str,
        args: &str,
    ) -> Result<()> {
        self.conn.execute(
            "insert into pending (id, record_id, machine_id, kind, args, attempts, created_at) values (?1,?2,?3,?4,?5,0,?6)",
            params![new_id("p"), record_id, machine_id, kind, args, ms(Utc::now())],
        )?;
        Ok(())
    }

    pub fn pending(&self) -> Result<Vec<PendingRec>> {
        let mut st = self.conn.prepare(
            "select id, record_id, machine_id, kind, args, attempts, last_error, created_at from pending order by created_at",
        )?;
        let v = st
            .query_map([], |r| {
                Ok(PendingRec {
                    id: r.get(0)?,
                    record_id: r.get(1)?,
                    machine_id: r.get(2)?,
                    kind: r.get(3)?,
                    args: r.get(4)?,
                    attempts: r.get(5)?,
                    last_error: r.get(6)?,
                    created_at: from_ms(r.get(7)?),
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(v)
    }

    /// A step that failed [`PENDING_MAX_ATTEMPTS`] times is no longer retried by itself: it
    /// stays, shown with its error, until the user renames (or closes) again.
    pub fn pending_failed(&self, id: &str, err: &str) -> Result<()> {
        self.conn.execute(
            "update pending set attempts = attempts + 1, last_error = ?1 where id = ?2",
            params![err, id],
        )?;
        Ok(())
    }

    pub fn pending_done(&self, id: &str) -> Result<()> {
        self.conn
            .execute("delete from pending where id = ?1", [id])?;
        Ok(())
    }

    // ───────────────────────── flattened view ─────────────────────────

    /// One [`Task`] per open workspace of an open task.
    pub fn open_tasks(&self) -> Result<Vec<Task>> {
        let tasks = self.tasks(true)?;
        let agents = self.all_open_agents()?;
        let mut out = vec![];
        for t in &tasks {
            for w in self.workspaces(&t.id, true)? {
                let a = agents.iter().find(|a| a.workspace_id == w.id);
                out.push(flatten(t, &w, a));
            }
        }
        Ok(out)
    }

    /// Open workspaces on this computer. Local-path logic (gc, close, discovery) uses these:
    /// a remote workspace's path is a path on its machine.
    pub fn local_tasks(&self) -> Result<Vec<Task>> {
        Ok(self
            .open_tasks()?
            .into_iter()
            .filter(|t| !t.is_remote())
            .collect())
    }

    /// The first open workspace of the open task `name` (the one with an agent first).
    pub fn get(&self, name: &str) -> Result<Option<Task>> {
        let mut v: Vec<Task> = self
            .open_tasks()?
            .into_iter()
            .filter(|t| t.slug == name)
            .collect();
        v.sort_by_key(|t| t.agent_id.is_none());
        Ok(v.into_iter().next())
    }

    /// The open workspace at `task/workspace`.
    pub fn get_workspace(&self, task: &str, ws: &str) -> Result<Option<Task>> {
        Ok(self
            .open_tasks()?
            .into_iter()
            .find(|t| t.slug == task && t.workspace == ws))
    }

    pub fn find_review(&self, source: &str, id: u64) -> Result<Option<Task>> {
        Ok(self.open_tasks()?.into_iter().find(|t| {
            t.kind == "review"
                && t.review_source.as_deref() == Some(source)
                && t.review_id == Some(id)
        }))
    }

    /// Close the workspace behind a flattened [`Task`]; the task stays open (parked when it
    /// was the last one).
    pub fn close(&self, workspace_id: &str) -> Result<()> {
        self.close_workspace(workspace_id)
    }

    /// Undo of [`close`](Self::close).
    pub fn reopen(&self, workspace_id: &str) -> Result<()> {
        self.reopen_workspace(workspace_id)
    }

    /// Open workspaces whose current path, or any old (pre-rename) path, is `path`. Paths
    /// are compared canonicalised (registry rows keep `/tmp/...` as written).
    pub fn tasks_for_path(&self, path: &Path) -> Result<Vec<Task>> {
        let want = crate::procs::canon(path);
        Ok(self
            .local_tasks()?
            .into_iter()
            .filter(|t| {
                crate::procs::canon(&t.path) == want
                    || t.path == path
                    || t.old_paths
                        .iter()
                        .any(|o| o == path || crate::procs::canon(o) == want)
            })
            .collect())
    }

    /// Compat: insert one flattened row as a task (created when missing) with one
    /// workspace, its agent and `term-1`. Tests and old call sites.
    pub fn insert(&mut self, t: &Task) -> Result<()> {
        let task_id = match self.task_by_name(&t.slug)? {
            Some(x) => x.id,
            None => {
                let rec = TaskRec {
                    id: if t.task_id.is_empty() {
                        new_id("t")
                    } else {
                        t.task_id.clone()
                    },
                    name: t.slug.clone(),
                    old_names: vec![],
                    project: t.repo.clone(),
                    kind: t.kind.clone(),
                    branch: t.branch.clone(),
                    base: None,
                    title: None,
                    prompt: t.first_prompt.clone(),
                    context: None,
                    preset: t.task.clone(),
                    machine: t.machine.clone(),
                    review_source: t.review_source.clone(),
                    review_id: t.review_id,
                    head_sha: t.head_sha.clone(),
                    created_at: t.created_at,
                    closed_at: None,
                };
                self.create_task(&rec, None)?;
                rec.id
            }
        };
        let ws_id = if t.workspace_id.is_empty() {
            new_id("w")
        } else {
            t.workspace_id.clone()
        };
        let name = if t.workspace.is_empty() {
            if t.agent.is_empty() {
                "me".to_string()
            } else {
                t.agent.clone()
            }
        } else {
            t.workspace.clone()
        };
        let ws = WorkspaceRec {
            id: ws_id.clone(),
            task_id: task_id.clone(),
            name: name.clone(),
            machine: t.machine.clone(),
            machine_id: t.machine_id.clone(),
            machine_name: if t.is_remote() {
                t.machine_id.clone()
            } else {
                t.machine.clone()
            },
            path: t.path.clone(),
            old_paths: t.old_paths.clone(),
            local_branch: t.local_branch.clone().or_else(|| t.branch.clone()),
            host: t.tmux_session.clone(),
            layout: t.layout,
            reviewed_sha: t.head_sha.clone(),
            created_at: t.created_at,
            closed_at: None,
        };
        let agent = (!t.agent.is_empty()).then(|| AgentRec {
            id: t.agent_id.clone().unwrap_or_else(|| new_id("a")),
            task_id: task_id.clone(),
            workspace_id: ws_id.clone(),
            name: name.clone(),
            harness: t.agent.clone(),
            profile: t.agent.clone(),
            model: None,
            mode: t.mode.clone(),
            conversation_id: None,
            port: t.port,
            prompt: t.first_prompt.clone(),
            brief_sha: None,
            stopped: false,
            stopped_while: None,
            created_at: t.created_at,
            closed_at: None,
        });
        let term = TerminalRec {
            id: new_id("x"),
            workspace_id: ws_id,
            name: "term-1".into(),
            command: None,
            created_at: t.created_at,
            closed_at: None,
        };
        self.add_workspace(NewWorkspace {
            ws,
            agent,
            terminals: vec![term],
        })?;
        Ok(())
    }
}

/// `…/fix-a+claude` when the leaf is `fix-a+claude`, renaming the workspace part.
fn rename_leaf(p: &Path, old: &str, new: &str) -> PathBuf {
    match p.file_name().map(|f| f.to_string_lossy().into_owned()) {
        Some(leaf) if leaf.ends_with(old) => p.with_file_name(format!(
            "{}{new}",
            leaf.strip_suffix(old).unwrap_or_default()
        )),
        _ => p.to_path_buf(),
    }
}

pub fn flatten(t: &TaskRec, w: &WorkspaceRec, a: Option<&AgentRec>) -> Task {
    Task {
        slug: t.name.clone(),
        kind: t.kind.clone(),
        repo: t.project.clone(),
        branch: t.branch.clone(),
        path: w.path.clone(),
        old_paths: w.old_paths.clone(),
        tmux_session: w.host.clone(),
        port: a.and_then(|a| a.port),
        agent: a.map(|a| a.profile.clone()).unwrap_or_default(),
        mode: a.and_then(|a| a.mode.clone()),
        task: t.preset.clone(),
        review_source: t.review_source.clone(),
        review_id: t.review_id,
        head_sha: w.reviewed_sha.clone().or_else(|| t.head_sha.clone()),
        first_prompt: a
            .and_then(|a| a.prompt.clone())
            .or_else(|| t.prompt.clone()),
        created_at: w.created_at,
        closed_at: w.closed_at,
        machine: w.machine.clone(),
        machine_id: w.machine_id.clone(),
        machine_name: w.machine_name.clone(),
        task_id: t.id.clone(),
        workspace_id: w.id.clone(),
        workspace: w.name.clone(),
        agent_id: a.map(|a| a.id.clone()),
        layout: w.layout,
        local_branch: w.local_branch.clone(),
    }
}

fn insert_task(c: &Connection, t: &TaskRec) -> Result<()> {
    c.execute(
        &format!("insert into tasks ({TASK_COLS}) values (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)"),
        params![
            t.id,
            t.name,
            join_lines(&t.old_names),
            t.project,
            t.kind,
            t.branch,
            t.base,
            t.title,
            t.prompt,
            t.context,
            t.preset,
            t.machine,
            t.review_source,
            t.review_id,
            t.head_sha,
            ms(t.created_at),
            t.closed_at.map(ms),
        ],
    )?;
    Ok(())
}

fn insert_ws(c: &Connection, n: &NewWorkspace) -> Result<()> {
    let w = &n.ws;
    c.execute(
        &format!("insert into workspaces ({WS_COLS}) values (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)"),
        params![
            w.id,
            w.task_id,
            w.name,
            w.machine,
            w.machine_id,
            w.machine_name,
            w.path.to_string_lossy(),
            paths_str(&w.old_paths),
            w.local_branch,
            w.host,
            w.layout.as_str(),
            w.reviewed_sha,
            ms(w.created_at),
            w.closed_at.map(ms),
        ],
    )?;
    if let Some(a) = &n.agent {
        insert_agent(c, a)?;
    }
    for t in &n.terminals {
        insert_term(c, t)?;
    }
    Ok(())
}

fn insert_agent(c: &Connection, a: &AgentRec) -> Result<()> {
    c.execute(
        &format!("insert into agents ({AGENT_COLS}) values (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)"),
        params![
            a.id,
            a.task_id,
            a.workspace_id,
            a.name,
            a.harness,
            a.profile,
            a.model,
            a.mode,
            a.conversation_id,
            a.port,
            a.prompt,
            a.brief_sha,
            a.stopped as i64,
            ms(a.created_at),
            a.closed_at.map(ms),
            a.stopped_while.map(|w| w.key()),
        ],
    )?;
    Ok(())
}

fn insert_term(c: &Connection, t: &TerminalRec) -> Result<()> {
    c.execute(
        &format!("insert into terminals ({TERM_COLS}) values (?1,?2,?3,?4,?5,?6)"),
        params![
            t.id,
            t.workspace_id,
            t.name,
            t.command,
            ms(t.created_at),
            t.closed_at.map(ms),
        ],
    )?;
    Ok(())
}

fn table_exists(c: &Connection, name: &str) -> Result<bool> {
    Ok(c.query_row(
        "select count(*) from sqlite_master where type = 'table' and name = ?1",
        [name],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

fn has_column(c: &Connection, table: &str, col: &str) -> Result<bool> {
    Ok(c.query_row(
        &format!("select count(*) from pragma_table_info('{table}') where name = '{col}'"),
        [],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// Stop a running server of another version: it would keep writing the 0.3 table.
fn stop_old_server() {
    let Some(d) = crate::server::discovery::read() else {
        return;
    };
    if d.version == env!("CARGO_PKG_VERSION") || d.pid == std::process::id() {
        return;
    }
    // SAFETY: plain kill(2) on a pid read from our own discovery file.
    unsafe {
        libc::kill(d.pid as i32, libc::SIGTERM);
    }
}

/// Move a 0.3 registry (one `task` table) to the 0.4 tables, once (spec: tasks, "Registry
/// migration"): back up the file, convert every row in one transaction, rename the old table
/// `task_v03`, set `user_version`.
fn migrate(conn: &Connection, path: &Path) -> Result<()> {
    let old = table_exists(conn, "task")? && has_column(conn, "task", "slug")?;
    if old {
        stop_old_server();
        let bak = path.with_file_name(format!(
            "{}.bak-0.3",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
        if !bak.exists() {
            conn.execute("vacuum into ?1", [bak.to_string_lossy()])
                .with_context(|| format!("backing up the registry to {}", bak.display()))?;
        }
    }
    conn.execute_batch("begin immediate;")?;
    let r = (|| -> Result<()> {
        conn.execute_batch(SCHEMA)?;
        if old {
            for col in ["agent", "task", "machine", "machine_id"] {
                if !has_column(conn, "task", col)? {
                    let def = match col {
                        "agent" => "text not null default 'opencode'",
                        "task" => "text",
                        _ => "text not null default 'laptop'",
                    };
                    conn.execute_batch(&format!("alter table task add column {col} {def};"))?;
                }
            }
            migrate_rows(conn)?;
            conn.execute_batch("alter table task rename to task_v03;")?;
        }
        conn.execute_batch(&format!("pragma user_version = {USER_VERSION};"))?;
        Ok(())
    })();
    match r {
        Ok(()) => {
            conn.execute_batch("commit;")?;
            Ok(())
        }
        Err(e) => {
            conn.execute_batch("rollback;").ok();
            Err(e.context("migrating the registry to 0.4"))
        }
    }
}

fn migrate_rows(conn: &Connection) -> Result<()> {
    let mut st = conn.prepare(
        "select slug, kind, repo, branch, path, old_paths, tmux_session, port, agent, mode, task, \
         review_source, review_id, head_sha, first_prompt, created_at, closed_at, machine, machine_id from task",
    )?;
    struct Old {
        slug: String,
        kind: String,
        repo: String,
        branch: Option<String>,
        path: String,
        old_paths: String,
        session: String,
        port: Option<u16>,
        agent: String,
        mode: Option<String>,
        preset: Option<String>,
        review_source: Option<String>,
        review_id: Option<u64>,
        head_sha: Option<String>,
        first_prompt: Option<String>,
        created_at: i64,
        closed_at: Option<i64>,
        machine: String,
        machine_id: String,
    }
    let rows: Vec<Old> = st
        .query_map([], |r| {
            Ok(Old {
                slug: r.get(0)?,
                kind: r.get(1)?,
                repo: r.get(2)?,
                branch: r.get(3)?,
                path: r.get(4)?,
                old_paths: r.get(5)?,
                session: r.get(6)?,
                port: r.get(7)?,
                agent: r.get(8)?,
                mode: r.get(9)?,
                preset: r.get(10)?,
                review_source: r.get(11)?,
                review_id: r.get(12)?,
                head_sha: r.get(13)?,
                first_prompt: r.get(14)?,
                created_at: r.get(15)?,
                closed_at: r.get(16)?,
                machine: r.get(17)?,
                machine_id: r.get(18)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    for o in rows {
        let task_id = new_id("t");
        let ws_id = new_id("w");
        let created = from_ms(o.created_at);
        let closed = from_ms_opt(o.closed_at);
        // `agent` held the agent profile name (`opencode` by default). Its harness is
        // resolved from config where it is needed; the shipped profiles are named after
        // their harness.
        let (harness, profile) = (o.agent.clone(), o.agent.clone());
        insert_task(
            conn,
            &TaskRec {
                id: task_id.clone(),
                name: o.slug.clone(),
                old_names: vec![],
                project: o.repo,
                kind: o.kind,
                branch: o.branch.clone(),
                base: None,
                title: None,
                prompt: o.first_prompt.clone(),
                context: None,
                preset: o.preset,
                machine: o.machine.clone(),
                review_source: o.review_source,
                review_id: o.review_id,
                head_sha: o.head_sha.clone(),
                created_at: created,
                closed_at: closed,
            },
        )?;
        insert_ws(
            conn,
            &NewWorkspace {
                ws: WorkspaceRec {
                    id: ws_id.clone(),
                    task_id: task_id.clone(),
                    name: o.agent.clone(),
                    machine_name: if o.machine_id == o.machine {
                        o.machine.clone()
                    } else {
                        crate::machines::remote::machine_name(&o.machine, &o.slug)
                    },
                    machine: o.machine,
                    machine_id: o.machine_id,
                    path: PathBuf::from(o.path),
                    old_paths: split_lines(o.old_paths)
                        .into_iter()
                        .map(PathBuf::from)
                        .collect(),
                    local_branch: o.branch,
                    host: o.session,
                    layout: Layout::Panes,
                    reviewed_sha: o.head_sha,
                    created_at: created,
                    closed_at: closed,
                },
                agent: Some(AgentRec {
                    id: new_id("a"),
                    task_id,
                    workspace_id: ws_id.clone(),
                    name: o.agent,
                    harness,
                    profile,
                    model: None,
                    mode: o.mode,
                    conversation_id: None,
                    port: o.port,
                    prompt: o.first_prompt,
                    brief_sha: None,
                    stopped: false,
                    stopped_while: None,
                    created_at: created,
                    closed_at: closed,
                }),
                terminals: vec![TerminalRec {
                    id: new_id("x"),
                    workspace_id: ws_id,
                    name: "term-1".into(),
                    command: None,
                    created_at: created,
                    closed_at: closed,
                }],
            },
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pending_step_stops_retrying_after_three_failures() {
        let dir = tmp("pending-stuck");
        let reg = Registry::open_at(&dir.join("fleet.db")).unwrap();
        reg.add_pending("w_1", "m_1", "rename", "{}").unwrap();
        let id = reg.pending().unwrap()[0].id.clone();
        assert_eq!(reg.pending().unwrap()[0].label(), "rename");
        reg.pending_failed(&id, "target exists").unwrap();
        let p = &reg.pending().unwrap()[0];
        assert!(!p.stuck());
        assert_eq!(p.label(), "rename (retrying: target exists)");
        reg.pending_failed(&id, "target exists").unwrap();
        reg.pending_failed(&id, "target exists").unwrap();
        let p = &reg.pending().unwrap()[0];
        assert!(p.stuck());
        assert_eq!(
            p.label(),
            "rename failed 3 times: target exists; rename again to retry"
        );
        std::fs::remove_dir_all(dir).ok();
    }

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fleet-reg-{}-{name}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn flat(slug: &str, machine: &str, machine_id: &str, path: &str) -> Task {
        Task {
            slug: slug.into(),
            repo: "svc".into(),
            branch: Some(crate::slug::branch_for(slug)),
            path: path.into(),
            tmux_session: slug.into(),
            port: Some(4096),
            agent: "opencode".into(),
            mode: Some("plan".into()),
            first_prompt: Some("do it".into()),
            machine: machine.into(),
            machine_id: machine_id.into(),
            ..Default::default()
        }
    }

    #[test]
    fn roundtrip_close_reopen() {
        let dir = tmp("rt");
        let mut r = Registry::open_at(&dir.join("t.db")).unwrap();
        r.insert(&flat("wip-abcd", "laptop", "laptop", "/w/wip-abcd"))
            .unwrap();
        r.insert(&flat(
            "feat-b",
            "instabox",
            "box_1",
            "/data/home/src/wt/feat-b",
        ))
        .unwrap();
        assert_eq!(r.open_tasks().unwrap().len(), 2);
        let local: Vec<String> = r
            .local_tasks()
            .unwrap()
            .into_iter()
            .map(|t| t.slug)
            .collect();
        assert_eq!(local, vec!["wip-abcd"]);
        let b = r.get("feat-b").unwrap().unwrap();
        assert!(b.is_remote());
        assert_eq!(b.workspace, "opencode");
        assert_eq!(b.address(), "feat-b/opencode");
        let t = r.get("wip-abcd").unwrap().unwrap();
        assert_eq!(r.tasks_for_path(Path::new("/w/wip-abcd")).unwrap().len(), 1);
        assert_eq!(r.terminals(&t.workspace_id).unwrap()[0].name, "term-1");
        r.close(&t.workspace_id).unwrap();
        assert!(r.get("wip-abcd").unwrap().is_none());
        // The task is parked, not closed.
        assert!(r.task_by_name("wip-abcd").unwrap().is_some());
        r.reopen(&t.workspace_id).unwrap();
        assert_eq!(r.get("wip-abcd").unwrap().unwrap().port, Some(4096));
        assert_eq!(r.terminals(&t.workspace_id).unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn stopped_while_is_added_in_place_and_kept() {
        let dir = tmp("stopped-while");
        let path = dir.join("t.db");
        {
            // A 0.4 registry written before the column existed.
            let mut r = Registry::open_at(&path).unwrap();
            r.insert(&flat("fix-a", "laptop", "laptop", "/w/fix-a"))
                .unwrap();
            r.conn
                .execute_batch("alter table agents drop column stopped_while;")
                .unwrap();
            assert!(!has_column(&r.conn, "agents", "stopped_while").unwrap());
        }
        let r = Registry::open_at(&path).unwrap();
        let t = r.task_by_name("fix-a").unwrap().unwrap();
        let ws = &r.workspaces(&t.id, true).unwrap()[0];
        let a = r.agent_of(&ws.id).unwrap().unwrap();
        assert_eq!(a.stopped_while, None);
        r.set_stopped(&a.id, true, Some(crate::model::Activity::WaitPlan))
            .unwrap();
        let a = r.agent_of(&ws.id).unwrap().unwrap();
        assert!(a.stopped);
        assert_eq!(a.stopped_while, Some(crate::model::Activity::WaitPlan));
        r.set_stopped(&a.id, false, None).unwrap();
        assert_eq!(r.agent_of(&ws.id).unwrap().unwrap().stopped_while, None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn names_are_reserved_per_task() {
        let dir = tmp("names");
        let mut r = Registry::open_at(&dir.join("t.db")).unwrap();
        r.insert(&flat("fix-a", "laptop", "laptop", "/w/fix-a"))
            .unwrap();
        let t = r.task_by_name("fix-a").unwrap().unwrap();
        let mk = |name: &str| NewWorkspace {
            ws: WorkspaceRec {
                id: new_id("w"),
                task_id: t.id.clone(),
                name: name.into(),
                machine: "laptop".into(),
                machine_id: "laptop".into(),
                machine_name: "laptop".into(),
                path: format!("/w/fix-a+{name}").into(),
                old_paths: vec![],
                local_branch: Some(format!("fix/a+{name}")),
                host: format!("fix-a+{name}"),
                layout: Layout::Windows,
                reviewed_sha: None,
                created_at: Utc::now(),
                closed_at: None,
            },
            agent: None,
            terminals: vec![],
        };
        let a = r.add_workspace(mk("claude")).unwrap();
        let b = r.add_workspace(mk("claude")).unwrap();
        assert_eq!(a.ws.name, "claude");
        assert_eq!(b.ws.name, "claude-2");
        assert_eq!(b.ws.path, PathBuf::from("/w/fix-a+claude-2"));
        assert_eq!(b.ws.host, "fix-a+claude-2");
        assert_eq!(b.ws.local_branch.as_deref(), Some("fix/a+claude-2"));
        let t1 = r.add_terminal(&a.ws.id, None, None).unwrap();
        let t2 = r.add_terminal(&a.ws.id, None, None).unwrap();
        assert_eq!((t1.name.as_str(), t2.name.as_str()), ("term-1", "term-2"));
        // The shell action finds a workspace's host session by its folder.
        let here = ["laptop".to_string()];
        let p2 = Path::new("/w/fix-a+claude-2");
        assert_eq!(
            r.host_for_path(p2, &here).unwrap(),
            Some("fix-a+claude-2".to_string())
        );
        assert_eq!(r.host_for_path(Path::new("/w/nope"), &here).unwrap(), None);
        // Another machine's workspace at the same path is not this computer's.
        assert_eq!(r.host_for_path(p2, &["box_1".to_string()]).unwrap(), None);
        r.close_workspace(&b.ws.id).unwrap();
        assert_eq!(r.host_for_path(p2, &here).unwrap(), None);
        // A taken task name is refused.
        let dup = TaskRec {
            id: new_id("t"),
            name: "fix-a".into(),
            ..t.clone()
        };
        assert!(r.create_task(&dup, None).is_err());
        // After close the name is free; the new task gets a new id.
        r.close_task(&t.id).unwrap();
        r.create_task(&dup, None).unwrap();
        assert_ne!(r.task_by_name("fix-a").unwrap().unwrap().id, t.id);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn project_order_imports_views_json_once() {
        let dir = tmp("proj");
        let mut r = Registry::open_at(&dir.join("t.db")).unwrap();
        let views = dir.join("views.json");
        std::fs::write(
            &views,
            r#"{"projects":{"order":["b","a"],"pinned":["monid"]}}"#,
        )
        .unwrap();
        r.import_project_order(&views).unwrap();
        let p = r.project_order().unwrap();
        assert_eq!(p.order, vec!["b", "a", "monid"]);
        assert_eq!(p.pinned, vec!["monid"]);
        // Later edits win; the file is never read again.
        r.set_project_order(&crate::views::Projects {
            order: vec!["a".into()],
            pinned: vec![],
        })
        .unwrap();
        r.import_project_order(&views).unwrap();
        assert_eq!(r.project_order().unwrap().order, vec!["a"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn project_order_waits_for_a_readable_views_json() {
        let dir = tmp("proj-bad");
        let r = Registry::open_at(&dir.join("t.db")).unwrap();
        let views = dir.join("views.json");
        std::fs::write(&views, r#"{"projects":{"order":["b""#).unwrap();
        // (`project_order()` would import the real views.json: read the table itself.)
        let rows = |r: &Registry| -> Vec<(String, i64)> {
            let mut st = r
                .conn
                .prepare("select name, pinned from project_order")
                .unwrap();
            st.query_map([], |x| Ok((x.get(0)?, x.get(1)?)))
                .unwrap()
                .map(|x| x.unwrap())
                .collect()
        };
        r.import_project_order(&views).unwrap();
        assert!(rows(&r).is_empty());
        // Fixed later: imported then.
        std::fs::write(&views, r#"{"projects":{"order":["b"],"pinned":["b"]}}"#).unwrap();
        r.import_project_order(&views).unwrap();
        assert_eq!(rows(&r), vec![("b".to_string(), 1)]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rename_keeps_id_and_old_name() {
        let dir = tmp("ren");
        let mut r = Registry::open_at(&dir.join("t.db")).unwrap();
        r.insert(&flat("wip-x", "laptop", "laptop", "/w/wip-x"))
            .unwrap();
        let t = r.task_by_name("wip-x").unwrap().unwrap();
        r.rename_task(&t.id, "fix-limit", Some("fix/limit"))
            .unwrap();
        let n = r.task_by_name("fix-limit").unwrap().unwrap();
        assert_eq!(n.id, t.id);
        assert_eq!(n.old_names, vec!["wip-x"]);
        assert_eq!(n.branch.as_deref(), Some("fix/limit"));
        assert_eq!(r.task_by_any_name("wip-x").unwrap().unwrap().id, t.id);
        let w = r.workspaces(&t.id, true).unwrap().remove(0);
        r.move_workspace(
            &w.id,
            Some(Path::new("/w/fix-limit")),
            Some("fix-limit"),
            None,
        )
        .unwrap();
        let f = r.get("fix-limit").unwrap().unwrap();
        assert_eq!(f.old_paths, vec![PathBuf::from("/w/wip-x")]);
        assert_eq!(f.tmux_session, "fix-limit");
        assert_eq!(r.tasks_for_path(Path::new("/w/wip-x")).unwrap().len(), 1);
        // Renamed back: the old path is the folder again, the other one an alias.
        r.move_workspace(&w.id, Some(Path::new("/w/wip-x")), None, None)
            .unwrap();
        let w = r.workspace(&w.id).unwrap().unwrap();
        assert_eq!(w.path, PathBuf::from("/w/wip-x"));
        assert_eq!(w.old_paths, vec![PathBuf::from("/w/fix-limit")]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migrates_a_03_registry_once() {
        let dir = tmp("mig");
        let p = dir.join("fleet.db");
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch(
                "create table task (slug text primary key, kind text not null, repo text not null, branch text, path text not null, old_paths text not null default '', tmux_session text not null, port integer, agent text not null default 'opencode', mode text, task text, review_source text, review_id integer, head_sha text, first_prompt text, created_at integer not null, closed_at integer, machine text not null default 'laptop', machine_id text not null default 'laptop');
                 insert into task (slug, kind, repo, branch, path, tmux_session, port, agent, mode, created_at) values ('fix-a','start','svc','fix/a','/w/fix-a','fix-a',4100,'opencode','plan',1000);
                 insert into task (slug, kind, repo, branch, path, tmux_session, created_at, closed_at, machine, machine_id) values ('old','start','svc','old','/w/old','old',900,950,'instabox','box_1');",
            )
            .unwrap();
        }
        let r = Registry::open_at(&p).unwrap();
        assert!(dir.join("fleet.db.bak-0.3").exists());
        let open = r.open_tasks().unwrap();
        assert_eq!(open.len(), 1);
        let t = &open[0];
        assert_eq!(t.address(), "fix-a/opencode");
        assert_eq!(t.layout, Layout::Panes);
        assert_eq!(t.tmux_session, "fix-a");
        assert_eq!(t.port, Some(4100));
        assert_eq!(t.agent_target(), "fix-a:1.1");
        assert_eq!(r.terminals(&t.workspace_id).unwrap()[0].name, "term-1");
        assert_eq!(r.tasks(false).unwrap().len(), 2);
        drop(r);
        // Opening again changes nothing.
        let r = Registry::open_at(&p).unwrap();
        assert_eq!(r.tasks(false).unwrap().len(), 2);
        let c = Connection::open(&p).unwrap();
        assert!(table_exists(&c, "task_v03").unwrap());
        assert!(!table_exists(&c, "task").unwrap());
        let v: i64 = c
            .query_row("pragma user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, USER_VERSION);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn free_names() {
        assert_eq!(free_name("a", &[]), "a");
        assert_eq!(free_name("a", &["a".into(), "a-2".into()]), "a-3");
        assert_eq!(next_terminal_name(&["term-1".into()]), "term-2");
    }
}
