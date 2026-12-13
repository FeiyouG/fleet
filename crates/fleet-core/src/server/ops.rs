//! Write routes (spec: server, "Write routes"): every change a client asks the server for. Each
//! runs on a fresh in-process snapshot through the same `cmd` functions the CLI and the TUI
//! call, then makes the server tick so every client sees the result in the next `changed`
//! event. Errors are `application/problem+json`.
//!
//! ```text
//! GET   /v1/config                             -> ConfigInfo (what the dialogs offer)
//! GET   /v1/choices?project&agent              -> modes and models of an agent in a project
//! POST  /v1/tasks                  NewTask     -> 201 Created     (Idempotency-Key)
//! PATCH /v1/tasks/{name}           TaskPatch   -> TaskRef         (rename, title, context)
//! POST  /v1/tasks/{name}/agents    AgentAdd    -> 201 AddressRef  (Idempotency-Key)
//! POST  /v1/review-agents          ReviewStart -> Message
//! POST  /v1/addresses/{addr}/terminals TermAdd -> 201 AddressRef  (Idempotency-Key)
//! POST  /v1/addresses/{addr}/messages  Send    -> 204
//! POST  /v1/addresses/{addr}/stop              -> 204
//! POST  /v1/addresses/{addr}/restart   Restart -> 204
//! PUT   /v1/addresses/{addr}/model     ModelSet-> 204
//! GET   /v1/addresses/{addr}/models            -> [string]
//! POST  /v1/addresses/{addr}/push              -> Message
//! POST  /v1/addresses/{addr}/pull      Pull    -> 204
//! GET   /v1/addresses/{addr}/changes           -> [FileDiff]
//! POST  /v1/addresses/{addr}/close-plans Force -> AddrClosePlan  (apply: /v1/plans/{id}/apply)
//! POST  /v1/close-plans            CloseTarget -> ClosePlanView  (a worktree path or cloud task)
//! POST  /v1/gc-plans                           -> GcPlanView
//! POST  /v1/plans/{id}/apply                   -> Message (404 unknown or expired, 409 applied)
//! POST  /v1/machines/{name}/{verb}             -> Message
//! PUT   /v1/projects               Projects    -> 204
//! PATCH /v1/projects/{name}        ProjectPatch-> 204
//! ```
//!
//! `{addr}` is a fleet address and may contain `/` (`fix-a/opencode/term-2`): the route's
//! last segment is the verb.

use super::api::problem;
use super::State;
use crate::address::Address;
use crate::cmd::{self, close, close_addr, gc, machine, remote_task, review, task};
use crate::snapshot::Engine;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path as AxPath, Query, State as AxState};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ───────────────────────── errors ─────────────────────────

/// A failed operation: its HTTP status, a short title and the full reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub status: StatusCode,
    pub title: &'static str,
    pub detail: String,
}

impl Problem {
    pub fn new(status: StatusCode, title: &'static str, detail: impl Into<String>) -> Self {
        Self {
            status,
            title,
            detail: detail.into(),
        }
    }
    pub fn bad(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad request", detail)
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        problem(self.status, self.title, self.detail)
    }
}

/// What a fleet error means for the client: `404` when the thing it names does not exist,
/// `409` when it conflicts with what exists, `422` when fleet understood and refused or could
/// not do it (a guard rail, a git or machine failure). Never `500` for a fleet error: that is
/// for a server bug.
pub fn classify(e: &anyhow::Error) -> Problem {
    let detail = format!("{e:#}");
    let l = detail.to_lowercase();
    let (status, title) = if [
        "no task",
        "no open task",
        "no workspace",
        "no agent",
        "no terminal",
        "not found",
        "no such",
        "unknown ",
        "is not in config",
        "no longer an open task",
        "no machine",
    ]
    .iter()
    .any(|k| l.contains(k))
    {
        (StatusCode::NOT_FOUND, "not found")
    } else if l.contains("already") {
        (StatusCode::CONFLICT, "conflict")
    } else {
        (StatusCode::UNPROCESSABLE_ENTITY, "refused")
    };
    Problem::new(status, title, detail)
}

type Res<T> = Result<T, Problem>;

fn ok_or<T>(r: anyhow::Result<T>) -> Res<T> {
    r.map_err(|e| classify(&e))
}

fn some(s: Option<String>) -> Option<String> {
    s.filter(|v| !v.trim().is_empty())
}

fn addr(a: &str) -> Res<Address> {
    Address::parse(a).map_err(|e| Problem::bad(format!("{e:#}")))
}

/// The Engine a write acts with: the server's config, no merged lookups (a fresh snapshot,
/// never what the server last served).
fn engine(st: &State) -> Engine {
    Engine::new(st.engine().config.clone()).merged_lookups(false)
}

/// After a change: tick now so every client sees it.
fn changed(st: &Arc<State>, machines: bool) {
    let st = st.clone();
    tokio::spawn(async move {
        if machines {
            st.engine().refresh_machines().await;
        }
        st.wake.notify_one();
    });
}

fn json_body<T>(b: Result<Json<T>, JsonRejection>) -> Res<T> {
    b.map(|Json(v)| v).map_err(|e| Problem::bad(e.body_text()))
}

// ───────────────────────── plans and idempotency ─────────────────────────

const KEEP: Duration = Duration::from_secs(600);

/// A plan shown to a user, kept until they confirm it (applied at most once).
pub enum Plan {
    Close {
        plan: Box<close::ClosePlan>,
        force: bool,
    },
    CloseRemote {
        slug: String,
        force: bool,
    },
    Gc(gc::GcPlan),
    Addr(Box<close_addr::AddrPlan>),
}

/// Plans by id, and the ids already applied (a second apply is a `409`, not a `404`).
#[derive(Default)]
pub struct Plans {
    open: Mutex<HashMap<String, (Instant, Plan)>>,
    applied: Mutex<HashMap<String, Instant>>,
}

impl Plans {
    pub fn put(&self, p: Plan) -> String {
        let id = format!("plan_{:016x}", rand::random::<u64>());
        let mut m = self.open.lock().expect("plans");
        m.retain(|_, (t, _)| t.elapsed() < KEEP);
        m.insert(id.clone(), (Instant::now(), p));
        id
    }

    pub fn take(&self, id: &str) -> Res<Plan> {
        let mut m = self.open.lock().expect("plans");
        m.retain(|_, (t, _)| t.elapsed() < KEEP);
        if let Some((_, p)) = m.remove(id) {
            let mut a = self.applied.lock().expect("plans");
            a.retain(|_, t| t.elapsed() < KEEP);
            a.insert(id.to_string(), Instant::now());
            return Ok(p);
        }
        if self.applied.lock().expect("plans").contains_key(id) {
            return Err(Problem::new(
                StatusCode::CONFLICT,
                "already applied",
                format!("plan {id} was already applied"),
            ));
        }
        Err(Problem::new(
            StatusCode::NOT_FOUND,
            "no such plan",
            format!("plan {id} is unknown or expired; plan again"),
        ))
    }

    /// The apply of `id` failed: it was not applied, so a retry is told to plan again (`404`)
    /// rather than that it was already applied (`409`). The plan itself is gone: what it
    /// showed may no longer be true.
    pub fn failed(&self, id: &str) {
        self.applied.lock().expect("plans").remove(id);
    }
}

/// Responses to creates by `Idempotency-Key`, so a retried create (the first response was
/// lost) is done once.
#[derive(Default)]
pub struct Idempotency {
    /// One slot per key: a create holds only its own key's slot while it runs.
    slots: Mutex<HashMap<String, (Instant, Arc<Slot>)>>,
}

type Slot = tokio::sync::Mutex<Option<(StatusCode, serde_json::Value)>>;

impl Idempotency {
    fn slot(&self, key: &str) -> Arc<Slot> {
        let mut m = self.slots.lock().expect("idempotency");
        // Keep a slot while it is fresh or a create still holds it.
        m.retain(|_, (t, s)| t.elapsed() < KEEP || Arc::strong_count(s) > 1);
        m.entry(key.to_string())
            .or_insert_with(|| (Instant::now(), Arc::new(tokio::sync::Mutex::new(None))))
            .1
            .clone()
    }

    /// Run `f` once per key (10 minutes); a repeat gets the first response. A concurrent
    /// repeat of the same key waits for the first; other keys never wait.
    async fn run<T: Serialize, F>(&self, headers: &HeaderMap, scope: &str, f: F) -> Response
    where
        F: std::future::Future<Output = Res<T>>,
    {
        let key = headers
            .get("idempotency-key")
            .and_then(|v| v.to_str().ok())
            .map(|k| format!("{scope}:{k}"));
        let Some(key) = key else {
            return created(f.await);
        };
        let slot = self.slot(&key);
        let mut done = slot.lock().await;
        if let Some((s, v)) = done.as_ref() {
            return (*s, Json(v.clone())).into_response();
        }
        match f.await {
            Ok(v) => {
                let v = serde_json::to_value(&v).unwrap_or_default();
                *done = Some((StatusCode::CREATED, v.clone()));
                (StatusCode::CREATED, Json(v)).into_response()
            }
            Err(p) => p.into_response(),
        }
    }
}

fn created<T: Serialize>(r: Res<T>) -> Response {
    match r {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(p) => p.into_response(),
    }
}

fn reply<T: Serialize>(r: Res<T>) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(p) => p.into_response(),
    }
}

fn no_content(r: Res<()>) -> Response {
    match r {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(p) => p.into_response(),
    }
}

// ───────────────────────── request and response types ─────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct ProjectInfo {
    pub name: String,
    pub reviews: Option<String>,
    pub base: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct PresetInfo {
    pub name: String,
    pub label: String,
    /// `project` or `review`.
    pub on: String,
}

/// `GET /v1/config`: what the dialogs offer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct ConfigInfo {
    pub projects: Vec<ProjectInfo>,
    pub agents: Vec<String>,
    pub default_agent: String,
    pub default_mode: String,
    pub machines: Vec<String>,
    pub default_machine: String,
    pub tasks: Vec<PresetInfo>,
    /// `defaults.preset`.
    pub default_preset: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct ChoicesQuery {
    pub project: String,
    pub agent: String,
}

/// `POST /v1/tasks`: `fleet new`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct NewTask {
    pub project: String,
    pub prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// A review preset's MR/PR id or URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct Created {
    pub task: String,
    pub address: String,
    pub machine: String,
    pub rereviewed: bool,
}

/// `PATCH /v1/tasks/{name}`: any of a new name, title or context.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct TaskPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct TaskRef {
    /// The task's name after the change.
    pub task: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct AgentAdd {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct AddressRef {
    pub address: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct TermAdd {
    /// A terminal of your own workspace (`me`) on the task instead of the address's.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mine: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct ReviewStart {
    /// The MR/PR's id or URL.
    pub review: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Send {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Restart {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct ModelSet {
    pub model: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Pull {
    /// The workspace to take commits from (same machine), else the task branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Force {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub force: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct CloseTarget {
    /// A worktree's path, or a cloud task's name.
    pub target: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub force: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct Message {
    pub message: String,
}

/// `fleet close <address>`'s plan; apply it with `POST /v1/plans/{id}/apply`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct AddrClosePlan {
    pub id: String,
    pub address: String,
    /// The plan as `fleet close` prints it.
    pub lines: Vec<String>,
    pub blockers: Vec<String>,
    pub blocked: bool,
    pub parks: bool,
}

/// Closing a worktree or cloud task.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct ClosePlanView {
    pub id: String,
    pub title: String,
    /// `(what, how to undo)` per step.
    pub steps: Vec<(String, String)>,
    pub notes: Vec<String>,
    /// What would be lost; non-empty and not forced = refused.
    pub blockers: Vec<String>,
    pub blocked: bool,
    pub refusal: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct GcPlanView {
    pub id: String,
    pub items: Vec<String>,
    pub blocked: Vec<(String, String)>,
}

/// `PATCH /v1/projects/{name}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct ProjectPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    /// Its place in the order, 0 first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<usize>,
}

// ───────────────────────── operations ─────────────────────────

pub fn config_info(cfg: &crate::config::Config) -> ConfigInfo {
    let mut tasks: Vec<PresetInfo> = cfg
        .tasks
        .iter()
        .filter(|(_, t)| t.enabled.unwrap_or(true))
        .map(|(n, t)| PresetInfo {
            name: n.clone(),
            label: t.label.clone().unwrap_or_else(|| n.clone()),
            on: t.on.clone().unwrap_or_else(|| "project".into()),
        })
        .collect();
    let first = cfg.defaults.preset.clone();
    tasks.sort_by(|a, b| (a.name != first, &a.name).cmp(&(b.name != first, &b.name)));
    ConfigInfo {
        projects: cfg
            .projects
            .iter()
            .map(|p| ProjectInfo {
                name: p.name.clone(),
                reviews: p.reviews.clone(),
                base: p.base.clone(),
            })
            .collect(),
        agents: cfg.agents.keys().cloned().collect(),
        default_agent: cfg.defaults.agent.clone(),
        default_mode: cfg.defaults.mode.clone(),
        machines: cfg.machines.keys().cloned().collect(),
        default_machine: cfg.defaults.machine.clone(),
        tasks,
        default_preset: cfg.defaults.preset.clone(),
        warnings: cfg.warnings.clone(),
    }
}

pub async fn choices(e: &Engine, project: &str, agent: &str) -> Res<serde_json::Value> {
    let dir = e
        .config
        .project(project)
        .ok_or_else(|| {
            Problem::new(
                StatusCode::NOT_FOUND,
                "not found",
                format!("project `{project}` is not in config"),
            )
        })?
        .repo
        .clone();
    let a = e.agent_adapter(agent).ok_or_else(|| {
        Problem::new(
            StatusCode::NOT_FOUND,
            "not found",
            format!("agent `{agent}` is not enabled"),
        )
    })?;
    let c = ok_or(a.choices(&dir).await)?;
    serde_json::to_value(c).map_err(|e| Problem::bad(e.to_string()))
}

pub async fn new_task(e: &Engine, r: NewTask) -> Res<Created> {
    if r.project.trim().is_empty() {
        return Err(Problem::bad("project is required"));
    }
    let c = ok_or(
        task::new_task(
            e,
            task::NewOpts {
                name: some(r.name),
                prompt: r.prompt,
                project: r.project,
                preset: some(r.preset),
                choice: task::AgentChoice {
                    agent: some(r.agent),
                    mode: some(r.mode),
                    model: some(r.model),
                    skills: None,
                    machine: some(r.machine),
                },
                base: None,
                context: some(r.context),
                review: some(r.review),
                attach: false,
            },
            &cmd::quiet(),
        )
        .await,
    )?;
    Ok(Created {
        task: c.task,
        address: c.address,
        machine: c.machine,
        rereviewed: c.rereviewed.is_some(),
    })
}

pub async fn patch_task(e: &Engine, name: &str, p: TaskPatch) -> Res<TaskRef> {
    let mut cur = name.to_string();
    if let Some(new) = some(p.name) {
        if new != cur {
            let r = ok_or(cmd::rename::rename(&e.config, &cur, &new, &cmd::quiet()).await)?;
            cur = r.slug;
        }
    }
    if p.title.is_some() || p.context.is_some() {
        ok_or(task::edit(&cur, p.title.as_deref(), p.context.as_deref()))?;
    }
    Ok(TaskRef { task: cur })
}

pub async fn agent_add(e: &Engine, task_name: &str, r: AgentAdd) -> Res<AddressRef> {
    let c = ok_or(
        task::add_agent(
            e,
            task::AddAgentOpts {
                task: task_name.to_string(),
                choice: task::AgentChoice {
                    agent: some(r.agent),
                    mode: some(r.mode),
                    model: some(r.model),
                    skills: None,
                    machine: some(r.machine),
                },
                prompt: some(r.prompt),
                name: some(r.name),
                attach: false,
            },
            &cmd::quiet(),
        )
        .await,
    )?;
    Ok(AddressRef { address: c.address })
}

pub async fn term_add(e: &Engine, address: &str, r: TermAdd) -> Res<AddressRef> {
    let a = ok_or(
        task::add_terminal(
            e,
            &addr(address)?,
            r.mine,
            some(r.machine).as_deref(),
            some(r.name).as_deref(),
            some(r.command).as_deref(),
            &cmd::quiet(),
        )
        .await,
    )?;
    Ok(AddressRef { address: a })
}

pub async fn review_start(e: &Engine, r: ReviewStart) -> Res<Message> {
    if r.review.trim().is_empty() {
        return Err(Problem::bad("review is required (an MR/PR id or URL)"));
    }
    let out = ok_or(
        review::start(
            e,
            review::ReviewOpts {
                id_or_url: r.review,
                task: None,
                agent: None,
                skills: None,
                repo: some(r.project),
                machine: None,
                attach: false,
            },
            &cmd::quiet(),
        )
        .await,
    )?;
    Ok(Message {
        message: match out {
            review::ReviewOutcome::Started { slug, .. } => format!("started {slug}"),
            review::ReviewOutcome::ReReviewed { slug, .. } => format!("re-review sent to {slug}"),
        },
    })
}

pub async fn address_post(e: &Engine, address: &str, verb: &str, body: &[u8]) -> Res<Response> {
    let a = addr(address)?;
    let q = cmd::quiet();
    fn parse<T: serde::de::DeserializeOwned + Default>(b: &[u8]) -> Res<T> {
        if b.iter().all(u8::is_ascii_whitespace) {
            return Ok(T::default());
        }
        serde_json::from_slice(b).map_err(|e| Problem::bad(format!("body: {e}")))
    }
    Ok(match verb {
        "messages" => {
            let s: Send = parse(body)?;
            if s.text.is_empty() {
                return Err(Problem::bad("text is required"));
            }
            let msg = crate::agents::SendMsg {
                text: s.text,
                model: some(s.model),
                mode: some(s.mode),
            };
            ok_or(task::send(e, &a, &msg, &q).await)?;
            StatusCode::NO_CONTENT.into_response()
        }
        "stop" => {
            ok_or(task::stop(e, &a, &q).await)?;
            StatusCode::NO_CONTENT.into_response()
        }
        "restart" => {
            let r: Restart = parse(body)?;
            ok_or(task::restart(e, &a, some(r.mode).as_deref(), None, true, &q).await)?;
            StatusCode::NO_CONTENT.into_response()
        }
        "push" => {
            let m = ok_or(task::push(e, &a, &q).await)?;
            Json(Message { message: m }).into_response()
        }
        "pull" => {
            let p: Pull = parse(body)?;
            ok_or(task::pull(e, &a, some(p.from).as_deref(), true, &q).await)?;
            StatusCode::NO_CONTENT.into_response()
        }
        _ => {
            return Err(Problem::new(
                StatusCode::NOT_FOUND,
                "not found",
                format!("no action `{verb}` on an address"),
            ))
        }
    })
}

pub async fn close_target_plan(e: &Engine, plans: &Plans, r: CloseTarget) -> Res<ClosePlanView> {
    let cfg = &e.config;
    if let Some(t) = ok_or(remote_task::find(&r.target))? {
        let rt = ok_or(remote_task::reach(cfg, t))?;
        let what = if rt.profile.per_task {
            format!(
                "delete machine {} with task {}",
                rt.task.machine_id, rt.task.slug
            )
        } else {
            format!(
                "remove task {} (session, worktree, branch) from machine {}",
                rt.task.slug, rt.task.machine_id
            )
        };
        let slug = rt.task.slug.clone();
        let id = plans.put(Plan::CloseRemote {
            slug: slug.clone(),
            force: r.force,
        });
        return Ok(ClosePlanView {
            id,
            title: format!("close {slug}"),
            steps: vec![(what, "cannot be undone".into())],
            notes: vec![],
            blockers: vec![],
            blocked: false,
            refusal: None,
        });
    }
    let f = e.snapshot(true).await;
    let rs = ok_or(close::resolve(&f, cfg, &r.target, None).await)?;
    let plan = ok_or(close::plan(
        &ok_or(close::gather(&rs, &f).await)?,
        &close::CloseOpts { force: r.force },
    ))?;
    let view = ClosePlanView {
        id: String::new(),
        title: plan.header(),
        steps: plan.step_lines(),
        notes: plan.notes.clone(),
        blockers: plan.blocker_lines(20),
        blocked: plan.blocked(),
        refusal: plan.blocked().then(|| close::refusal(&plan)),
    };
    let id = plans.put(Plan::Close {
        plan: Box::new(plan),
        force: r.force,
    });
    Ok(ClosePlanView { id, ..view })
}

pub async fn addr_close_plan(
    e: &Engine,
    plans: &Plans,
    address: &str,
    force: bool,
) -> Res<AddrClosePlan> {
    let plan = ok_or(close_addr::plan(e, &addr(address)?, force).await)?;
    let view = AddrClosePlan {
        id: String::new(),
        address: plan.address.clone(),
        lines: plan.lines(),
        blockers: plan.blockers(),
        blocked: plan.blocked(),
        parks: plan.parks,
    };
    let id = plans.put(Plan::Addr(Box::new(plan)));
    Ok(AddrClosePlan { id, ..view })
}

pub async fn gc_plan(e: &Engine, plans: &Plans) -> GcPlanView {
    let f = e.snapshot(true).await;
    let p = gc::plan(&f, &e.config).await;
    let items = p.txns.iter().map(gc::describe).collect();
    let blocked = p.blocked.clone();
    let id = plans.put(Plan::Gc(p));
    GcPlanView { id, items, blocked }
}

/// Apply a plan exactly as it was shown, on a fresh snapshot: what changed since is refused.
pub async fn apply_plan(e: &Engine, plan: Plan) -> Res<Message> {
    let q = cmd::quiet();
    let message = match plan {
        Plan::CloseRemote { slug, force } => {
            let t = ok_or(remote_task::find(&slug))?.ok_or_else(|| {
                Problem::new(
                    StatusCode::NOT_FOUND,
                    "not found",
                    format!("{slug} is no longer an open task"),
                )
            })?;
            let r = ok_or(remote_task::reach(&e.config, t))?;
            ok_or(remote_task::close(&r, force, &q).await)?;
            format!("closed {slug}")
        }
        Plan::Close { plan, force } => {
            if plan.blocked() {
                return Err(Problem::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "refused",
                    close::refusal(&plan),
                ));
            }
            let fresh = e.snapshot(false).await;
            let rep =
                ok_or(close::apply_real(&plan, &fresh, &close::CloseOpts { force }, &q).await)?;
            if !rep.ok() {
                return Err(Problem::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "failed",
                    rep.failure_lines().join("\n"),
                ));
            }
            format!("closed {}", plan.target.name)
        }
        Plan::Gc(p) => {
            let fresh = e.snapshot(true).await;
            let reports = gc::apply(&p, &fresh, &e.config, &q).await;
            let failed: Vec<String> = reports
                .iter()
                .filter(|r| !r.ok())
                .flat_map(|r| std::iter::once(format!("{}:", r.label)).chain(r.failure_lines()))
                .collect();
            if !failed.is_empty() {
                return Err(Problem::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "failed",
                    failed.join("\n"),
                ));
            }
            format!("gc: {} closed", p.txns.len())
        }
        Plan::Addr(plan) => {
            if plan.blocked() {
                return Err(Problem::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "refused",
                    plan.blockers().join("\n"),
                ));
            }
            ok_or(close_addr::apply(e, &plan, &q).await)?;
            if plan.parks {
                format!("closed {} ({} is parked)", plan.address, plan.task.name)
            } else {
                format!("closed {}", plan.address)
            }
        }
    };
    Ok(Message { message })
}

/// A machine verb: `pause`, `resume`, `keep`, `idle`, `stop`, `start`, `delete`, `credentials`.
pub async fn machine_action(e: &Engine, name: &str, verb: &str) -> Res<Message> {
    // Push the profile's credentials now, as `fleet creds push MACHINE`.
    if verb == "credentials" {
        let p = ok_or(cmd::creds::push(&e.config, Some(name)).await)?
            .into_iter()
            .next()
            .ok_or_else(|| {
                Problem::new(
                    StatusCode::NOT_FOUND,
                    "not found",
                    format!("no machine {name}"),
                )
            })?;
        return match p.result {
            Ok(r) => Ok(Message {
                message: format!("credentials on {}: {}", p.machine, r.label()),
            }),
            Err(err) => Err(Problem::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "failed",
                format!("credentials on {}: {err}", p.machine),
            )),
        };
    }
    let (_, ad, r) = ok_or(machine::find(&e.config, name).await)?;
    let res = match verb {
        "pause" => ad.pause(&r.id).await,
        "resume" => ad.resume(&r.id).await,
        "keep" => {
            ad.keepalive(&r.id, "fleet-keep", Duration::from_secs(3600))
                .await
        }
        "idle" => {
            let next = match r.idle_after.map(|d| d.as_secs() / 60) {
                Some(10) => Some(Duration::from_secs(1800)),
                Some(30) => None,
                _ => Some(Duration::from_secs(600)),
            };
            ad.set_idle(&r.id, next).await
        }
        "stop" => ad.stop(&r.id).await,
        "start" => ad.start(&r.id).await,
        "delete" => {
            let d = ad.destroy(&r.id).await;
            if d.is_ok() {
                if let Ok(reg) = crate::registry::Registry::open() {
                    for t in reg.open_tasks().unwrap_or_default() {
                        if t.machine_id == r.id {
                            reg.close(&t.workspace_id).ok();
                        }
                    }
                }
            }
            d
        }
        v => {
            return Err(Problem::new(
                StatusCode::NOT_FOUND,
                "not found",
                format!("no machine action `{v}` (pause, resume, keep, idle, stop, start, delete, credentials)"),
            ))
        }
    };
    ok_or(res)?;
    Ok(Message {
        message: format!("{verb}: {name}"),
    })
}

pub fn set_projects(p: &crate::views::Projects) -> Res<()> {
    ok_or(crate::registry::Registry::open().and_then(|mut r| r.set_project_order(p)))
}

pub fn patch_project(name: &str, p: ProjectPatch) -> Res<()> {
    let mut reg = ok_or(crate::registry::Registry::open())?;
    let mut cur = ok_or(reg.project_order())?;
    if !cur.order.iter().any(|n| n == name) {
        cur.order.push(name.to_string());
    }
    if let Some(pin) = p.pinned {
        cur.pinned.retain(|n| n != name);
        if pin {
            cur.pinned.push(name.to_string());
        }
    }
    if let Some(pos) = p.position {
        cur.order.retain(|n| n != name);
        let pos = pos.min(cur.order.len());
        cur.order.insert(pos, name.to_string());
    }
    ok_or(reg.set_project_order(&cur))
}

// ───────────────────────── routes ─────────────────────────

pub fn routes() -> Router<Arc<State>> {
    Router::new()
        .route("/v1/config", get(h_config))
        .route("/v1/choices", get(h_choices))
        .route("/v1/tasks", post(h_new_task))
        .route("/v1/tasks/{name}", axum::routing::patch(h_patch_task))
        .route("/v1/tasks/{name}/agents", post(h_agent_add))
        .route("/v1/review-agents", post(h_review_start))
        .route(
            "/v1/addresses/{*rest}",
            post(h_addr_post).get(h_addr_get).put(h_addr_put),
        )
        .route("/v1/close-plans", post(h_close_plan))
        .route("/v1/gc-plans", post(h_gc_plan))
        .route("/v1/plans/{id}/apply", post(h_apply))
        .route("/v1/machines/{name}/{verb}", post(h_machine))
        .route("/v1/projects", put(h_put_projects))
        .route("/v1/projects/{name}", axum::routing::patch(h_patch_project))
}

/// An address route split into the address, the action and its argument:
/// `fix-a/opencode/chat/events` → (`fix-a/opencode`, `chat/events`, None),
/// `fix-a/opencode/permissions/per_1` → (`fix-a/opencode`, `permissions`, Some(`per_1`)),
/// `fix-a/opencode/stop` → (`fix-a/opencode`, `stop`, None).
pub fn split_action(rest: &str) -> Res<(&str, &str, Option<&str>)> {
    let rest = rest.trim_matches('/');
    if let Some(a) = rest.strip_suffix("/chat/events") {
        return Ok((a, "chat/events", None));
    }
    for kind in ["permissions", "questions"] {
        if let Some((a, id)) = rest.rsplit_once(&format!("/{kind}/")) {
            if !a.is_empty() && !id.is_empty() && !id.contains('/') {
                return Ok((a, kind, Some(id)));
            }
        }
    }
    split_verb(rest).map(|(a, v)| (a, v, None))
}

/// `fix-a/opencode/stop` → (`fix-a/opencode`, `stop`).
pub fn split_verb(rest: &str) -> Res<(&str, &str)> {
    let rest = rest.trim_matches('/');
    match rest.rsplit_once('/') {
        Some((a, v)) if !a.is_empty() && !v.is_empty() => Ok((a, v)),
        _ => Err(Problem::new(
            StatusCode::NOT_FOUND,
            "not found",
            "expected /v1/addresses/<address>/<action>",
        )),
    }
}

async fn h_config(AxState(st): AxState<Arc<State>>) -> Json<ConfigInfo> {
    Json(config_info(&st.engine().config))
}

async fn h_choices(
    AxState(st): AxState<Arc<State>>,
    q: Result<Query<ChoicesQuery>, QueryRejection>,
) -> Response {
    let q = match q {
        Ok(Query(q)) => q,
        Err(e) => return Problem::bad(e.body_text()).into_response(),
    };
    reply(choices(&st.engine(), &q.project, &q.agent).await)
}

async fn h_new_task(
    AxState(st): AxState<Arc<State>>,
    headers: HeaderMap,
    body: Result<Json<NewTask>, JsonRejection>,
) -> Response {
    let body = match json_body(body) {
        Ok(b) => b,
        Err(p) => return p.into_response(),
    };
    let e = engine(&st);
    let r = st
        .idempotency
        .run(&headers, "tasks", new_task(&e, body))
        .await;
    changed(&st, false);
    r
}

async fn h_patch_task(
    AxState(st): AxState<Arc<State>>,
    AxPath(name): AxPath<String>,
    body: Result<Json<TaskPatch>, JsonRejection>,
) -> Response {
    let body = match json_body(body) {
        Ok(b) => b,
        Err(p) => return p.into_response(),
    };
    let r = patch_task(&engine(&st), &name, body).await;
    changed(&st, false);
    reply(r)
}

async fn h_agent_add(
    AxState(st): AxState<Arc<State>>,
    AxPath(name): AxPath<String>,
    headers: HeaderMap,
    body: Result<Json<AgentAdd>, JsonRejection>,
) -> Response {
    let body = match json_body(body) {
        Ok(b) => b,
        Err(p) => return p.into_response(),
    };
    let e = engine(&st);
    let scope = format!("agents:{name}");
    let r = st
        .idempotency
        .run(&headers, &scope, agent_add(&e, &name, body))
        .await;
    changed(&st, false);
    r
}

async fn h_review_start(
    AxState(st): AxState<Arc<State>>,
    body: Result<Json<ReviewStart>, JsonRejection>,
) -> Response {
    let body = match json_body(body) {
        Ok(b) => b,
        Err(p) => return p.into_response(),
    };
    let r = review_start(&engine(&st), body).await;
    changed(&st, false);
    reply(r)
}

async fn h_addr_post(
    AxState(st): AxState<Arc<State>>,
    AxPath(rest): AxPath<String>,
    headers: HeaderMap,
    body: bytes::Bytes,
) -> Response {
    let (a, verb, arg) = match split_action(&rest) {
        Ok(x) => x,
        Err(p) => return p.into_response(),
    };
    if matches!(verb, "interrupt" | "release" | "permissions" | "questions") {
        return chat_post(&st, a, verb, arg, &body).await;
    }
    let e = engine(&st);
    let r = match verb {
        "terminals" => {
            let t: TermAdd = if body.iter().all(u8::is_ascii_whitespace) {
                TermAdd::default()
            } else {
                match serde_json::from_slice(&body) {
                    Ok(t) => t,
                    Err(err) => return Problem::bad(format!("body: {err}")).into_response(),
                }
            };
            let scope = format!("terminals:{a}");
            st.idempotency
                .run(&headers, &scope, term_add(&e, a, t))
                .await
        }
        "close-plans" => {
            let f: Force = serde_json::from_slice(&body).unwrap_or_default();
            reply(addr_close_plan(&e, &st.plans, a, f.force).await)
        }
        v => match address_post(&e, a, v, &body).await {
            Ok(r) => r,
            Err(p) => p.into_response(),
        },
    };
    if verb != "close-plans" {
        changed(&st, false);
    }
    r
}

async fn h_addr_get(AxState(st): AxState<Arc<State>>, AxPath(rest): AxPath<String>) -> Response {
    let (a, verb, _) = match split_action(&rest) {
        Ok(x) => x,
        Err(p) => return p.into_response(),
    };
    match verb {
        "chat/events" => return super::chat::events(st.clone(), a.to_string()).await,
        "chat" => {
            let Some(f) = st.latest.borrow().clone() else {
                return Problem::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "no snapshot yet",
                    "the server has not finished its first snapshot",
                )
                .into_response();
            };
            let cfg = engine(&st).config.clone();
            return reply(super::chat::load(Some(&cfg), &f, a).await);
        }
        _ => {}
    }
    let e = engine(&st);
    let ad = match addr(a) {
        Ok(x) => x,
        Err(p) => return p.into_response(),
    };
    match verb {
        "models" => reply(ok_or(task::models(&e, &ad).await)),
        "changes" => reply(ok_or(task::changes(&e, &ad).await)),
        v => Problem::new(
            StatusCode::NOT_FOUND,
            "not found",
            format!("no `{v}` on an address"),
        )
        .into_response(),
    }
}

/// The chat's actions on an agent (`server::chat`).
async fn chat_post(
    st: &Arc<State>,
    a: &str,
    verb: &str,
    arg: Option<&str>,
    body: &[u8],
) -> Response {
    let Some(f) = st.latest.borrow().clone() else {
        return Problem::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "no snapshot yet",
            "the server has not finished its first snapshot",
        )
        .into_response();
    };
    fn parse<T: serde::de::DeserializeOwned>(b: &[u8]) -> Res<T> {
        serde_json::from_slice(b).map_err(|e| Problem::bad(format!("body: {e}")))
    }
    let e = engine(st);
    let cfg = Some(&e.config);
    let r: Res<()> = async {
        match (verb, arg) {
            ("interrupt", _) => super::chat::interrupt(cfg, &f, a).await,
            ("release", _) => super::chat::release(cfg, &f, a).await,
            ("permissions", Some(id)) => {
                super::chat::answer_permission(cfg, &f, a, id, &parse(body)?).await
            }
            ("questions", Some(id)) => {
                super::chat::answer_question(cfg, &f, a, id, parse(body)?).await
            }
            _ => Err(Problem::bad(
                "expected …/permissions/<id> or …/questions/<id>",
            )),
        }
    }
    .await;
    no_content(r)
}

async fn h_addr_put(
    AxState(st): AxState<Arc<State>>,
    AxPath(rest): AxPath<String>,
    body: Result<Json<ModelSet>, JsonRejection>,
) -> Response {
    let (a, verb) = match split_verb(&rest) {
        Ok(x) => x,
        Err(p) => return p.into_response(),
    };
    if verb != "model" {
        return Problem::new(
            StatusCode::NOT_FOUND,
            "not found",
            format!("no `{verb}` to set on an address"),
        )
        .into_response();
    }
    let body = match json_body(body) {
        Ok(b) => b,
        Err(p) => return p.into_response(),
    };
    if body.model.trim().is_empty() {
        return Problem::bad("model is required").into_response();
    }
    let e = engine(&st);
    let r = async {
        let ad = addr(a)?;
        ok_or(task::set_model(&e, &ad, &body.model, true, &cmd::quiet()).await)
    }
    .await;
    changed(&st, false);
    no_content(r)
}

async fn h_close_plan(
    AxState(st): AxState<Arc<State>>,
    body: Result<Json<CloseTarget>, JsonRejection>,
) -> Response {
    let body = match json_body(body) {
        Ok(b) => b,
        Err(p) => return p.into_response(),
    };
    reply(close_target_plan(&engine(&st), &st.plans, body).await)
}

async fn h_gc_plan(AxState(st): AxState<Arc<State>>) -> Response {
    Json(gc_plan(&engine(&st), &st.plans).await).into_response()
}

async fn h_apply(AxState(st): AxState<Arc<State>>, AxPath(id): AxPath<String>) -> Response {
    let plan = match st.plans.take(&id) {
        Ok(p) => p,
        Err(p) => return p.into_response(),
    };
    let r = apply_plan(&engine(&st), plan).await;
    if r.is_err() {
        st.plans.failed(&id);
    }
    changed(&st, false);
    reply(r)
}

async fn h_machine(
    AxState(st): AxState<Arc<State>>,
    AxPath((name, verb)): AxPath<(String, String)>,
) -> Response {
    let r = machine_action(&engine(&st), &name, &verb).await;
    changed(&st, true);
    reply(r)
}

async fn h_put_projects(
    AxState(st): AxState<Arc<State>>,
    body: Result<Json<crate::views::Projects>, JsonRejection>,
) -> Response {
    let body = match json_body(body) {
        Ok(b) => b,
        Err(p) => return p.into_response(),
    };
    let r = set_projects(&body);
    changed(&st, false);
    no_content(r)
}

async fn h_patch_project(
    AxState(st): AxState<Arc<State>>,
    AxPath(name): AxPath<String>,
    body: Result<Json<ProjectPatch>, JsonRejection>,
) -> Response {
    let body = match json_body(body) {
        Ok(b) => b,
        Err(p) => return p.into_response(),
    };
    let r = patch_project(&name, body);
    changed(&st, false);
    no_content(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn keyed_creates_wait_only_for_their_own_key() {
        let idem = Idempotency::default();
        let runs = std::sync::atomic::AtomicU32::new(0);
        let h = |k: &str| {
            let mut m = HeaderMap::new();
            m.insert("idempotency-key", k.parse().unwrap());
            m
        };
        let slow = || async {
            runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(300)).await;
            Ok::<_, Problem>(serde_json::json!({"ok": true}))
        };
        let (ha, hb) = (h("a"), h("b"));
        let t0 = Instant::now();
        let (a, b, a2) = tokio::join!(
            idem.run(&ha, "tasks", slow()),
            idem.run(&hb, "tasks", slow()),
            idem.run(&ha, "tasks", slow()),
        );
        // a and b ran side by side; the repeat of a waited for a and got its answer.
        assert!(
            t0.elapsed() < Duration::from_millis(550),
            "{:?}",
            t0.elapsed()
        );
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 2);
        for r in [a, b, a2] {
            assert_eq!(r.status(), StatusCode::CREATED);
        }
    }

    #[test]
    fn a_plan_is_applied_once_then_conflicts() {
        let p = Plans::default();
        let id = p.put(Plan::Gc(gc::GcPlan::default()));
        assert!(p.take(&id).is_ok());
        assert_eq!(p.take(&id).err().unwrap().status, StatusCode::CONFLICT);
        // A failed apply is not "already applied": the retry is told to plan again.
        let id = p.put(Plan::Gc(gc::GcPlan::default()));
        assert!(p.take(&id).is_ok());
        p.failed(&id);
        assert_eq!(p.take(&id).err().unwrap().status, StatusCode::NOT_FOUND);
        assert_eq!(
            p.take("plan_nope").err().unwrap().status,
            StatusCode::NOT_FOUND
        );
    }

    #[test]
    fn addresses_split_off_their_action() {
        assert_eq!(
            split_action("fix-a/opencode/chat/events").unwrap(),
            ("fix-a/opencode", "chat/events", None)
        );
        assert_eq!(
            split_action("fix-a/opencode/permissions/per_1").unwrap(),
            ("fix-a/opencode", "permissions", Some("per_1"))
        );
        assert_eq!(
            split_action("fix-a/questions/que_1").unwrap(),
            ("fix-a", "questions", Some("que_1"))
        );
        assert_eq!(
            split_action("fix-a/opencode/chat").unwrap(),
            ("fix-a/opencode", "chat", None)
        );
        assert_eq!(
            split_action("fix-a/interrupt").unwrap(),
            ("fix-a", "interrupt", None)
        );
    }

    #[test]
    fn addresses_split_off_their_verb() {
        assert_eq!(
            split_verb("fix-a/opencode/term-2/stop").unwrap(),
            ("fix-a/opencode/term-2", "stop")
        );
        assert_eq!(split_verb("fix-a/stop").unwrap(), ("fix-a", "stop"));
        assert!(split_verb("stop").is_err());
    }

    #[test]
    fn errors_map_to_statuses() {
        let s = |m: &str| classify(&anyhow::anyhow!(m.to_string())).status;
        assert_eq!(s("no task `x`"), StatusCode::NOT_FOUND);
        assert_eq!(s("`x` is already an open task"), StatusCode::CONFLICT);
        assert_eq!(
            s("unpushed commits would be lost"),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[tokio::test]
    async fn a_retried_create_runs_once() {
        let idem = Idempotency::default();
        let mut h = HeaderMap::new();
        h.insert("idempotency-key", "k1".parse().unwrap());
        let n = std::sync::atomic::AtomicU32::new(0);
        let make = || async {
            let i = n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok::<_, Problem>(AddressRef {
                address: format!("t/{i}"),
            })
        };
        let a = idem.run(&h, "x", make()).await;
        let b = idem.run(&h, "x", make()).await;
        assert_eq!(a.status(), StatusCode::CREATED);
        assert_eq!(b.status(), StatusCode::CREATED);
        assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 1);
        // No key: every call runs.
        idem.run(&HeaderMap::new(), "x", make()).await;
        assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 2);
    }
}
