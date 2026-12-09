import { describe, expect, it } from "vitest";
import { apply, type ChatItem, type Conversation } from "@/api/chat";
import { rows } from "./AgentChat";

const tool = (id: string, status: "running" | "done" = "done"): ChatItem => ({
  id,
  at: null,
  kind: "tool",
  name: "bash",
  title: `cmd ${id}`,
  status,
  input: { command: "ls" },
  output: "",
});
const text = (id: string, kind: "assistant" | "user" | "reasoning", t = "x"): ChatItem =>
  ({ id, at: null, kind, text: t }) as ChatItem;

describe("rows", () => {
  it("folds consecutive tool calls and their thoughts into one block of steps", () => {
    const r = rows([text("u", "user"), text("r1", "reasoning"), tool("t1"), tool("t2"), text("a", "assistant"), tool("t3")]);
    expect(r.map((x) => (x.kind === "steps" ? `steps:${x.items.length}` : x.item.kind))).toEqual([
      "user",
      "steps:3",
      "assistant",
      "steps:1",
    ]);
  });
  it("keeps a lone thought as a thought", () => {
    const r = rows([text("r", "reasoning"), text("a", "assistant")]);
    expect(r.map((x) => x.kind)).toEqual(["item", "item"]);
  });
});

describe("apply", () => {
  const base: Conversation = {
    address: "fix-a/opencode",
    harness: "opencode",
    session_id: "ses_1",
    status: "idle",
    capabilities: { send: true, interrupt: true, permissions: true, questions: true, live_text: true },
    items: [text("a", "assistant", "Hel")],
  };
  it("replaces by id, appends new items, removes and sets status", () => {
    let c = apply(null, { type: "reset", conversation: base });
    c = apply(c, { type: "upsert", item: text("a", "assistant", "Hello") });
    c = apply(c, { type: "upsert", item: tool("t1", "running") });
    c = apply(c, { type: "status", status: "working" });
    expect(c!.items.map((i) => i.id)).toEqual(["a", "t1"]);
    expect((c!.items[0] as { text: string }).text).toBe("Hello");
    expect(c!.status).toBe("working");
    c = apply(c, { type: "append", id: "a", text: ", world" });
    expect(c!.items.find((i) => i.id === "a")).toMatchObject({ text: "Hello, world" });
    c = apply(c, { type: "append", id: "t1", text: "line\n" });
    expect(c!.items.find((i) => i.id === "t1")).toMatchObject({ output: "line\n" });
    c = apply(c, { type: "remove", id: "a" });
    expect(c!.items.map((i) => i.id)).toEqual(["t1"]);
  });
  it("ignores updates before the first reset", () => {
    expect(apply(null, { type: "status", status: "working" })).toBeNull();
  });
});
