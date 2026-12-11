// Generated from openapi/fleet.json by fleet-core (server::openapi_ts). Do not edit:
// change the Rust types, then run `FLEET_BLESS=1 cargo test -p fleet-core openapi`.
/* eslint-disable */

/** What an agent is doing right now, as far as we can tell. */
export type Activity = "wait_plan" | "wait_question" | "wait_permission" | "working" | "idle" | "none";

/** `fleet close <address>`'s plan; apply it with `POST /v1/plans/{id}/apply`. */
export interface AddrClosePlan {
  address: string;
  blocked: boolean;
  blockers: string[];
  id: string;
  /** The plan as `fleet close` prints it. */
  lines: string[];
  parks: boolean;
}

export interface AddressRef {
  address: string;
}

export interface AgentAdd {
  agent?: string | null;
  machine?: string | null;
  mode?: string | null;
  model?: string | null;
  name?: string | null;
  prompt?: string | null;
}

/** One running agent process (opencode today). */
export interface AgentItem {
  activity: Activity;
  adapter: string;
  /** Its address (`task/workspace`), when fleet started it. */
  address?: string | null;
  /** The agent record this process runs (fleet-started), filled by the task layer. */
  agent_id?: string | null;
  /** The fleet plugin's control endpoint in this process (messages, model switches). */
  control_url: string | null;
  /** Canonicalised working directory of the process. */
  cwd: string;
  key: string;
  last_activity: string | null;
  /** The machine it runs on; `None` = this computer. */
  machine: string | null;
  /**
   * Memory the process owns, in bytes (physical footprint on macOS), read every tick for
   * local agents. `None` for remote agents or when it could not be read.
   */
  memory_bytes?: number | null;
  /** `plan` / `build` for opencode. */
  mode: string | null;
  /** `provider/model` the session last used. */
  model: string | null;
  /** The tmux pane hosting it. */
  pane_key: string | null;
  /** tmux target (`sess:w.p`) of the pane hosting this process, filled by the joiner. */
  pane_target: string | null;
  /** Pending permission prompts (titles), from the fleet opencode plugin. */
  pending: string[];
  pid: number;
  plan_title: string | null;
  plan_url: string | null;
  /** HTTP port when started by fleet (`--port`). */
  port: number | null;
  /** The tool currently running, when `activity == Working`. */
  running_tool: string | null;
  session_id: string | null;
  title: string | null;
  /** The worktree it works in; `None` = outside every configured repo. */
  worktree_key: string | null;
}

/** One list as served: `{"items": [...]}` (an object, so fields can be added later). */
export interface AgentItemList {
  items: AgentItem[];
}

/** One running agent process (opencode today). */
export interface AgentRow {
  activity: Activity;
  adapter: string;
  /** Its address (`task/workspace`), when fleet started it. */
  address?: string | null;
  /** The agent record this process runs (fleet-started), filled by the task layer. */
  agent_id?: string | null;
  /** The fleet plugin's control endpoint in this process (messages, model switches). */
  control_url: string | null;
  /** Canonicalised working directory of the process. */
  cwd: string;
  last_activity: string | null;
  /** The machine it runs on; `None` = this computer. */
  machine: string | null;
  /**
   * Memory the process owns, in bytes (physical footprint on macOS), read every tick for
   * local agents. `None` for remote agents or when it could not be read.
   */
  memory_bytes?: number | null;
  /** `plan` / `build` for opencode. */
  mode: string | null;
  /** `provider/model` the session last used. */
  model: string | null;
  /** tmux target (`sess:w.p`) of the pane hosting this process, filled by the joiner. */
  pane_target: string | null;
  /** Pending permission prompts (titles), from the fleet opencode plugin. */
  pending: string[];
  pid: number;
  plan_title: string | null;
  plan_url: string | null;
  /** HTTP port when started by fleet (`--port`). */
  port: number | null;
  /** The tool currently running, when `activity == Working`. */
  running_tool: string | null;
  session_id: string | null;
  title: string | null;
}

/** An agent: a conversation on one harness, with its live run if any. */
export interface AgentView {
  /** What it does now; `None` when there is no run. */
  activity: Activity;
  address: string;
  conversation_id: string | null;
  harness: string;
  /** The record id; empty for an agent fleet did not start. */
  id: string;
  mode: string | null;
  /** The model it was started or last restarted on; the run may report another. */
  model: string | null;
  name: string;
  /** Its machine is paused (the state is the last one known). */
  paused: boolean;
  profile: string;
  /** The live process (key `agent:<id>` in `/v1/agents`). */
  run?: AgentRow | null;
  /** No run: `stopped` (by you) or `crashed`. */
  stopped: string | null;
  untracked: boolean;
}

/** What a harness lets the chat do. The app hides what is off. */
export interface Capabilities {
  interrupt: boolean;
  /** Text arrives while the agent writes it (else per finished message). */
  live_text: boolean;
  permissions: boolean;
  questions: boolean;
  send: boolean;
}

export type ChatItem = ({
  at: string | null;
  id: string;
} & {
  kind: "user";
  text: string;
}) | ({
  at: string | null;
  id: string;
} & {
  kind: "assistant";
  text: string;
}) | ({
  at: string | null;
  id: string;
} & {
  kind: "reasoning";
  text: string;
}) | ({
  at: string | null;
  id: string;
} & {
  /** The call's input, as the harness gave it. */
  input: unknown;
  kind: "tool";
  name: string;
  output: string;
  status: ToolStatus;
  /** One line saying what it did (`ls -la`, `src/main.rs`). */
  title: string;
}) | ({
  at: string | null;
  id: string;
} & {
  detail: string;
  kind: "permission";
  options: PromptOption[];
  /** The harness's id for the request. */
  request: string;
  state: PromptState;
  title: string;
}) | ({
  at: string | null;
  id: string;
} & {
  kind: "question";
  questions: Question[];
  request: string;
  state: PromptState;
}) | ({
  at: string | null;
  id: string;
} & {
  items: TodoItem[];
  kind: "todo";
}) | ({
  at: string | null;
  id: string;
} & {
  kind: "notice";
  text: string;
});

export type ChatStatus = ("idle" | "working") | "waiting" | "stopped";

/** A change to a conversation, as the server streams it. */
export type ChatUpdate = {
  conversation: Conversation;
  type: "reset";
} | {
  item: ChatItem;
  type: "upsert";
} | {
  id: string;
  text: string;
  type: "append";
} | {
  id: string;
  type: "remove";
} | {
  status: ChatStatus;
  type: "status";
};

export type Ci = "passed" | "failed" | "running" | "none";

/** Closing a worktree or cloud task. */
export interface ClosePlanView {
  blocked: boolean;
  /** What would be lost; non-empty and not forced = refused. */
  blockers: string[];
  id: string;
  notes: string[];
  refusal: string | null;
  /** `(what, how to undo)` per step. */
  steps: ([string, string])[];
  title: string;
}

export interface CloseTarget {
  force?: boolean;
  /** A worktree's path, or a cloud task's name. */
  target: string;
}

export interface Comment {
  author: string;
  body: string;
  created_at: string | null;
}

/** `GET /v1/config`: what the dialogs offer. */
export interface ConfigInfo {
  agents: string[];
  default_agent: string;
  default_machine: string;
  default_mode: string;
  /** `defaults.preset`. */
  default_preset: string;
  machines: string[];
  projects: ProjectInfo[];
  tasks: PresetInfo[];
  warnings: string[];
}

export interface Conversation {
  address: string;
  capabilities: Capabilities;
  harness: string;
  items: ChatItem[];
  session_id: string | null;
  status: ChatStatus;
}

export interface Created {
  address: string;
  machine: string;
  rereviewed: boolean;
  task: string;
}

export interface Duration {
  nanos: number;
  secs: number;
}

export interface FileChange {
  added: number;
  /** Unified diff hunks (no file header). */
  diff: string;
  /** The path before a rename. */
  old_path: string | null;
  path: string;
  removed: number;
  /** `added`, `modified`, `removed`, `renamed`. */
  status: string;
  truncated: boolean;
}

/** One changed file of a workspace (the shape the review screens already render). */
export interface FileDiff {
  added: number;
  diff: string;
  old_path: string | null;
  path: string;
  removed: number;
  /** `added` | `deleted` | `renamed` | `modified`. */
  status: string;
  truncated: boolean;
}

export interface Force {
  force?: boolean;
}

export interface GcPlanView {
  blocked: ([string, string])[];
  id: string;
  items: string[];
}

export type GcVerdict = {
  reason: string;
  verdict: "yes";
} | {
  reason: string;
  verdict: "no";
};

/** `GET /v1/health`. */
export interface Health {
  attached: number;
  /** [`build_id`] of the server binary. Empty from a server older than this field. */
  build: string;
  /** The last reload failed: the server keeps the config it had, this says why. */
  config_error: string | null;
  /** When the running config was (re)loaded. */
  config_loaded_at: string;
  /** The config file the server reads, so a client using another one can tell. */
  config_path: string | null;
  exit_unattached_secs: number | null;
  last_snapshot_at: string | null;
  last_snapshot_ms: number | null;
  persist: boolean;
  pid: number;
  refresh_secs: number;
  served_requests: number;
  started_at: string;
  started_by: StartedBy;
  unattached_refresh_secs: number;
  url: string;
  version: string;
}

/** One CI job (GitLab) or check run (GitHub). */
export interface Job {
  name: string;
  stage: string | null;
  /** `success`, `failed`, `running`, `pending`, `skipped`, `canceled`, `manual`. */
  status: string;
  url: string | null;
}

/** How a workspace's processes are laid out in its host session. */
export type Layout = "windows" | "panes";

/** One machine as fleet sees it. */
export interface MachineItem {
  /** Compute cost this month (list price, USD), when the provider reports it. */
  cost_usd: number | null;
  created_at: string | null;
  /** The provider's id (`laptop` for the local machine, `ibx_…` on InstaBox). */
  id: string;
  /** Pauses after this much idle time; `None` = never (or not applicable). */
  idle_after: Duration | null;
  key: string;
  /** Pauses after this much continuous running; `None` = unlimited. */
  max_run: Duration | null;
  /** String labels kept by the provider (fleet stores the profile and agent state here). */
  metadata: Record<string, string>;
  /** The name shown everywhere (`laptop`, `instabox-fix-a`). */
  name: string;
  /** Out-of-memory kills since creation, when the provider reports them. */
  oom_kills: number | null;
  profile: string;
  /** `local` | `instabox`. */
  provider: string;
  size: Size | null;
  state: MachineState;
  tasks: string[];
}

/** One list as served: `{"items": [...]}` (an object, so fields can be added later). */
export interface MachineItemList {
  items: MachineItem[];
}

/** A machine's state (spec: machines, "Machine states"). */
export type MachineState = {
  state: "running";
} | {
  state: "starting";
} | {
  by: PausedBy;
  state: "paused";
} | {
  state: "stopped";
} | {
  state: "cooldown";
  until: string;
} | {
  reason: string;
  state: "error";
} | {
  state: "gone";
};

export interface Message {
  message: string;
}

/** `GET /v1/meta`: when the snapshot was taken and what went wrong collecting it. */
export interface Meta {
  reviews_fetched_at: string | null;
  taken_at: string | null;
  warnings: string[];
}

export interface ModelSet {
  model: string;
}

/** `POST /v1/tasks`: `fleet new`. */
export interface NewTask {
  agent?: string | null;
  context?: string | null;
  machine?: string | null;
  mode?: string | null;
  model?: string | null;
  name?: string | null;
  preset?: string | null;
  project: string;
  prompt: string;
  /** A review preset's MR/PR id or URL. */
  review?: string | null;
}

export type Overall = "needs_you" | "failed" | "ready" | "merged" | "working" | "idle" | "dead";

/** One tmux pane. `pid` is the pane's shell pid (ancestor of whatever runs in it). */
export interface PaneItem {
  agent_key: string | null;
  attached: boolean;
  command: string;
  cwd: string;
  key: string;
  /** The machine it is on; `None` = this computer. */
  machine: string | null;
  pane: number;
  pid: number;
  session: string;
  title: string;
  window: number;
  window_name: string;
  worktree_key: string | null;
}

/** One list as served: `{"items": [...]}` (an object, so fields can be added later). */
export interface PaneItemList {
  items: PaneItem[];
}

/** Who paused a machine. */
export type PausedBy = "idle" | "max_run" | "user";

export interface PermissionAnswer {
  /** One of the permission item's option ids. */
  option: string;
}

export interface PresetInfo {
  label: string;
  name: string;
  /** `project` or `review`. */
  on: string;
}

/** An error (RFC 9457). */
export interface Problem {
  detail: string;
  /** Same as detail (clients of 0.4). */
  error?: string;
  status: number;
  title: string;
  type: string;
}

export interface ProjectInfo {
  base: string;
  name: string;
  reviews: string | null;
}

/**
 * `GET /v1/projects`: a project's pin and place in the user's order (spec: views, "Project
 * order is fleet state"). Every project with a pin or a place is listed, configured or not.
 */
export interface ProjectItem {
  key: string;
  name: string;
  pinned: boolean;
  position: number;
}

/** One list as served: `{"items": [...]}` (an object, so fields can be added later). */
export interface ProjectItemList {
  items: ProjectItem[];
}

/** `PATCH /v1/projects/{name}`. */
export interface ProjectPatch {
  pinned?: boolean | null;
  /** Its place in the order, 0 first. */
  position?: number | null;
}

export interface Projects {
  /** Project names in the order you put them; projects not listed follow in config order. */
  order: string[];
  /** Pinned projects come first. */
  pinned: string[];
}

export interface PromptOption {
  /** What to send back to answer with this option. */
  id: string;
  label: string;
}

/** Where a prompt stands. */
export type PromptState = "answered" | "open" | "elsewhere";

export interface Pull {
  /** The workspace to take commits from (same machine), else the task branch. */
  from?: string | null;
}

export interface Question {
  header: string;
  multiple: boolean;
  options: QuestionOption[];
  question: string;
}

export interface QuestionAnswer {
  /** Per question, in order, the chosen labels (a free answer is a label too). */
  answers: string[][];
}

export interface QuestionOption {
  description: string;
  label: string;
}

/** `POST /v1/refresh`: which caches to drop before the tick it triggers. */
export interface Refresh {
  /** List the machines again (after a machine action). */
  machines: boolean;
  /** Ask the forge again (the TUI's `R`). */
  reviews: boolean;
}

export interface Restart {
  mode?: string | null;
}

/** One MR/PR with what a review screen shows, the same shape for every forge. */
export interface ReviewDetail {
  /** Markdown, as written on the forge. */
  description: string;
  files: FileChange[];
  pipeline: Job[];
  review: ReviewRow;
  threads: Thread[];
  /** More files or threads exist than were read ([`DETAIL_PAGES`] pages of each). */
  truncated: boolean;
}

/** One review (MR on GitLab, PR on GitHub). */
export interface ReviewItem {
  agent_keys: string[];
  approvals: string[];
  author: string;
  ci: Ci;
  /** `!514` or `#12` */
  display_id: string;
  draft: boolean;
  head_sha: string;
  /** The forge's own id (iid on GitLab). */
  id: number;
  key: string;
  /** `gitlab:group/project` */
  source: string;
  source_branch: string;
  status: ReviewStatus;
  target_branch: string;
  threads: Threads;
  title: string;
  updated_at: string | null;
  url: string;
  worktree_keys: string[];
}

/** One list as served: `{"items": [...]}` (an object, so fields can be added later). */
export interface ReviewItemList {
  items: ReviewItem[];
}

/** One review (MR on GitLab, PR on GitHub). */
export interface ReviewRow {
  approvals: string[];
  author: string;
  ci: Ci;
  /** `!514` or `#12` */
  display_id: string;
  draft: boolean;
  head_sha: string;
  /** The forge's own id (iid on GitLab). */
  id: number;
  /** `gitlab:group/project` */
  source: string;
  source_branch: string;
  status: ReviewStatus;
  target_branch: string;
  threads: Threads;
  title: string;
  updated_at: string | null;
  url: string;
}

export interface ReviewStart {
  project?: string | null;
  /** The MR/PR's id or URL. */
  review: string;
}

export type ReviewStatus = "draft" | "open" | "approved" | "mergeable" | "conflicts" | "ci_failed" | "merged" | "closed";

export interface Send {
  mode?: string | null;
  model?: string | null;
  text: string;
}

/** vCPUs and memory. */
export interface Size {
  mem_mib: number;
  vcpus: number;
}

/** Who started the server: a person (`fleet server start`) or a TUI that found none. */
export type StartedBy = "hand" | {
  tui: {
    pid: number;
  };
};

/** `GET /v1/tasks`: a task with its rolled-up state; its workspaces are in `/v1/workspaces`. */
export interface TaskItem {
  address: string;
  /** Its agents' runs in `/v1/agents`. */
  agent_keys: string[];
  base: string | null;
  branch: string | null;
  context: string | null;
  created_at: string | null;
  /** The record id; `<machine>:<path>` for an untracked task. */
  id: string;
  key: string;
  /** `start` | `review` | `untracked` */
  kind: string;
  last_activity: string | null;
  machine: string | null;
  name: string;
  old_names: string[];
  preset: string | null;
  project: string | null;
  prompt: string | null;
  review: ReviewRow | null;
  review_key: string | null;
  state: TaskState;
  title: string | null;
  untracked: boolean;
  workspace_keys: string[];
  workspaces: WorkspaceView[];
}

/** One list as served: `{"items": [...]}` (an object, so fields can be added later). */
export interface TaskItemList {
  items: TaskItem[];
}

/** `PATCH /v1/tasks/{name}`: any of a new name, title or context. */
export interface TaskPatch {
  context?: string | null;
  name?: string | null;
  title?: string | null;
}

export interface TaskRef {
  /** The task's name after the change. */
  task: string;
}

/** A task's state, rolled up from its agents with the review's verdict on top. */
export type TaskState = "needs_you" | "failed" | "ready" | "merged" | "working" | "idle" | "parked" | "stopped";

export interface TermAdd {
  command?: string | null;
  machine?: string | null;
  /** A terminal of your own workspace (`me`) on the task instead of the address's. */
  mine?: boolean;
  name?: string | null;
}

/** `GET /v1/terminals`. */
export interface TerminalItem {
  address: string;
  command: string | null;
  id: string;
  key: string;
  name: string;
  /** The program is still running (else the shell is back, or the window is gone). */
  running: boolean;
  workspace_key: string;
}

/** One list as served: `{"items": [...]}` (an object, so fields can be added later). */
export interface TerminalItemList {
  items: TerminalItem[];
}

export interface TerminalView {
  address: string;
  command: string | null;
  id: string;
  name: string;
  /** The program is still running (else the shell is back, or the window is gone). */
  running: boolean;
}

export interface Thread {
  comments: Comment[];
  line: number | null;
  /** File and line it is attached to, for a code comment. */
  path: string | null;
  resolvable: boolean;
  resolved: boolean;
}

export interface Threads {
  resolved: number;
  total: number;
  unresolved: number;
}

export interface TodoItem {
  /** `pending`, `in_progress`, `completed`, `cancelled`. */
  status: string;
  text: string;
}

export type ToolStatus = "pending" | "running" | "done" | "error";

/**
 * `GET /v1/workspaces`: one checkout on one machine, its agent record (with `run_key`
 * pointing at its live run) and its terminals.
 */
export interface WorkspaceItem {
  address: string;
  agent: AgentView | null;
  /** The host session (for clients that attach: the TUI, the desktop terminal). */
  host: string;
  id: string;
  key: string;
  /** `windows` | `panes`. */
  layout: Layout;
  local_branch: string | null;
  /** Machine profile, the machine's id and its display name. */
  machine: string;
  machine_id: string;
  machine_name: string;
  name: string;
  path: string;
  /** Steps waiting for an unreachable machine (`rename`, `close`). */
  pending: string[];
  remote: boolean;
  /** The agent's live run in `/v1/agents`. */
  run_key: string | null;
  /**
   * The last line on the agent's screen, as a sandbox published it (local workspaces are
   * asked when a client shows them).
   */
  screen_line?: string | null;
  task_id: string;
  task_key: string;
  terminal_keys: string[];
  terminals: TerminalView[];
  /** The checkout as git sees it (dirty, ahead, behind), when known. */
  worktree: WorktreeRow | null;
  worktree_key: string | null;
}

/** One list as served: `{"items": [...]}` (an object, so fields can be added later). */
export interface WorkspaceItemList {
  items: WorkspaceItem[];
}

/** One checkout of the task's branch on one machine, with its agent and terminals. */
export interface WorkspaceView {
  address: string;
  agent: AgentView | null;
  /** The host session (for clients that attach: the TUI, the desktop terminal). */
  host: string;
  id: string;
  /** `windows` | `panes`. */
  layout: Layout;
  local_branch: string | null;
  /** Machine profile, the machine's id and its display name. */
  machine: string;
  machine_id: string;
  machine_name: string;
  name: string;
  path: string;
  /** Steps waiting for an unreachable machine (`rename`, `close`). */
  pending: string[];
  remote: boolean;
  /**
   * The last line on the agent's screen, as a sandbox published it (local workspaces are
   * asked when a client shows them).
   */
  screen_line?: string | null;
  task_id: string;
  terminals: TerminalView[];
  /** The checkout as git sees it (dirty, ahead, behind), when known. */
  worktree: WorktreeRow | null;
}

/** One git worktree (the main clone included). */
export interface WorktreeItem {
  /** Its agents, needs-you first (the order the tabs show). */
  agent_keys: string[];
  ahead: number;
  behind: number;
  branch: string | null;
  detached: boolean;
  dirty: boolean;
  gc: GcVerdict;
  head: string;
  /**
   * The branch tip is in the project's base branch (local or remote-tracking): merged with
   * a merge commit, fast-forwarded, or no commits of its own yet.
   */
  in_base: boolean;
  is_main: boolean;
  key: string;
  last_activity: string | null;
  /** The machine it is on; `None` = this computer. */
  machine: string | null;
  /**
   * When no open review is on its branch: the merged one(s) the forge reports for it.
   * They are not open reviews, so `/v1/reviews` does not list them.
   */
  merged_reviews: ReviewRow[];
  missing: boolean;
  /** Folder name. */
  name: string;
  overall: Overall;
  pane_keys: string[];
  path: string;
  repo: string;
  /**
   * The one review that decides its status: the first open one, else the first. Points
   * into `/v1/reviews` when it is open; a merged one is in `merged_reviews`.
   */
  review_key: string | null;
  /** The open reviews matched to it (rows of `/v1/reviews`). */
  review_keys: string[];
  upstream: string | null;
}

/** One list as served: `{"items": [...]}` (an object, so fields can be added later). */
export interface WorktreeItemList {
  items: WorktreeItem[];
}

/** One git worktree (the main clone included). */
export interface WorktreeRow {
  ahead: number;
  behind: number;
  branch: string | null;
  detached: boolean;
  dirty: boolean;
  head: string;
  /**
   * The branch tip is in the project's base branch (local or remote-tracking): merged with
   * a merge commit, fast-forwarded, or no commits of its own yet.
   */
  in_base: boolean;
  is_main: boolean;
  /** The machine it is on; `None` = this computer. */
  machine: string | null;
  missing: boolean;
  /** Folder name. */
  name: string;
  path: string;
  repo: string;
  upstream: string | null;
}
