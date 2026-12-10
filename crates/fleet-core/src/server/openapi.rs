//! The OpenAPI 3.1 document of the server (spec: server, "OpenAPI contract"): every route,
//! its parameters, body and answers, with schemas generated from the Rust types the routes
//! use. Served at `GET /v1/openapi.json` and committed at `openapi/fleet.json`; a test fails
//! when the committed copy is stale (`FLEET_BLESS=1 cargo test -p fleet-core openapi` writes
//! it). Clients generate their types from it (the desktop app: `pnpm gen:api`).

use super::ops;
use crate::lists::*;
use schemars::generate::{SchemaGenerator, SchemaSettings};
use schemars::JsonSchema;
use serde_json::{json, Map, Value};

/// The route table: what this module documents. Keep it next to `api::router` and
/// `ops::routes`.
struct Doc {
    g: SchemaGenerator,
    paths: Map<String, Value>,
}

/// A request or response body.
enum Body {
    None,
    Json(Value),
}

impl Doc {
    fn new() -> Self {
        let mut s = SchemaSettings::draft2020_12().for_serialize();
        s.definitions_path = "/components/schemas".into();
        Self {
            g: s.into_generator(),
            paths: Map::new(),
        }
    }

    fn schema<T: JsonSchema>(&mut self) -> Body {
        Body::Json(self.g.subschema_for::<T>().to_value())
    }

    #[allow(clippy::too_many_arguments)]
    fn op(
        &mut self,
        method: &str,
        path: &str,
        id: &str,
        summary: &str,
        params: Vec<Value>,
        body: Body,
        ok: u16,
        ok_body: Body,
        errors: &[u16],
    ) {
        let mut op = Map::new();
        op.insert("operationId".into(), json!(id));
        op.insert("summary".into(), json!(summary));
        let mut params = params;
        for seg in path.split('/') {
            if let Some(name) = seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                params.insert(
                    0,
                    json!({ "name": name, "in": "path", "required": true,
                            "schema": { "type": "string" } }),
                );
            }
        }
        if !params.is_empty() {
            op.insert("parameters".into(), Value::Array(params));
        }
        if let Body::Json(s) = body {
            op.insert(
                "requestBody".into(),
                json!({ "required": true, "content": { "application/json": { "schema": s } } }),
            );
        }
        let mut responses = Map::new();
        responses.insert(
            ok.to_string(),
            match ok_body {
                Body::Json(s) => json!({ "description": "OK",
                    "content": { "application/json": { "schema": s } } }),
                Body::None => json!({ "description": "OK" }),
            },
        );
        for e in errors.iter().chain(&[401u16]) {
            responses.insert(
                e.to_string(),
                json!({ "$ref": "#/components/responses/Problem" }),
            );
        }
        op.insert("responses".into(), Value::Object(responses));
        let entry = self
            .paths
            .entry(path.to_string())
            .or_insert_with(|| json!({}));
        entry[method] = Value::Object(op);
    }
}

fn q(name: &str, desc: &str) -> Value {
    json!({ "name": name, "in": "query", "required": false, "description": desc,
            "schema": { "type": "string" } })
}

fn list_params() -> Vec<Value> {
    vec![
        q(
            "project",
            "Rows of this project; `-` for rows outside every project.",
        ),
        q(
            "status",
            "needs_you, working, idle, ready, failed or merged.",
        ),
        q("machine", "A machine name, or `provider:<name>`."),
        q("task", "Rows of this task (old names work too)."),
        q(
            "q",
            "Case-insensitive text in the row's name, title or branch.",
        ),
    ]
}

/// The whole document.
pub fn document() -> Value {
    let mut d = Doc::new();
    let e404 = &[400u16, 404, 409, 422][..];

    let health = d.schema::<super::Health>();
    d.op(
        "get",
        "/v1/health",
        "health",
        "Server health",
        vec![],
        Body::None,
        200,
        health,
        &[],
    );
    let lists: Vec<(&str, Body)> = vec![
        ("meta", d.schema::<Meta>()),
        ("agents", d.schema::<Items<AgentItem>>()),
        ("panes", d.schema::<Items<PaneItem>>()),
        ("worktrees", d.schema::<Items<WorktreeItem>>()),
        ("reviews", d.schema::<Items<ReviewItem>>()),
        ("machines", d.schema::<Items<MachineItem>>()),
        ("tasks", d.schema::<Items<TaskItem>>()),
        ("workspaces", d.schema::<Items<WorkspaceItem>>()),
        ("terminals", d.schema::<Items<TerminalItem>>()),
        ("projects", d.schema::<Items<ProjectItem>>()),
    ];
    debug_assert_eq!(lists.len(), RESOURCES.len());
    for (name, body) in lists {
        let params = if matches!(name, "meta" | "projects") {
            vec![]
        } else {
            list_params()
        };
        d.op(
            "get",
            &format!("/v1/{name}"),
            &format!("list_{name}"),
            &format!("The {name} list of the last snapshot (ETag; 304 on If-None-Match)"),
            params,
            Body::None,
            200,
            body,
            &[400, 503],
        );
    }
    let detail = d.schema::<crate::reviews::ReviewDetail>();
    d.op(
        "get",
        "/v1/reviews/{key}",
        "review_detail",
        "One MR/PR in detail, from the forge",
        vec![],
        Body::None,
        200,
        detail,
        &[404, 502],
    );
    d.op(
        "get",
        "/v1/events",
        "events",
        "Server-Sent Events: `changed` with the lists whose ETag changed",
        vec![],
        Body::None,
        200,
        Body::None,
        &[],
    );
    d.op(
        "post",
        "/v1/persist",
        "persist",
        "Keep the server running after its last client leaves",
        vec![],
        Body::None,
        204,
        Body::None,
        &[],
    );
    let refresh = d.schema::<super::api::Refresh>();
    d.op(
        "post",
        "/v1/refresh",
        "refresh",
        "Drop caches and tick now",
        vec![],
        refresh,
        202,
        Body::None,
        &[],
    );

    // writes (ops)
    let ci = d.schema::<ops::ConfigInfo>();
    d.op(
        "get",
        "/v1/config",
        "config",
        "What the dialogs offer",
        vec![],
        Body::None,
        200,
        ci,
        &[],
    );
    d.op(
        "get",
        "/v1/choices",
        "choices",
        "Modes and models of an agent in a project",
        vec![q("project", "Project name."), q("agent", "Agent profile.")],
        Body::None,
        200,
        Body::Json(json!({ "type": "object" })),
        e404,
    );
    let idem = || {
        vec![
            json!({ "name": "Idempotency-Key", "in": "header", "required": false,
            "description": "A repeat within 10 minutes gets the first response.",
            "schema": { "type": "string" } }),
        ]
    };
    let (b, r) = (d.schema::<ops::NewTask>(), d.schema::<ops::Created>());
    d.op(
        "post",
        "/v1/tasks",
        "new_task",
        "Create a task with its first agent (`fleet new`)",
        idem(),
        b,
        201,
        r,
        e404,
    );
    let (b, r) = (d.schema::<ops::TaskPatch>(), d.schema::<ops::TaskRef>());
    d.op(
        "patch",
        "/v1/tasks/{name}",
        "patch_task",
        "Rename a task, or change its title or context",
        vec![],
        b,
        200,
        r,
        e404,
    );
    let (b, r) = (d.schema::<ops::AgentAdd>(), d.schema::<ops::AddressRef>());
    d.op(
        "post",
        "/v1/tasks/{name}/agents",
        "add_agent",
        "Add an agent in a new workspace of the task",
        idem(),
        b,
        201,
        r,
        e404,
    );
    let (b, r) = (d.schema::<ops::ReviewStart>(), d.schema::<ops::Message>());
    d.op(
        "post",
        "/v1/review-agents",
        "review_start",
        "Start a review agent on an MR/PR, or re-review",
        vec![],
        b,
        200,
        r,
        e404,
    );
    let addr = "/v1/addresses/{address}";
    let (b, r) = (d.schema::<ops::TermAdd>(), d.schema::<ops::AddressRef>());
    d.op(
        "post",
        &format!("{addr}/terminals"),
        "add_terminal",
        "Add a terminal (the address may contain `/`)",
        idem(),
        b,
        201,
        r,
        e404,
    );
    let b = d.schema::<ops::Send>();
    d.op(
        "post",
        &format!("{addr}/messages"),
        "send",
        "Send a message to the agent(s) at the address",
        vec![],
        b,
        204,
        Body::None,
        e404,
    );
    d.op(
        "post",
        &format!("{addr}/stop"),
        "stop",
        "Stop: keeps everything",
        vec![],
        Body::None,
        204,
        Body::None,
        e404,
    );
    let b = d.schema::<ops::Restart>();
    d.op(
        "post",
        &format!("{addr}/restart"),
        "restart",
        "Restart, continuing the conversation",
        vec![],
        b,
        204,
        Body::None,
        e404,
    );
    let b = d.schema::<ops::ModelSet>();
    d.op(
        "put",
        &format!("{addr}/model"),
        "set_model",
        "Continue the conversation on another model",
        vec![],
        b,
        204,
        Body::None,
        e404,
    );
    let r = d.schema::<Vec<String>>();
    d.op(
        "get",
        &format!("{addr}/models"),
        "models",
        "Models the agent can switch to",
        vec![],
        Body::None,
        200,
        r,
        e404,
    );
    let r = d.schema::<ops::Message>();
    d.op(
        "post",
        &format!("{addr}/push"),
        "push",
        "Push the workspace",
        vec![],
        Body::None,
        200,
        r,
        e404,
    );
    let b = d.schema::<ops::Pull>();
    d.op(
        "post",
        &format!("{addr}/pull"),
        "pull",
        "Pull into the workspace",
        vec![],
        b,
        204,
        Body::None,
        e404,
    );
    let r = d.schema::<Vec<crate::cmd::task::FileDiff>>();
    d.op(
        "get",
        &format!("{addr}/changes"),
        "changes",
        "Files the workspace changed",
        vec![],
        Body::None,
        200,
        r,
        e404,
    );
    // agent chat (server::chat)
    let r = d.schema::<crate::agents::chat::Conversation>();
    d.op(
        "get",
        &format!("{addr}/chat"),
        "chat",
        "The agent's conversation, whatever its harness",
        vec![],
        Body::None,
        200,
        r,
        e404,
    );
    let r = d.schema::<crate::agents::chat::ChatUpdate>();
    d.op(
        "get",
        &format!("{addr}/chat/events"),
        "chat_events",
        "Server-Sent Events `chat`, each a ChatUpdate (a reset first)",
        vec![],
        Body::None,
        200,
        r,
        e404,
    );
    d.op(
        "post",
        &format!("{addr}/interrupt"),
        "interrupt",
        "Stop the agent's current turn",
        vec![],
        Body::None,
        204,
        Body::None,
        e404,
    );
    let b = d.schema::<super::chat::PermissionAnswer>();
    d.op(
        "post",
        &format!("{addr}/permissions/{{id}}"),
        "answer_permission",
        "Answer a permission prompt with one of its options",
        vec![],
        b,
        204,
        Body::None,
        e404,
    );
    let b = d.schema::<super::chat::QuestionAnswer>();
    d.op(
        "post",
        &format!("{addr}/questions/{{id}}"),
        "answer_question",
        "Answer a question: the chosen labels per question",
        vec![],
        b,
        204,
        Body::None,
        e404,
    );
    d.op(
        "post",
        &format!("{addr}/release"),
        "release",
        "Hand prompts held for the chat to the harness's own TUI",
        vec![],
        Body::None,
        204,
        Body::None,
        e404,
    );
    let (b, r) = (d.schema::<ops::Force>(), d.schema::<ops::AddrClosePlan>());
    d.op(
        "post",
        &format!("{addr}/close-plans"),
        "close_address_plan",
        "Plan `fleet close <address>`",
        vec![],
        b,
        200,
        r,
        e404,
    );
    let (b, r) = (
        d.schema::<ops::CloseTarget>(),
        d.schema::<ops::ClosePlanView>(),
    );
    d.op(
        "post",
        "/v1/close-plans",
        "close_plan",
        "Plan closing a worktree (by path) or cloud task",
        vec![],
        b,
        200,
        r,
        e404,
    );
    let r = d.schema::<ops::GcPlanView>();
    d.op(
        "post",
        "/v1/gc-plans",
        "gc_plan",
        "Plan gc",
        vec![],
        Body::None,
        200,
        r,
        &[],
    );
    let r = d.schema::<ops::Message>();
    d.op(
        "post",
        "/v1/plans/{id}/apply",
        "apply_plan",
        "Apply a plan exactly as shown, once",
        vec![],
        Body::None,
        200,
        r,
        e404,
    );
    let r = d.schema::<ops::Message>();
    d.op(
        "post",
        "/v1/machines/{name}/{verb}",
        "machine_action",
        "pause, resume, keep, idle, stop, start or delete a machine, or push its credentials",
        vec![],
        Body::None,
        200,
        r,
        e404,
    );
    let b = d.schema::<crate::views::Projects>();
    d.op(
        "put",
        "/v1/projects",
        "set_projects",
        "Replace the project order and pins",
        vec![],
        b,
        204,
        Body::None,
        &[400],
    );
    let b = d.schema::<ops::ProjectPatch>();
    d.op(
        "patch",
        "/v1/projects/{name}",
        "patch_project",
        "Pin a project or move it",
        vec![],
        b,
        204,
        Body::None,
        &[400],
    );
    d.op(
        "get",
        "/v1/openapi.json",
        "openapi",
        "This document (no token)",
        vec![],
        Body::None,
        200,
        Body::Json(json!({ "type": "object" })),
        &[],
    );

    let mut schemas = d.g.take_definitions(true);
    schemas.insert(
        "Problem".into(),
        json!({
            "type": "object",
            "description": "An error (RFC 9457).",
            "required": ["type", "title", "status", "detail"],
            "properties": {
                "type": { "type": "string" },
                "title": { "type": "string" },
                "status": { "type": "integer" },
                "detail": { "type": "string" },
                "error": { "type": "string", "description": "Same as detail (clients of 0.4)." }
            }
        }),
    );
    // Sorted keys: the committed copy diffs cleanly.
    let schemas: std::collections::BTreeMap<String, Value> = schemas.into_iter().collect();
    let paths: std::collections::BTreeMap<String, Value> = d.paths.into_iter().collect();
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "fleet",
            "version": super::VERSION,
            "description": "The fleet server: lists of the last snapshot, filtered by query; \
                writes as resources and actions. Client view state never reaches it."
        },
        "servers": [{ "url": "http://127.0.0.1:7788" }],
        "security": [{ "bearer": [] }],
        "paths": paths,
        "components": {
            "securitySchemes": { "bearer": { "type": "http", "scheme": "bearer",
                "description": "The content of <data dir>/server.token." } },
            "responses": { "Problem": { "description": "An error",
                "content": { "application/problem+json": {
                    "schema": { "$ref": "#/components/schemas/Problem" } } } } },
            "schemas": schemas,
        }
    })
}

/// Where the committed copy lives (repo root).
pub fn committed_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../openapi/fleet.json")
}

pub fn pretty() -> String {
    let mut s = serde_json::to_string_pretty(&document()).expect("document serialises");
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The committed document matches the code. `FLEET_BLESS=1` writes it.
    #[test]
    fn openapi_is_current() {
        let want = pretty();
        let path = committed_path();
        if std::env::var_os("FLEET_BLESS").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &want).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            have == want,
            "{} is stale: run FLEET_BLESS=1 cargo test -p fleet-core openapi, then pnpm gen:api in apps/desktop",
            path.display()
        );
    }

    #[test]
    fn documents_every_list_and_write() {
        let d = document();
        let paths = d["paths"].as_object().unwrap();
        for name in RESOURCES {
            assert!(paths.contains_key(&format!("/v1/{name}")), "{name}");
        }
        for p in [
            "/v1/tasks",
            "/v1/tasks/{name}",
            "/v1/addresses/{address}/stop",
            "/v1/plans/{id}/apply",
            "/v1/projects/{name}",
        ] {
            assert!(paths.contains_key(p), "{p}");
        }
        assert!(d["components"]["schemas"]["TaskItem"].is_object());
    }
}
