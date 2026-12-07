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
  WorktreeItem,
} from "./types";

export interface Index {
  agents: Map<string, AgentItem>;
  panes: Map<string, PaneItem>;
  worktrees: Map<string, WorktreeItem>;
  reviews: Map<string, ReviewItem>;
  tasksByPath: Map<string, TaskItem>;
  /// This computer's machine name (the `local` machine), `laptop` when unknown.
  local: string;
}

export function index(l: Lists): Index {
  const by = <T extends { key: string }>(v: T[]) => new Map(v.map((x) => [x.key, x]));
  return {
    agents: by(l.agents),
    panes: by(l.panes),
    worktrees: by(l.worktrees),
    reviews: by(l.reviews),
    tasksByPath: new Map(l.tasks.map((t) => [t.path, t])),
    local: l.machines.find((m) => m.provider === "local")?.name ?? "laptop",
  };
}

export const machineName = (ix: Index, m: string | null) => m ?? ix.local;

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

/** The fleet task that lives in a worktree (for its created date and slug). */
export const taskOf = (ix: Index, path: string | undefined) =>
  path ? ix.tasksByPath.get(path) : undefined;

/** The name actions take for a worktree or an agent outside any worktree. */
export function actionName(w: WorktreeItem | undefined, a: AgentItem | undefined): string {
  return w?.name ?? a?.cwd ?? "";
}

export function machineRunning(m: MachineItem): boolean {
  return m.state.state === "running";
}
