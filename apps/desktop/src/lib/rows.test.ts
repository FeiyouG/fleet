import { describe, expect, it } from "vitest";
import { index } from "@/api/store";
import { fixture } from "./fixture";
import { agentRows, sameSel, taskRows } from "./rows";

describe("sameSel", () => {
  it("two agents of one task are different rows; a task row matches its task", () => {
    const a = { kind: "task" as const, task: "task:t_1", ws: "ws:w_a" };
    const b = { kind: "task" as const, task: "task:t_1", ws: "ws:w_b" };
    expect(sameSel(a, b)).toBe(false);
    expect(sameSel(a, { ...a })).toBe(true);
    expect(sameSel({ kind: "task", task: "task:t_1" }, a)).toBe(true);
    expect(sameSel({ kind: "task", task: "task:t_2" }, { kind: "task", task: "task:t_1" })).toBe(false);
  });
});

describe("rows", () => {
  it("one Tasks row per task, parked ones included, with their workspaces", () => {
    const l = fixture();
    const rows = taskRows(l, index(l));
    expect(rows.map((r) => r.name)).toEqual(["fix-a", "parked"]);
    expect(rows[0].status).toBe("needs_you");
    expect(rows[0].data.workspaces.map((w) => w.name)).toEqual(["opencode", "claude", "me"]);
    expect(rows[1].status).toBe("idle");
  });

  it("Agents rows point at their task and workspace", () => {
    const l = fixture();
    const rows = agentRows(l, index(l));
    expect(rows.map((r) => r.name)).toEqual(["fix-a/opencode", "fix-a/claude"]);
    expect(rows[1].data.sel).toEqual({ kind: "task", task: "task:t_1", ws: "ws:w_claude" });
    expect(rows[1].status).toBe("needs_you");
  });
});
