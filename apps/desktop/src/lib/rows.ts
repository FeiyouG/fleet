// The rows of each view, built from the lists: what each row shows, what it groups and sorts
// by. Mirrors the TUI tabs (crates/fleet/src/tui/tabs/{tasks,agents,reviews}.rs).
import { machineName, workspacesOf, type Index } from "@/api/store";
import type {
  Activity,
  AgentItem,
  Lists,
  MachineItem,
  ReviewItem,
  ReviewRow,
  TaskItem,
  TaskState,
  WorkspaceItem,
  WorktreeItem,
} from "@/api/types";
import { bucketAgent, bucketReview, type Row } from "./organise";
import type { StatusFilter } from "@/api/types";

/** What a row stands for; the detail panel opens it. `ws` is the workspace a row is about
 *  (an Agents row), so two agents of one task are two rows. */
export type Sel =
  | { kind: "task"; task: string; ws?: string }
  | { kind: "review"; key: string }
  | { kind: "machine"; key: string };

/** Same row? Two agents of one task are different rows; a task row matches its task. */
export function sameSel(a: Sel | null, b: Sel): boolean {
  if (!a || a.kind !== b.kind) return false;
  if (a.kind === "task" && b.kind === "task") {
    if (a.task !== b.task) return false;
    return !a.ws || !b.ws || a.ws === b.ws;
  }
  return "key" in a && "key" in b && a.key === b.key;
}

export interface TaskRow {
  sel: Sel;
  task?: TaskItem;
  workspaces: WorkspaceItem[];
  /** An Agents row: its run and workspace. */
  agent?: AgentItem;
  ws?: WorkspaceItem;
  review: ReviewRow | null;
}

export interface ReviewRowData {
  sel: Sel;
  review: ReviewItem;
  worktrees: WorktreeItem[];
  agents: AgentItem[];
  /** The open review task of this MR, if any. */
  task?: TaskItem;
}

const ACTIVITY_ORDER: Activity[] = [
  "wait_plan",
  "wait_question",
  "wait_permission",
  "working",
  "idle",
  "none",
];
const STATE_ORDER: TaskState[] = [
  "needs_you",
  "failed",
  "ready",
  "merged",
  "working",
  "idle",
  "stopped",
  "parked",
];
const t = (s: string | null | undefined) => (s ? Date.parse(s) : 0);
const base = (p: string) => p.split("/").filter(Boolean).pop() ?? p;

export function words(...v: (string | null | undefined)[]) {
  return v.filter(Boolean).join(" ");
}

/** A task's status bucket (the shared status filter). */
export function bucketTask(s: TaskState): StatusFilter {
  switch (s) {
    case "needs_you":
    case "failed":
    case "ready":
    case "merged":
    case "working":
      return s;
    default:
      return "idle";
  }
}

/** The machine a task's row groups under: its first sandbox, else this computer. */
function taskMachine(ix: Index, ws: WorkspaceItem[]): string {
  return ws.find((w) => w.remote)?.machine_name ?? ix.local;
}

/** Tasks view: one row per task (parked and untracked included). */
export function taskRows(l: Lists, ix: Index): Row<TaskRow>[] {
  return (l.tasks ?? []).map((task) => {
    const wss = workspacesOf(ix, task);
    return {
      key: task.key,
      project: task.project,
      status: bucketTask(task.state),
      machine: taskMachine(ix, wss),
      severity: STATE_ORDER.indexOf(task.state),
      updated: t(task.last_activity),
      created: t(task.created_at),
      name: task.name,
      data: { sel: { kind: "task", task: task.key }, task, workspaces: wss, review: task.review },
    };
  });
}

/** Agents view: every agent of every task, most urgent first. */
export function agentRows(l: Lists, ix: Index): Row<TaskRow>[] {
  return l.agents.map((a) => {
    const task = ix.taskOfAgent.get(a.key);
    const ws = ix.wsOfAgent.get(a.key);
    return {
      key: a.key,
      project: task?.project ?? null,
      status: bucketAgent(a.activity, "idle"),
      machine: machineName(ix, a.machine),
      severity: ACTIVITY_ORDER.indexOf(a.activity),
      updated: t(a.last_activity),
      created: t(task?.created_at),
      name: a.address ?? task?.name ?? base(a.cwd),
      data: {
        sel: { kind: "task", task: task?.key ?? "", ws: ws?.key ?? a.key },
        task,
        workspaces: ws ? [ws] : [],
        agent: a,
        ws,
        review: task?.review ?? null,
      },
    };
  });
}

const REVIEW_SEVERITY: Record<string, number> = {
  ci_failed: 0,
  conflicts: 0,
  open: 1,
  approved: 2,
  mergeable: 2,
  draft: 3,
};

export function reviewRows(
  l: Lists,
  ix: Index,
  projects: { name: string; reviews: string | null }[],
): Row<ReviewRowData>[] {
  return l.reviews.map((r) => {
    const wts = r.worktree_keys
      .map((k) => ix.worktrees.get(k))
      .filter((w): w is WorktreeItem => !!w);
    const ags = r.agent_keys.map((k) => ix.agents.get(k)).filter((a): a is AgentItem => !!a);
    const task = (l.tasks ?? []).find((x) => x.review_key === r.key && !x.untracked);
    return {
      key: r.key,
      project: projects.find((p) => p.reviews === r.source)?.name ?? wts[0]?.repo ?? null,
      status: task ? bucketTask(task.state) : bucketReview(r.status),
      machine: wts[0] ? machineName(ix, wts[0].machine) : "no worktree",
      severity: REVIEW_SEVERITY[r.status] ?? 4,
      updated: t(r.updated_at),
      // Newest review first: forge numbers only go up.
      created: r.id,
      name: r.title,
      data: { sel: { kind: "review", key: r.key }, review: r, worktrees: wts, agents: ags, task },
    };
  });
}

/** Machines by provider (the TUI's Machines tab: provider → machine). */
export function machinesByProvider(l: Lists): [string, MachineItem[]][] {
  const m = new Map<string, MachineItem[]>();
  for (const x of l.machines) m.set(x.provider, [...(m.get(x.provider) ?? []), x]);
  return [...m.entries()].sort(([a], [b]) => (a === "local" ? -1 : b === "local" ? 1 : a.localeCompare(b)));
}
