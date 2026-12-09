// Every change the app makes is a request to the fleet server's write routes (crates/fleet-core
// src/server/ops.rs; types generated from openapi/fleet.json), the same contract any other
// client (a browser, a phone) uses. The server ticks after each, so the window updates from
// the next `changed` event. Only what acts on this computer's own desktop stays in the app
// shell: terminals, opening an editor, screen previews, plan links of cloud machines.
import { invoke } from "@tauri-apps/api/core";
import { shell } from "./shell";
import type * as G from "./generated";
import type { Views } from "./types";

/** A failed request: the server's problem document (RFC 9457). */
export class ApiError extends Error {
  constructor(
    public status: number,
    public title: string,
    public detail: string,
  ) {
    super(detail || title);
  }
}

/** One API call: JSON in, JSON (or nothing) out, a problem document as an `ApiError`. */
export async function api<T>(method: string, path: string, body?: unknown, idempotencyKey?: string): Promise<T> {
  const r = await shell.request(method, path, body, idempotencyKey);
  if (r.status >= 400) {
    let p: { title?: string; detail?: string; error?: string } = {};
    try {
      p = JSON.parse(r.body);
    } catch {
      // not JSON: the body is the message
    }
    throw new ApiError(r.status, p.title ?? `HTTP ${r.status}`, p.detail ?? p.error ?? r.body);
  }
  return (r.body ? JSON.parse(r.body) : undefined) as T;
}

/** An address in a path: each segment encoded, the `/` between them kept. */
export const addrPath = (address: string) => address.split("/").map(encodeURIComponent).join("/");
const enc = encodeURIComponent;
const key = () => (globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random()}`);
const msg = (m: G.Message) => m.message;

export type TermSpec =
  | { kind: "tmux"; target: string }
  | { kind: "fleet"; name: string }
  | { kind: "shell"; cwd: string }
  /** A task's agent (`task/ws`) or terminal (`task/ws/term-2`), in its own viewer session:
   *  closing the view detaches, the process keeps running. */
  | { kind: "address"; address: string; viewer: string };

export const actions = {
  configInfo: () => api<G.ConfigInfo>("GET", "/v1/config"),
  /** Modes and models `agent` offers in `project` (the Start dialog's pickers). */
  choices: (project: string, agent: string) =>
    api<{ agents: { name: string }[]; models: string[]; default_model: string | null }>(
      "GET",
      `/v1/choices?project=${enc(project)}&agent=${enc(agent)}`,
    ),
  reviewStart: (review: string, project?: string) =>
    api<G.Message>("POST", "/v1/review-agents", { review, project }).then(msg),
  rename: (old: string, next: string) =>
    api<G.TaskRef>("PATCH", `/v1/tasks/${enc(old)}`, { name: next }).then((r) => r.task),
  /** `target`: a worktree path, or a cloud task's name. */
  closePlan: (target: string, force = false) =>
    api<G.ClosePlanView>("POST", "/v1/close-plans", { target, force }),
  /** Applies exactly the plan shown under `id`, once. */
  applyPlan: (id: string) => api<G.Message>("POST", `/v1/plans/${enc(id)}/apply`).then(msg),
  gcPlan: () => api<G.GcPlanView>("POST", "/v1/gc-plans"),
  machine: (name: string, verb: string) =>
    api<G.Message>("POST", `/v1/machines/${enc(name)}/${enc(verb)}`).then(msg),
  // ── tasks by address (spec: task-ui); the same calls as `fleet <verb> <address>` ──
  newTask: (req: G.NewTask) => api<G.Created>("POST", "/v1/tasks", req, key()),
  agentAdd: (task: string, req: G.AgentAdd) =>
    api<G.AddressRef>("POST", `/v1/tasks/${enc(task)}/agents`, req, key()).then((r) => r.address),
  termAdd: (address: string, o: G.TermAdd = {}) =>
    api<G.AddressRef>("POST", `/v1/addresses/${addrPath(address)}/terminals`, o, key()).then((r) => r.address),
  taskStop: (address: string) => api<void>("POST", `/v1/addresses/${addrPath(address)}/stop`),
  taskRestart: (address: string, mode?: string) =>
    api<void>("POST", `/v1/addresses/${addrPath(address)}/restart`, { mode }),
  taskModel: (address: string, model: string) =>
    api<void>("PUT", `/v1/addresses/${addrPath(address)}/model`, { model }),
  taskModels: (address: string) => api<string[]>("GET", `/v1/addresses/${addrPath(address)}/models`),
  taskSend: (address: string, text: string, mode?: string, model?: string) =>
    api<void>("POST", `/v1/addresses/${addrPath(address)}/messages`, { text, mode, model }),
  taskEdit: (task: string, o: { title?: string; context?: string }) =>
    api<G.TaskRef>("PATCH", `/v1/tasks/${enc(task)}`, o).then(() => undefined),
  taskPush: (address: string) => api<G.Message>("POST", `/v1/addresses/${addrPath(address)}/push`).then(msg),
  taskPull: (address: string, from?: string) =>
    api<void>("POST", `/v1/addresses/${addrPath(address)}/pull`, { from }),
  taskChanges: (address: string) => api<G.FileDiff[]>("GET", `/v1/addresses/${addrPath(address)}/changes`),
  taskClosePlan: (address: string, force = false) =>
    api<G.AddrClosePlan>("POST", `/v1/addresses/${addrPath(address)}/close-plans`, { force }),
  projectsSet: (projects: Views["projects"]) => api<void>("PUT", "/v1/projects", projects),

  // ── this computer's desktop (the app shell) ──
  planUrl: (task: string, url: string) => invoke<string>("plan_url", { task, url }),
  screenLines: (addresses: string[]) => invoke<Record<string, string>>("screen_lines", { addresses }),
  openEditor: (address: string) => invoke<string>("open_editor", { address }),
  /** The 0.4 shared views.json, to seed the window's own settings once. */
  viewsSeed: () => invoke<Views>("views_seed"),
  ptyOpen: (id: string, spec: TermSpec, cols: number, rows: number) =>
    invoke<void>("pty_open", { id, spec, cols, rows }),
  ptyWrite: (id: string, data: string) => invoke<void>("pty_write", { id, data }),
  ptyResize: (id: string, cols: number, rows: number) =>
    invoke<void>("pty_resize", { id, cols, rows }),
  ptyClose: (id: string) => invoke<void>("pty_close", { id }),
};
