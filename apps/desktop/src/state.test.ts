import { beforeEach, describe, expect, it } from "vitest";
import { projectsOf, readStored, store } from "./state";
import { defaultViews } from "./lib/organise";

const mem = new Map<string, string>();
beforeEach(() => {
  mem.clear();
  (globalThis as { localStorage?: unknown }).localStorage = {
    getItem: (k: string) => mem.get(k) ?? null,
    setItem: (k: string, v: string) => void mem.set(k, v),
  };
});

describe("the window's own view settings", () => {
  it("are absent until saved, then read back without the project order", () => {
    expect(readStored()).toBeNull();
    const v = defaultViews();
    v.agents = { ...v.agents, status: "working", group: "machine" };
    v.projects = { order: ["a"], pinned: ["a"] };
    store(v);
    const got = readStored()!;
    expect(got.agents.status).toBe("working");
    expect(got.agents.group).toBe("machine");
    // Project order is fleet state, never kept by the window.
    expect(got.projects).toEqual({ order: [], pinned: [] });
    expect(mem.get("fleet.views.v1")).not.toContain("projects");
  });

  it("fall back to defaults field by field and ignore a broken store", () => {
    mem.set("fleet.views.v1", JSON.stringify({ tasks: { sort: "name" } }));
    expect(readStored()!.tasks).toEqual({ ...defaultViews().tasks, sort: "name" });
    mem.set("fleet.views.v1", "{");
    expect(readStored()).toBeNull();
  });
});

describe("projectsOf", () => {
  it("orders by position and lists pins", () => {
    expect(
      projectsOf([
        { key: "project:b", name: "b", pinned: false, position: 1 },
        { key: "project:a", name: "a", pinned: true, position: 0 },
      ]),
    ).toEqual({ order: ["a", "b"], pinned: ["a"] });
  });
});
