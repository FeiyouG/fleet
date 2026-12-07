import { describe, expect, it, vi } from "vitest";

const calls: string[] = [];
let failOnce = true;
vi.mock("./shell", () => ({
  shell: {
    fetchList: async (name: string) => {
      calls.push(name);
      if (name === "agents" && failOnce) {
        failOnce = false;
        throw new Error("connection reset");
      }
      return { status: 200, etag: `"${name}"`, body: name === "meta" ? "{}" : '{"items":[]}' };
    },
  },
}));

describe("pull", () => {
  it("retries a batch that failed instead of dropping it", async () => {
    vi.useFakeTimers();
    const { pull, RETRY_MS } = await import("./server");
    await pull(["agents"]);
    const before = calls.filter((n) => n === "agents").length;
    await vi.advanceTimersByTimeAsync(RETRY_MS + 10);
    expect(calls.filter((n) => n === "agents").length).toBe(before + 1);
    vi.useRealTimers();
  });
});
