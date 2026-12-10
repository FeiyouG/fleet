import { describe, expect, it } from "vitest";
import {
  arrange,
  bucketAgent,
  defaultPrefs,
  organise,
  OUTSIDE,
  shift,
  togglePin,
  type Row,
} from "./organise";
import type { StatusFilter } from "@/api/types";

const row = (
  key: string,
  project: string | null,
  status: StatusFilter,
  machine: string,
  extra: Partial<Row<null>> = {},
): Row<null> => ({
  key,
  project,
  status,
  machine,
  severity: 0,
  updated: 0,
  created: 0,
  name: key,
  data: null,
  ...extra,
});

const rows = [
  row("a1", "fleet", "working", "laptop", { created: 3 }),
  row("a2", "monid", "needs_you", "box1", { created: 9 }),
  row("a3", null, "working", "laptop", { created: 1 }),
  row("a4", "fleet", "merged", "box1", { created: 5 }),
];

const shape = (s: ReturnType<typeof organise<null>>) =>
  s.map((x) => [(x.pinned ? "★" : "") + (x.label ?? ""), x.rows.map((r) => r.key)]);

describe("organise", () => {
  const projects = [
    { name: "monid", pinned: true },
    { name: "fleet", pinned: false },
  ];

  it("groups by project like the TUI, outside last", () => {
    expect(shape(organise(rows, defaultPrefs(), projects, "laptop"))).toEqual([
      ["★monid", ["a2"]],
      ["fleet", ["a1", "a4"]],
      [OUTSIDE, ["a3"]],
    ]);
  });

  it("groups by status and by machine (this computer first)", () => {
    const p = { ...defaultPrefs(), group: "status" as const };
    expect(shape(organise(rows, p, projects, "laptop")).map((x) => x[0])).toEqual([
      "NEEDS YOU",
      "WORKING",
      "MERGED",
    ]);
    const m = { ...defaultPrefs(), group: "machine" as const };
    expect(shape(organise(rows, m, projects, "laptop"))).toEqual([
      ["laptop", ["a1", "a3"]],
      ["box1", ["a2", "a4"]],
    ]);
  });

  it("titles statuses in sentence case and keeps machine and project names as they are", () => {
    const titles = (g: "status" | "machine" | "project", rs = rows) =>
      organise(rs, { ...defaultPrefs(), group: g }, projects, "laptop").map((x) => x.title);
    expect(titles("status")).toEqual(["Needs you", "Working", "Merged"]);
    const named = [row("b1", "fleet", "idle", "MacBook"), row("b2", null, "idle", "instabox-signup")];
    expect(titles("machine", named)).toEqual(["instabox-signup", "MacBook"]);
    expect(titles("project", named)).toEqual(["monid", "fleet", "Outside projects"]);
  });

  it("filters by status and sorts by created, newest first", () => {
    const p = { ...defaultPrefs(), group: "none" as const, sort: "created" as const };
    expect(shape(organise(rows, p, projects, "laptop"))[0][1]).toEqual(["a2", "a4", "a1", "a3"]);
    const w = { ...p, status: "working" as const };
    expect(shape(organise(rows, w, projects, "laptop"))[0][1]).toEqual(["a1", "a3"]);
  });

  it("a project scope drops the project level", () => {
    expect(organise(rows, defaultPrefs(), projects, "laptop", true)[0].label).toBeNull();
  });
});

describe("projects", () => {
  const names = ["a", "b", "c"];
  it("pins first, then your order, then config order (same as views.rs)", () => {
    let p = { order: [] as string[], pinned: [] as string[] };
    expect(arrange(names, p)).toEqual(["a", "b", "c"]);
    p = togglePin(p, "c");
    expect(arrange(names, p)).toEqual(["c", "a", "b"]);
    p = shift(names, p, "b", -1);
    expect(arrange(names, p)).toEqual(["c", "b", "a"]);
    expect(arrange([...names, "d"], { ...p, order: [...p.order, "gone"] })).toEqual([
      "c",
      "b",
      "a",
      "d",
    ]);
  });
});

describe("buckets", () => {
  it("an agent's own wait or work wins over its worktree", () => {
    expect(bucketAgent("wait_plan", "idle")).toBe("needs_you");
    expect(bucketAgent("working", "ready")).toBe("working");
    expect(bucketAgent("idle", "ready")).toBe("ready");
    expect(bucketAgent("idle", "needs_you")).toBe("idle");
  });
});
