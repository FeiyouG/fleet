// TypeScript copies of the server's lists (crates/fleet-core/src/lists.rs and model.rs).
// Keys are stable strings: `agent:<id>` for an agent of a task (`agent:<machine>:<pid>` for
// one fleet did not start), `pane:<machine>:<target>`, `wt:<machine>:<path>`,
// `<source>!<id>`, `<profile>:<id>`, `task:<id>`, `ws:<id>` and `term:<id>`.

export type Activity =
  | "wait_plan"
  | "wait_question"
  | "wait_permission"
  | "working"
  | "idle"
  | "none";

export type Overall = "needs_you" | "failed" | "ready" | "merged" | "working" | "idle" | "dead";

export type Ci = "passed" | "failed" | "running" | "none";

export type ReviewStatus =
  | "draft"
  | "open"
  | "approved"
  | "mergeable"
  | "conflicts"
  | "ci_failed"
  | "merged"
  | "closed";

export interface Meta {
  taken_at: string | null;
  reviews_fetched_at: string | null;
  warnings: string[];
}

export interface AgentItem {
  key: string;
  worktree_key: string | null;
  pane_key: string | null;
  machine: string | null;
  adapter: string;
  pid: number;
  cwd: string;
  session_id: string | null;
  title: string | null;
  mode: string | null;
  model: string | null;
  activity: Activity;
  running_tool: string | null;
  plan_url: string | null;
  plan_title: string | null;
  port: number | null;
  last_activity: string | null;
  pane_target: string | null;
  pending: string[];
  control_url: string | null;
  /** The agent record this run belongs to (`a_…`); null when fleet did not start it. */
  agent_id: string | null;
  /** `task/workspace`, the same in every client. */
  address: string | null;
}

export interface PaneItem {
  key: string;
  worktree_key: string | null;
  agent_key: string | null;
  machine: string | null;
  session: string;
  window: number;
  window_name: string;
  pane: number;
  pid: number;
  cwd: string;
  command: string;
  title: string;
  attached: boolean;
}

export type GcVerdict = { verdict: "yes" | "no"; reason: string };

export interface ReviewRow {
  source: string;
  id: number;
  display_id: string;
  title: string;
  author: string;
  source_branch: string;
  target_branch: string;
  draft: boolean;
  ci: Ci;
  approvals: string[];
  threads: { total: number; resolved: number; unresolved: number };
  status: ReviewStatus;
  head_sha: string;
  url: string;
  updated_at: string | null;
}

export interface WorktreeItem {
  key: string;
  overall: Overall;
  gc: GcVerdict;
  agent_keys: string[];
  pane_keys: string[];
  review_keys: string[];
  review_key: string | null;
  merged_reviews: ReviewRow[];
  last_activity: string | null;
  machine: string | null;
  repo: string;
  path: string;
  name: string;
  branch: string | null;
  head: string;
  upstream: string | null;
  ahead: number;
  behind: number;
  dirty: boolean;
  detached: boolean;
  is_main: boolean;
  missing: boolean;
  in_base: boolean;
}

export interface ReviewItem extends ReviewRow {
  key: string;
  worktree_keys: string[];
  agent_keys: string[];
}

export type MachineState =
  | { state: "running" }
  | { state: "starting" }
  | { state: "paused"; by: "idle" | "max_run" | "user" }
  | { state: "stopped" }
  | { state: "cooldown"; until: string }
  | { state: "error"; reason: string }
  | { state: "gone" };

export interface MachineItem {
  key: string;
  profile: string;
  tasks: string[];
  provider: string;
  id: string;
  name: string;
  state: MachineState;
  size: { vcpus: number; mem_mib: number } | null;
  cost_usd: number | null;
  created_at: string | null;
  metadata: Record<string, string>;
}

export type TaskState =
  | "needs_you"
  | "failed"
  | "ready"
  | "merged"
  | "working"
  | "idle"
  | "parked"
  | "stopped";

/** A workspace's agent record; `run` is filled in from `/v1/agents` by the store. */
export interface AgentView {
  id: string;
  name: string;
  address: string;
  harness: string;
  profile: string;
  model: string | null;
  mode: string | null;
  conversation_id: string | null;
  activity: Activity;
  /** `stopped` (by you) or `crashed (exit 1)`; null while it runs. */
  stopped: string | null;
  paused: boolean;
  untracked: boolean;
}

/** `GET /v1/tasks`: a task with its review; its workspaces are in `/v1/workspaces`. */
export interface TaskItem {
  key: string;
  address: string;
  workspace_keys: string[];
  agent_keys: string[];
  review_key: string | null;
  id: string;
  name: string;
  old_names: string[];
  project: string | null;
  /** `start` | `review` | `untracked`. */
  kind: string;
  branch: string | null;
  base: string | null;
  title: string | null;
  prompt: string | null;
  context: string | null;
  preset: string | null;
  machine: string | null;
  review: ReviewRow | null;
  state: TaskState;
  untracked: boolean;
  created_at: string | null;
  last_activity: string | null;
}

/** `GET /v1/workspaces`: one checkout on one machine, its agent and terminals. */
export interface WorkspaceItem {
  key: string;
  task_key: string;
  worktree_key: string | null;
  /** The agent's live run in `/v1/agents`. */
  run_key: string | null;
  terminal_keys: string[];
  id: string;
  task_id: string;
  name: string;
  address: string;
  machine: string;
  machine_id: string;
  machine_name: string;
  remote: boolean;
  path: string;
  local_branch: string | null;
  worktree: Omit<WorktreeItem, "key" | "overall" | "gc" | "agent_keys" | "pane_keys" | "review_keys" | "review_key" | "merged_reviews" | "last_activity"> | null;
  agent: AgentView | null;
  pending: string[];
  /** The agent's last screen line as its sandbox published it (sandboxes only). */
  screen_line?: string | null;
  host: string;
}

/** `GET /v1/terminals`. */
export interface TerminalItem {
  key: string;
  workspace_key: string;
  id: string;
  name: string;
  address: string;
  command: string | null;
  running: boolean;
}

export interface Lists {
  meta: Meta;
  agents: AgentItem[];
  panes: PaneItem[];
  worktrees: WorktreeItem[];
  reviews: ReviewItem[];
  machines: MachineItem[];
  tasks: TaskItem[];
  workspaces: WorkspaceItem[];
  terminals: TerminalItem[];
  projects: ProjectItem[];
}

/** `GET /v1/projects`: a project's pin and place in the user's order (fleet state). */
export interface ProjectItem {
  key: string;
  name: string;
  pinned: boolean;
  position: number;
}

export type ListName = keyof Lists;

export const LIST_NAMES: ListName[] = [
  "meta",
  "agents",
  "panes",
  "worktrees",
  "reviews",
  "machines",
  "tasks",
  "workspaces",
  "terminals",
  "projects",
];

// GET /v1/reviews/{key}
export interface Job {
  name: string;
  stage: string | null;
  status: string;
  url: string | null;
}
export interface Comment {
  author: string;
  body: string;
  created_at: string | null;
}
export interface Thread {
  resolved: boolean;
  resolvable: boolean;
  path: string | null;
  line: number | null;
  comments: Comment[];
}
export interface FileChange {
  path: string;
  old_path: string | null;
  status: string;
  added: number;
  removed: number;
  diff: string;
  truncated: boolean;
}
export interface ReviewDetail {
  review: ReviewRow;
  description: string;
  pipeline: Job[];
  threads: Thread[];
  files: FileChange[];
  /** More files or threads exist than were read (500 of each). */
  truncated: boolean;
}

// The window's own view settings (crates/fleet-core/src/views.rs; spec: views,
// "Client-owned view settings"). Project order and pins come from the `projects` list.
export type Group = "project" | "status" | "machine" | "none";
export type Sort = "status" | "updated" | "created" | "name";
export type StatusFilter = "needs_you" | "working" | "idle" | "ready" | "failed" | "merged";
export interface ViewPrefs {
  group: Group;
  sort: Sort;
  status: StatusFilter | null;
  collapsed: string[];
}
export interface Views {
  tasks: ViewPrefs;
  agents: ViewPrefs;
  worktrees: ViewPrefs;
  reviews: ViewPrefs;
  machines: ViewPrefs;
  projects: { order: string[]; pinned: string[] };
}
/** The views, Tasks first (spec: task-ui, "Tasks first"). */
export type ViewName = "tasks" | "agents" | "machines" | "reviews";

// Dialog data from the shell (actions.rs)
export interface ConfigInfo {
  projects: { name: string; reviews: string | null; base: string }[];
  agents: string[];
  default_agent: string;
  default_mode: string;
  machines: string[];
  default_machine: string;
  tasks: { name: string; label: string; on: string }[];
  default_preset: string;
  warnings: string[];
}

/** `fleet close <address>`'s plan, kept under `token` until confirmed. */
export interface AddrClosePreview {
  token: number;
  address: string;
  lines: string[];
  blockers: string[];
  blocked: boolean;
  parks: boolean;
}
export interface ClosePreview {
  token: number;
  title: string;
  steps: [string, string][];
  notes: string[];
  blockers: string[];
  blocked: boolean;
  refusal: string | null;
}
