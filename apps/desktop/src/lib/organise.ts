// Group, sort and filter the rows of a view: the same rules as the TUI
// (crates/fleet/src/tui/tabs/mod.rs `group_items`, crates/fleet-core/src/views.rs), reading
// and writing the same views.json, so both show the same organisation.
import type {
  Activity,
  Group,
  Overall,
  ReviewStatus,
  Sort,
  StatusFilter,
  ViewPrefs,
  Views,
} from "@/api/types";

export const STATUS_ORDER: StatusFilter[] = [
  "needs_you",
  "working",
  "idle",
  "ready",
  "failed",
  "merged",
];
export const GROUPS: Group[] = ["project", "status", "machine", "none"];
export const SORTS: Sort[] = ["status", "updated", "created", "name"];
export const OUTSIDE = "outside projects";

export const defaultPrefs = (): ViewPrefs => ({
  group: "project",
  sort: "status",
  status: null,
  collapsed: [],
});

export const defaultViews = (): Views => ({
  tasks: defaultPrefs(),
  agents: defaultPrefs(),
  worktrees: defaultPrefs(),
  reviews: defaultPrefs(),
  machines: defaultPrefs(),
  projects: { order: [], pinned: [] },
});

export function bucketOverall(o: Overall): StatusFilter {
  switch (o) {
    case "needs_you":
      return "needs_you";
    case "failed":
      return "failed";
    case "ready":
      return "ready";
    case "merged":
      return "merged";
    case "working":
      return "working";
    default:
      return "idle";
  }
}

/** An agent's own state first (waiting, working), else its worktree's. */
export function bucketAgent(a: Activity, overall: Overall): StatusFilter {
  if (a.startsWith("wait")) return "needs_you";
  if (a === "working") return "working";
  const b = bucketOverall(overall);
  return b === "needs_you" || b === "working" ? "idle" : b;
}

/** A review without a local worktree, by its own status. */
export function bucketReview(s: ReviewStatus): StatusFilter {
  switch (s) {
    case "merged":
      return "merged";
    case "ci_failed":
    case "conflicts":
      return "failed";
    case "approved":
    case "mergeable":
      return "ready";
    case "closed":
      return "idle";
    default:
      return "working";
  }
}

/** Project names in display order: pinned first, then your order, then config order. */
export function arrange(names: string[], p: Views["projects"]): string[] {
  const rank = (n: string) => [
    p.pinned.includes(n) ? 0 : 1,
    p.order.includes(n) ? p.order.indexOf(n) : Infinity,
    names.indexOf(n),
  ];
  return [...names].sort((a, b) => {
    const x = rank(a);
    const y = rank(b);
    for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] < y[i] ? -1 : 1;
    return 0;
  });
}

/** Move a project one place up (-1) or down (+1) in the displayed order. */
export function shift(names: string[], p: Views["projects"], name: string, d: -1 | 1) {
  const cur = arrange(names, p);
  const i = cur.indexOf(name);
  const j = i + d;
  if (i < 0 || j < 0 || j >= cur.length) return p;
  [cur[i], cur[j]] = [cur[j], cur[i]];
  return { ...p, order: cur };
}

export function togglePin(p: Views["projects"], name: string): Views["projects"] {
  return p.pinned.includes(name)
    ? { ...p, pinned: p.pinned.filter((x) => x !== name) }
    : { ...p, pinned: [...p.pinned, name] };
}

export interface Row<T> {
  key: string;
  project: string | null;
  status: StatusFilter;
  machine: string;
  /** For sort: severity (lower first), updated and created (ms), name. */
  severity: number;
  updated: number;
  created: number;
  name: string;
  data: T;
}

export interface Section<T> {
  /** The fold label (a project name, `NEEDS YOU`, a machine name); `null` = no sections. */
  label: string | null;
  /** What the section header shows: the label in sentence case for statuses and "Outside
   *  projects"; project and machine names exactly as they are. */
  title: string | null;
  kind: "project" | "outside" | "status" | "machine" | "none";
  pinned: boolean;
  rows: Row<T>[];
}

export function sortRows<T>(rows: Row<T>[], sort: Sort): Row<T>[] {
  const v = [...rows];
  const cmp: Record<Sort, (a: Row<T>, b: Row<T>) => number> = {
    status: (a, b) => a.severity - b.severity || b.updated - a.updated || a.name.localeCompare(b.name),
    updated: (a, b) => b.updated - a.updated,
    created: (a, b) => b.created - a.created,
    name: (a, b) => a.name.localeCompare(b.name),
  };
  return v.sort(cmp[sort]);
}

/**
 * Filter `rows` to the view's status, sort them, and cut them into sections.
 * `projects` are the project sections to show, already arranged (see `arrange`), each with
 * its pin. `scoped` = one project is picked, so there is no project level.
 */
export function organise<T>(
  rows: Row<T>[],
  prefs: ViewPrefs,
  projects: { name: string; pinned: boolean }[],
  local: string,
  scoped = false,
): Section<T>[] {
  let rest = sortRows(
    rows.filter((r) => !prefs.status || r.status === prefs.status),
    prefs.sort,
  );
  const take = (f: (r: Row<T>) => boolean) => {
    const mine = rest.filter(f);
    rest = rest.filter((r) => !f(r));
    return mine;
  };
  const group = prefs.group === "project" && scoped ? "none" : prefs.group;
  const out: Section<T>[] = [];
  switch (group) {
    case "none":
      return [{ label: null, title: null, kind: "none", pinned: false, rows: rest }];
    case "project": {
      for (const p of projects) {
        out.push({
          label: p.name,
          title: p.name,
          kind: "project",
          pinned: p.pinned,
          rows: take((r) => r.project === p.name),
        });
      }
      if (rest.length)
        out.push({ label: OUTSIDE, title: sentence(OUTSIDE), kind: "outside", pinned: false, rows: rest });
      return out;
    }
    case "status": {
      for (const s of STATUS_ORDER) {
        const mine = take((r) => r.status === s);
        if (mine.length) {
          const label = s.replace("_", " ").toUpperCase();
          out.push({ label, title: sentence(label), kind: "status", pinned: false, rows: mine });
        }
      }
      return out;
    }
    case "machine": {
      const ms = [...new Set(rest.map((r) => r.machine))].sort((a, b) =>
        a === local ? -1 : b === local ? 1 : a.localeCompare(b),
      );
      for (const m of ms)
        out.push({ label: m, title: m, kind: "machine", pinned: false, rows: take((r) => r.machine === m) });
      return out;
    }
  }
}

/** `NEEDS YOU` → `Needs you`. */
const sentence = (s: string) => s.charAt(0).toUpperCase() + s.slice(1).toLowerCase();

/** A free-text filter over a row's searchable words (the TUI's `/`). */
export function matches(words: string, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  const hay = words.toLowerCase();
  return q.split(/\s+/).every((w) => hay.includes(w));
}
