## ADDED Requirements

### Requirement: Filtered lists
The list routes SHALL accept the query parameters `project` (`-` for rows outside every
project), `status` (`needs_you`, `working`, `idle`, `ready`, `failed`, `merged`), `machine`
(a machine name or `provider:<name>`), `task` (a task name, old names accepted) and `q` (a
case-insensitive substring of the row's name, title or branch), each where it applies to the
list's rows, and SHALL answer only the matching rows. A filtered response SHALL carry its own
ETag, and the filter SHALL depend only on the snapshot and the query, never on which client
asks or what it asked before. Unknown parameters SHALL be ignored; a bad value MUST give `400`.
The server SHALL serve `GET /v1/projects` listing every project with its pin, position and
whether it is configured, with an ETag and named in `changed` events.

#### Scenario: Two clients, two filters
- **WHEN** one client asks for `/v1/agents?status=working` and another for `/v1/agents`
- **THEN** the first gets only working agents, the second gets every agent, and neither request changes what the other gets next

#### Scenario: Bad status
- **WHEN** a client asks for `/v1/tasks?status=busy`
- **THEN** the server answers 400 with a problem document naming the allowed values

### Requirement: Write routes
The server SHALL change fleet state only through write routes, each acting on a fresh
in-process snapshot through the same functions as the CLI and TUI and running a tick
afterwards: `POST /v1/tasks`, `PATCH /v1/tasks/{name}` (name, title, context),
`POST /v1/tasks/{name}/agents`, `POST /v1/review-agents`, and on an address (which may contain
`/`, the last path segment being the action) `POST /v1/addresses/{addr}/terminals`,
`…/messages`, `…/stop`, `…/restart`, `…/push`, `…/pull`, `…/close-plans`,
`PUT /v1/addresses/{addr}/model`, `GET /v1/addresses/{addr}/models` and `…/changes`; plus
`POST /v1/close-plans`, `POST /v1/gc-plans`, `POST /v1/plans/{id}/apply`,
`POST /v1/machines/{name}/{verb}`, `PUT /v1/projects`, `PATCH /v1/projects/{name}`,
`GET /v1/config` and `GET /v1/choices`. Errors MUST be `application/problem+json` with `type`,
`title`, `status` and `detail`: `400` bad input, `404` unknown task, address or plan, `409`
conflict (a name taken, a plan already applied), `422` refused by a guard rail or failed,
`500` only for a server bug. A plan SHALL be kept 10 minutes and applied at most once. A create
carrying an `Idempotency-Key` header SHALL be done at most once within 10 minutes, a repeat
answering the first response. Every write route MUST require the bearer token.

#### Scenario: Close plan applied twice
- **WHEN** a client applies a close plan and then applies the same plan id again
- **THEN** the first apply closes what the plan listed and the second answers 409

#### Scenario: Retried create
- **WHEN** a client posts the same new task twice with the same `Idempotency-Key` because the first response was lost
- **THEN** one task is created and both responses name it

#### Scenario: Guard rail
- **WHEN** a client closes a task whose branch has unpushed commits without `force`
- **THEN** the apply answers 422 and the problem's detail lists the commits

### Requirement: OpenAPI contract
The server SHALL serve an OpenAPI 3.1 document of every route and type at
`GET /v1/openapi.json` without a token. The document SHALL be generated from the Rust types
the routes use and committed in the repository, and a test MUST fail when the committed
document differs from the generated one. Client types (the desktop app's) SHALL be generated
from that document.

#### Scenario: A field is added
- **WHEN** a developer adds a field to `TaskItem` without regenerating
- **THEN** `cargo test` fails naming the stale `openapi/fleet.json`
