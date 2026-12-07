// TypeScript copies of the server's lists (crates/fleet-core/src/lists.rs and model.rs).
// Keys are stable strings: `agent:<machine>:<pid>`, `pane:<machine>:<target>`,
// `wt:<machine>:<path>`, `<source>!<id>`, `<profile>:<id>`, and the slug for a task.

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

export interface TaskItem {
  key: string;
  slug: string;
  preset: string | null;
  machine: string;
  machine_id: string;
  path: string;
  tmux_session: string;
  created_at: string | null;
}

export interface Lists {
  meta: Meta;
  agents: AgentItem[];
  panes: PaneItem[];
  worktrees: WorktreeItem[];
  reviews: ReviewItem[];
  machines: MachineItem[];
  tasks: TaskItem[];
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

// views.json (crates/fleet-core/src/views.rs)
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
  agents: ViewPrefs;
  worktrees: ViewPrefs;
  reviews: ViewPrefs;
  machines: ViewPrefs;
  projects: { order: string[]; pinned: string[] };
}
export type ViewName = "agents" | "worktrees" | "machines" | "reviews";

// Dialog data from the shell (actions.rs)
export interface ConfigInfo {
  projects: { name: string; reviews: string | null; base: string }[];
  agents: string[];
  default_agent: string;
  default_mode: string;
  machines: string[];
  default_machine: string;
  tasks: { name: string; label: string; on: string }[];
  warnings: string[];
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
