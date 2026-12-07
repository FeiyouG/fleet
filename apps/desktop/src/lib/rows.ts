// The rows of each view, built from the lists: what each row shows, what it groups and sorts
// by. Mirrors the TUI tabs (crates/fleet/src/tui/tabs/{agents,worktrees,reviews}.rs).
import { agentsOf, machineName, primaryReview, taskOf, type Index } from "@/api/store";
import type {
  Activity,
  AgentItem,
  Lists,
  MachineItem,
  ReviewItem,
  ReviewRow,
  WorktreeItem,
} from "@/api/types";
import { bucketAgent, bucketOverall, bucketReview, type Row } from "./organise";

/** What a row stands for; the detail panel opens it. */
export type Sel =
  | { kind: "task"; worktree?: string; agent?: string }
  | { kind: "review"; key: string }
  | { kind: "machine"; key: string };

/** Same row? Two agents in one worktree are two rows (compare agents when both have one). */
export function sameSel(a: Sel | null, b: Sel): boolean {
  if (!a || a.kind !== b.kind) return false;
  if (a.kind === "task" && b.kind === "task") {
    if (a.agent && b.agent) return a.agent === b.agent;
    return a.worktree ? a.worktree === b.worktree : a.agent === b.agent;
  }
  return "key" in a && "key" in b && a.key === b.key;
}

export interface TaskRow {
  sel: Sel;
  worktree?: WorktreeItem;
  agent?: AgentItem;
  agents: AgentItem[];
  review: ReviewRow | null;
}

export interface ReviewRowData {
  sel: Sel;
  review: ReviewItem;
  worktrees: WorktreeItem[];
  agents: AgentItem[];
}

const ACTIVITY_ORDER: Activity[] = [
  "wait_plan",
  "wait_question",
  "wait_permission",
  "working",
  "idle",
  "none",
];
const OVERALL_ORDER = ["needs_you", "failed", "ready", "merged", "working", "idle", "dead"];
const t = (s: string | null | undefined) => (s ? Date.parse(s) : 0);
const base = (p: string) => p.split("/").filter(Boolean).pop() ?? p;

export function words(...v: (string | null | undefined)[]) {
  return v.filter(Boolean).join(" ");
}

export function agentRows(l: Lists, ix: Index): Row<TaskRow>[] {
  return l.agents.map((a) => {
    const w = a.worktree_key ? ix.worktrees.get(a.worktree_key) : undefined;
    return {
      key: a.key,
      project: w?.repo ?? null,
      status: bucketAgent(a.activity, w?.overall ?? "idle"),
      machine: machineName(ix, a.machine),
      severity: ACTIVITY_ORDER.indexOf(a.activity),
      updated: t(a.last_activity),
      created: t(taskOf(ix, w?.path)?.created_at),
      name: w?.name ?? base(a.cwd),
      data: {
        sel: { kind: "task", worktree: w?.key, agent: a.key },
        worktree: w,
        agent: a,
        agents: [a],
        review: w ? primaryReview(ix, w) : null,
      },
    };
  });
}

export function worktreeRows(l: Lists, ix: Index): Row<TaskRow>[] {
  const wts: Row<TaskRow>[] = l.worktrees.map((w) => {
    const ags = agentsOf(ix, w);
    return {
      key: w.key,
      project: w.repo,
      status: bucketOverall(w.overall),
      machine: machineName(ix, w.machine),
      severity: OVERALL_ORDER.indexOf(w.overall),
      updated: t(w.last_activity),
      created: t(taskOf(ix, w.path)?.created_at),
      name: w.name,
      data: {
        sel: { kind: "task", worktree: w.key, agent: ags[0]?.key },
        worktree: w,
        agent: ags[0],
        agents: ags,
        review: primaryReview(ix, w),
      },
    };
  });
  // Agents outside every project, listed as agents (the TUI's "outside projects").
  const outside: Row<TaskRow>[] = l.agents
    .filter((a) => !a.worktree_key)
    .map((a) => ({
      key: a.key,
      project: null,
      status: bucketAgent(a.activity, "idle"),
      machine: machineName(ix, a.machine),
      severity: 0,
      updated: t(a.last_activity),
      created: 0,
      name: base(a.cwd),
      data: { sel: { kind: "task", agent: a.key }, agent: a, agents: [a], review: null },
    }));
  return [...wts, ...outside];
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
    return {
      key: r.key,
      project: projects.find((p) => p.reviews === r.source)?.name ?? wts[0]?.repo ?? null,
      status: wts[0] ? bucketOverall(wts[0].overall) : bucketReview(r.status),
      machine: wts[0] ? machineName(ix, wts[0].machine) : "no worktree",
      severity: REVIEW_SEVERITY[r.status] ?? 4,
      updated: t(r.updated_at),
      // Newest review first: forge numbers only go up.
      created: r.id,
      name: r.title,
      data: { sel: { kind: "review", key: r.key }, review: r, worktrees: wts, agents: ags },
    };
  });
}

/** Machines by provider (the TUI's Machines tab: provider → machine). */
export function machinesByProvider(l: Lists): [string, MachineItem[]][] {
  const m = new Map<string, MachineItem[]>();
  for (const x of l.machines) m.set(x.provider, [...(m.get(x.provider) ?? []), x]);
  return [...m.entries()].sort(([a], [b]) => (a === "local" ? -1 : b === "local" ? 1 : a.localeCompare(b)));
}
