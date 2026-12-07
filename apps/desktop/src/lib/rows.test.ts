import { describe, expect, it } from "vitest";
import { sameSel } from "./rows";

describe("sameSel", () => {
  it("two agents in one worktree are different rows", () => {
    const a = { kind: "task" as const, worktree: "wt:local:/w", agent: "agent:local:1" };
    const b = { kind: "task" as const, worktree: "wt:local:/w", agent: "agent:local:2" };
    expect(sameSel(a, b)).toBe(false);
    expect(sameSel(a, { ...a })).toBe(true);
    // A worktree row without an agent still matches by worktree.
    expect(sameSel({ kind: "task", worktree: "wt:local:/w" }, { kind: "task", worktree: "wt:local:/w" })).toBe(true);
  });
});
