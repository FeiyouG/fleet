// Lists for tests and the browser preview, shaped as the server sends them.
import type { AgentItem, Lists, TaskItem, TerminalItem, WorkspaceItem } from "@/api/types";

// A task with two agents (one waiting on a plan) and your own workspace, as the server
// lists it (crates/fleet-core/src/lists.rs `split`).
export function fixture(): Lists {
  const run = (id: string, activity: AgentItem["activity"]): AgentItem => ({
    key: `agent:a_${id}`,
    worktree_key: null,
    pane_key: null,
    machine: null,
    adapter: "opencode",
    pid: id.length,
    cwd: `/w/fix-a+${id}`,
    session_id: `ses_${id}`,
    title: `${id} title`,
    mode: "plan",
    model: "anthropic/claude-sonnet-4-5",
    activity,
    running_tool: null,
    plan_url: activity === "wait_plan" ? "http://localhost:1/plan" : null,
    plan_title: null,
    port: null,
    last_activity: "2026-12-07T10:00:00Z",
    pane_target: null,
    pending: [],
    control_url: null,
    agent_id: `a_${id}`,
    address: `fix-a/${id}`,
  });
  const ws = (id: string, agent: boolean, terms: string[]): WorkspaceItem => ({
    key: `ws:w_${id}`,
    task_key: "task:t_1",
    worktree_key: null,
    run_key: agent ? `agent:a_${id}` : null,
    terminal_keys: terms.map((t) => `term:x_${id}${t}`),
    id: `w_${id}`,
    task_id: "t_1",
    name: id,
    address: `fix-a/${id}`,
    machine: "laptop",
    machine_id: "laptop",
    machine_name: "laptop",
    remote: false,
    path: `/w/fix-a+${id}`,
    local_branch: `fix/a+${id}`,
    worktree: null,
    agent: agent
      ? {
          id: `a_${id}`,
          name: id,
          address: `fix-a/${id}`,
          harness: "opencode",
          profile: "opencode",
          model: null,
          mode: "plan",
          conversation_id: `ses_${id}`,
          activity: "idle",
          stopped: null,
          paused: false,
          untracked: false,
        }
      : null,
    pending: [],
    host: `fix-a+${id}`,
  });
  const term = (id: string, t: string): TerminalItem => ({
    key: `term:x_${id}${t}`,
    workspace_key: `ws:w_${id}`,
    id: `x_${id}${t}`,
    name: t,
    address: `fix-a/${id}/${t}`,
    command: null,
    running: true,
  });
  const task: TaskItem = {
    key: "task:t_1",
    address: "fix-a",
    workspace_keys: ["ws:w_opencode", "ws:w_claude", "ws:w_me"],
    agent_keys: ["agent:a_opencode", "agent:a_claude"],
    review_key: null,
    id: "t_1",
    name: "fix-a",
    old_names: ["wip-x7k2"],
    project: "demo",
    kind: "start",
    branch: "fix/a",
    base: "main",
    title: "Fix the limiter",
    prompt: "fix it",
    context: null,
    preset: "start",
    machine: "laptop",
    review: null,
    state: "needs_you",
    untracked: false,
    created_at: "2026-12-07T09:00:00Z",
    last_activity: "2026-12-07T10:00:00Z",
  };
  const parked: TaskItem = { ...task, key: "task:t_2", id: "t_2", name: "parked", workspace_keys: [], agent_keys: [], state: "parked", old_names: [] };
  return {
    meta: { taken_at: null, reviews_fetched_at: null, warnings: [] },
    agents: [run("opencode", "working"), run("claude", "wait_plan")],
    panes: [],
    worktrees: [],
    reviews: [],
    machines: [],
    tasks: [task, parked],
    workspaces: [ws("opencode", true, ["term-1"]), ws("claude", true, ["term-1", "term-2"]), ws("me", false, ["term-1"])],
    terminals: [term("opencode", "term-1"), term("claude", "term-1"), term("claude", "term-2"), term("me", "term-1")],
    projects: [],
  };
}

