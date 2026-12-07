// Every change the app makes. Each call runs the same fleet-core function the TUI runs, in the
// app shell (src-tauri/src/actions.rs); then the server is asked to tick so the window updates.
import { invoke } from "@tauri-apps/api/core";
import { shell } from "./shell";
import type { ClosePreview, ConfigInfo, ViewName, ViewPrefs, Views } from "./types";

async function then<T>(p: Promise<T>, machines = false): Promise<T> {
  const v = await p;
  shell.refresh(false, machines).catch(() => {});
  return v;
}

export interface StartReq {
  repo: string;
  prompt: string;
  name?: string;
  task?: string;
  agent?: string;
  mode?: string;
  model?: string;
  machine?: string;
}

export type TermSpec =
  | { kind: "tmux"; target: string }
  | { kind: "fleet"; name: string }
  | { kind: "shell"; cwd: string };

export const actions = {
  configInfo: () => invoke<ConfigInfo>("config_info"),
  choices: (repo: string, agent: string) =>
    invoke<{ agents: { name: string }[]; models: string[]; default_model: string | null }>(
      "choices",
      { repo, agent },
    ),
  start: (req: StartReq) => then(invoke<{ slug: string }>("start", { req })),
  reviewStart: (idOrUrl: string, repo?: string) =>
    then(invoke<string>("review_start", { idOrUrl, repo: repo ?? null })),
  send: (name: string, text: string, mode?: string, model?: string) =>
    then(invoke<void>("send_message", { name, text, mode: mode ?? null, model: model ?? null })),
  stop: (name: string) => then(invoke<void>("stop", { name })),
  rename: (old: string, next: string) => then(invoke<string>("rename_task", { old, new: next })),
  planUrl: (task: string, url: string) => invoke<string>("plan_url", { task, url }),
  /** `target`: a worktree path, or a cloud task's slug. */
  closePlan: (target: string, force = false) =>
    invoke<ClosePreview>("close_plan", { target, force }),
  /** Applies exactly the plan shown under `token` (see `close_plan`). */
  closeApply: (token: number) => then(invoke<string>("close_apply", { token })),
  gcPlan: () =>
    invoke<{ token: number; items: string[]; blocked: [string, string][] }>("gc_plan"),
  gcApply: (token: number) => then(invoke<string[]>("gc_apply", { token })),
  push: (path: string, branch: string) => then(invoke<void>("push", { path, branch })),
  pull: (path: string) => then(invoke<void>("pull", { path })),
  focus: (target: string) => invoke<void>("focus", { target }),
  machine: (name: string, verb: string) =>
    then(invoke<string>("machine_action", { name, verb }), true),
  viewsLoad: () => invoke<Views>("views_load"),
  viewsSetPrefs: (view: ViewName, prefs: ViewPrefs) =>
    invoke<Views>("views_set_prefs", { view, prefs }),
  viewsSetProjects: (projects: Views["projects"]) =>
    invoke<Views>("views_set_projects", { projects }),
  ptyOpen: (id: string, spec: TermSpec, cols: number, rows: number) =>
    invoke<void>("pty_open", { id, spec, cols, rows }),
  ptyWrite: (id: string, data: string) => invoke<void>("pty_write", { id, data }),
  ptyResize: (id: string, cols: number, rows: number) =>
    invoke<void>("pty_resize", { id, cols, rows }),
  ptyClose: (id: string) => invoke<void>("pty_close", { id }),
};
