import { describe, expect, it } from "vitest";
import type { Lists } from "@/api/types";
import { COOLDOWN_MS, Notifier } from "./notify";

const lists = (activity: string, overall: string): Lists =>
  ({
    meta: { taken_at: null, reviews_fetched_at: null, warnings: [] },
    agents: [{ key: "agent:local:1", activity, title: "t", plan_title: "Fix it" }],
    worktrees: [{ key: "wt:local:/w", name: "w", overall, agent_keys: ["agent:local:1"] }],
    panes: [],
    reviews: [],
    machines: [],
    tasks: [],
  }) as unknown as Lists;

describe("Notifier", () => {
  it("banners only on transitions, once per cooldown", () => {
    const n = new Notifier();
    expect(n.observe(lists("working", "working"), 0)).toEqual([]);
    const b = n.observe(lists("wait_plan", "needs_you"), 1000);
    expect(b).toHaveLength(1);
    expect(b[0].title).toBe("fleet: w · waiting on plan");
    expect(b[0].body).toBe("Fix it");
    expect(n.observe(lists("wait_plan", "needs_you"), 2000)).toEqual([]);
    n.observe(lists("working", "working"), 3000);
    expect(n.observe(lists("idle", "ready"), 4000)).toEqual([]); // within the cooldown
    n.observe(lists("working", "working"), 5000);
    expect(n.observe(lists("idle", "failed"), 5000 + COOLDOWN_MS)).toHaveLength(1);
  });
});
