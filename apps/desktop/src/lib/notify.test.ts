import { describe, expect, it } from "vitest";
import type { Lists, TaskState } from "@/api/types";
import { fixture } from "./fixture";
import { COOLDOWN_MS, Notifier } from "./notify";

/** The rows fixture with `fix-a/claude` doing `activity` (or stopped) and the task in `state`. */
function at(activity: string, state: TaskState = "working", stopped: string | null = null): Lists {
  const l = fixture();
  l.agents = l.agents.map((a) => (a.key === "agent:a_claude" ? { ...a, activity: activity as never, pending: ["bash: rm -rf build"] } : a));
  l.workspaces = l.workspaces.map((w) =>
    w.key === "ws:w_claude" && w.agent ? { ...w, run_key: stopped ? null : w.run_key, agent: { ...w.agent, stopped } } : w,
  );
  l.tasks = l.tasks.map((t) => (t.key === "task:t_1" ? { ...t, state } : t));
  return l;
}

describe("Notifier", () => {
  it("names the agent by address and opens the tab that answers it", () => {
    const n = new Notifier();
    expect(n.observe(at("working"), 0)).toEqual([]);
    const q = n.observe(at("wait_question", "needs_you"), 1000);
    expect(q).toHaveLength(1);
    expect(q[0].title).toBe("fix-a/claude: question");
    expect(q[0].open).toEqual({ task: "task:t_1", ws: "ws:w_claude", tab: "workspaces" });
    expect(n.observe(at("wait_question", "needs_you"), 2000)).toEqual([]);
  });

  it("a plan opens Plan; a crash is named; one banner per cooldown", () => {
    const n = new Notifier();
    n.observe(at("working"), 0);
    const p = n.observe(at("wait_plan", "needs_you"), 1000);
    expect(p[0].title).toBe("fix-a/claude: plan");
    expect(p[0].open.tab).toBe("plan");
    n.observe(at("working"), 2000);
    expect(n.observe(at("none", "working", "crashed (exit 1)"), 3000)).toEqual([]); // cooldown
    const n2 = new Notifier();
    n2.observe(at("working"), 0);
    const c = n2.observe(at("none", "working", "crashed (exit 1)"), 1000 + COOLDOWN_MS);
    expect(c[0].title).toBe("fix-a/claude: crashed (exit 1)");
  });

  it("a task turning failed or ready is named by the task", () => {
    const n = new Notifier();
    n.observe(at("idle", "idle"), 0);
    const r = n.observe(at("idle", "ready"), 1000);
    expect(r.map((b) => b.title)).toEqual(["fix-a: ready"]);
  });
});
