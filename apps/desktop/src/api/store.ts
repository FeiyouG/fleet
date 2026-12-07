// Joins the lists by key into the rows each view shows. This is the app's only join point; the
// TUI does the same in Rust (crates/fleet-core/src/lists.rs `assemble`).
import type {
  AgentItem,
  Lists,
  MachineItem,
  PaneItem,
  ReviewItem,
  ReviewRow,
  TaskItem,
  TerminalItem,
  WorkspaceItem,
  WorktreeItem,
} from "./types";

export interface Index {
  agents: Map<string, AgentItem>;
  panes: Map<string, PaneItem>;
  worktrees: Map<string, WorktreeItem>;
  reviews: Map<string, ReviewItem>;
  tasks: Map<string, TaskItem>;
  workspaces: Map<string, WorkspaceItem>;
  terminals: Map<string, TerminalItem>;
  /** The task each agent run belongs to (by agent key). */
  taskOfAgent: Map<string, TaskItem>;
  /** The workspace each agent run belongs to (by agent key). */
  wsOfAgent: Map<string, WorkspaceItem>;
  /** The task whose workspace checks out a worktree (by worktree key). */
  taskOfWorktree: Map<string, TaskItem>;
  /** This computer's machine name (the `local` machine), `laptop` when unknown. */
  local: string;
}

export function index(l: Lists): Index {
  const by = <T extends { key: string }>(v: T[]) => new Map(v.map((x) => [x.key, x]));
  const tasks = by(l.tasks ?? []);
  const workspaces = by(l.workspaces ?? []);
  const taskOfAgent = new Map<string, TaskItem>();
  const wsOfAgent = new Map<string, WorkspaceItem>();
  const taskOfWorktree = new Map<string, TaskItem>();
  for (const t of l.tasks ?? []) for (const k of t.agent_keys) taskOfAgent.set(k, t);
  for (const w of l.workspaces ?? []) {
    const t = tasks.get(w.task_key);
    if (w.run_key) wsOfAgent.set(w.run_key, w);
    if (t && w.worktree_key && !taskOfWorktree.has(w.worktree_key)) taskOfWorktree.set(w.worktree_key, t);
  }
  return {
    agents: by(l.agents),
    panes: by(l.panes),
    worktrees: by(l.worktrees),
    reviews: by(l.reviews),
    tasks,
    workspaces,
    terminals: by(l.terminals ?? []),
    taskOfAgent,
    wsOfAgent,
    taskOfWorktree,
    local: l.machines.find((m) => m.provider === "local")?.name ?? "laptop",
  };
}

export const machineName = (ix: Index, m: string | null) => m ?? ix.local;

/** A task's workspaces, in the order the server lists them. */
export function workspacesOf(ix: Index, t: TaskItem): WorkspaceItem[] {
  return t.workspace_keys.map((k) => ix.workspaces.get(k)).filter((w): w is WorkspaceItem => !!w);
}

/** The live run of a workspace's agent, if it runs. */
export function runOf(ix: Index, w: WorkspaceItem): AgentItem | undefined {
  return w.run_key ? ix.agents.get(w.run_key) : undefined;
}

export function terminalsOf(ix: Index, w: WorkspaceItem): TerminalItem[] {
  return w.terminal_keys.map((k) => ix.terminals.get(k)).filter((t): t is TerminalItem => !!t);
}

/** Every terminal of a task, labelled `<workspace>/<terminal>` by their address. */
export function taskTerminals(ix: Index, t: TaskItem): { ws: WorkspaceItem; term: TerminalItem }[] {
  return workspacesOf(ix, t).flatMap((ws) => terminalsOf(ix, ws).map((term) => ({ ws, term })));
}

/** Workspaces with an agent, the most urgent first (a waiting one, then working, …). */
export function agentWorkspaces(ix: Index, t: TaskItem): WorkspaceItem[] {
  const rank = (w: WorkspaceItem) => {
    const a = runOf(ix, w)?.activity ?? w.agent?.activity ?? "none";
    return a.startsWith("wait") ? 0 : a === "working" ? 1 : a === "idle" ? 2 : 3;
  };
  return workspacesOf(ix, t)
    .filter((w) => w.agent)
    .sort((a, b) => rank(a) - rank(b));
}

/** A worktree's reviews: the open ones it points at, else the merged ones it carries. */
export function reviewsOf(ix: Index, w: WorktreeItem): ReviewRow[] {
  const open = w.review_keys
    .map((k) => ix.reviews.get(k))
    .filter((r): r is ReviewItem => !!r);
  return [...open, ...w.merged_reviews];
}

const done = (r: ReviewRow) => r.status === "merged" || r.status === "closed";

/** The review that decides a worktree's status: the first open one, else the first. */
export function primaryReview(ix: Index, w: WorktreeItem): ReviewRow | null {
  const rs = reviewsOf(ix, w);
  return rs.find((r) => !done(r)) ?? rs[0] ?? null;
}

export function agentsOf(ix: Index, w: WorktreeItem): AgentItem[] {
  return w.agent_keys.map((k) => ix.agents.get(k)).filter((a): a is AgentItem => !!a);
}

export const reviewKey = (r: ReviewRow) => `${r.source}!${r.id}`;

export function machineRunning(m: MachineItem): boolean {
  return m.state.state === "running";
}

/** Is the machine of a workspace awake? A paused sandbox is only woken by a click. */
export function awake(l: Lists, w: WorkspaceItem): boolean {
  if (!w.remote) return true;
  const m = l.machines.find((x) => x.id === w.machine_id || x.name === w.machine_name);
  return !m || m.state.state === "running";
}
