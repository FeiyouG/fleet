// macOS banners on transitions into a state that needs you (spec: task-ui, "Notifications
// name the agent"): an agent starts waiting (plan, question, permission) or crashes, named by
// its address; a task turns failed or ready. At most one banner per agent or task every 5
// minutes. Same rules as the TUI (crates/fleet/src/tui/notify.rs).
import type { Activity, Lists, TaskState } from "@/api/types";

export const COOLDOWN_MS = 5 * 60_000;

export interface Banner {
  key: string;
  title: string;
  body: string;
  /** What a click opens: the task, on the tab that answers it. */
  open: { task: string; ws?: string; tab: "plan" | "workspaces" | "overview" };
}

const WHAT: Partial<Record<Activity, string>> = {
  wait_plan: "plan",
  wait_question: "question",
  wait_permission: "permission",
};

interface Seen {
  agents: Map<string, { activity: Activity; crashed: boolean }>;
  tasks: Map<string, TaskState>;
}

export class Notifier {
  private prev: Seen | null = null;
  private last = new Map<string, number>();

  private due(key: string, now: number): boolean {
    if (now - (this.last.get(key) ?? -Infinity) < COOLDOWN_MS) return false;
    this.last.set(key, now);
    return true;
  }

  /** The banners to show for this snapshot (none for the first one). */
  observe(l: Lists, now = Date.now()): Banner[] {
    const runs = new Map(l.agents.map((a) => [a.key, a]));
    const next: Seen = { agents: new Map(), tasks: new Map() };
    const out: Banner[] = [];
    for (const w of l.workspaces ?? []) {
      if (!w.agent || !w.address) continue;
      const run = w.run_key ? runs.get(w.run_key) : undefined;
      const activity = run?.activity ?? w.agent.activity;
      const crashed = !!w.agent.stopped?.startsWith("crashed");
      const before = this.prev?.agents.get(w.key);
      if (before) {
        const what = WHAT[activity];
        const newlyWaiting = !!what && before.activity !== activity;
        const newlyCrashed = crashed && !before.crashed;
        if ((newlyWaiting || newlyCrashed) && this.due(w.key, now)) {
          out.push({
            key: w.key,
            title: `${w.address}: ${newlyCrashed ? w.agent.stopped : what}`,
            body: run?.pending.join(" · ") || run?.plan_title || run?.title || "",
            open: {
              task: w.task_key,
              ws: w.key,
              tab: newlyCrashed ? "workspaces" : activity === "wait_plan" ? "plan" : "workspaces",
            },
          });
        }
      }
      next.agents.set(w.key, { activity, crashed });
    }
    for (const t of l.tasks ?? []) {
      if (t.untracked) continue;
      const before = this.prev?.tasks.get(t.key);
      if (before && before !== t.state && (t.state === "failed" || t.state === "ready") && this.due(t.key, now)) {
        out.push({
          key: t.key,
          title: `${t.name}: ${t.state}`,
          body: t.review ? `${t.review.display_id} ${t.review.title}` : (t.title ?? ""),
          open: { task: t.key, tab: "overview" },
        });
      }
      next.tasks.set(t.key, t.state);
    }
    this.prev = next;
    return out;
  }
}
