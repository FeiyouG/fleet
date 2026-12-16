// Window state shared by every component: the current view, the selection, the organise
// settings (this window's own: saved in web storage, never sent to the server, so the TUI and
// other windows are unaffected), the config the dialogs need, toasts, dialogs. Project order
// and pins are fleet state: they come from the server's `projects` list.
import { createContext, useCallback, useContext, useEffect, useMemo, useState } from "react";
import { actions } from "@/api/actions";
import { useFleet } from "@/api/server";
import { inTauri } from "@/api/shell";
import type { ConfigInfo, ProjectItem, ViewName, ViewPrefs, Views } from "@/api/types";
import { defaultViews } from "@/lib/organise";
import type { Sel } from "@/lib/rows";

export type DialogState =
  /** The new-task box (⌘N). */
  | { kind: "start"; repo?: string; preset?: string; review?: string }
  /** Add an agent to a task (⌘⇧A). */
  | { kind: "addAgent"; task: string }
  /** `fleet close <address>`: its plan first, the same refusal as the CLI. */
  | { kind: "closeAddr"; address: string }
  /** Change an agent's model (⌘M). */
  | { kind: "model"; address: string; current: string | null }
  /** `target`: the worktree path (or a cloud task's slug); `name` is what the dialog shows. */
  | { kind: "close"; target: string; name: string }
  | { kind: "gc" }
  | { kind: "rename"; old: string }
  | { kind: "confirm"; title: string; body: string; run: () => Promise<unknown> }
  | null;

/** Where the task screen is: its tab, the agent (workspace key) and terminal (terminal key)
 *  shown. Shortcuts act on these (⌘T, ⌘⌫, ⌘M, ⌘W). */
export interface TaskFocus {
  tab: TaskTab;
  ws?: string;
  term?: string;
  /** The Workspaces tab shows the harness's own TUI instead of the chat. */
  harness?: boolean;
  /** What an agent's workspace shows: the agent alone (the default), agent and terminal side
   *  by side, or the terminal alone. A workspace without an agent always shows its terminal. */
  pane?: Pane;
  /** A terminal just asked for (its address): it opens as soon as the lists have it. */
  want?: string;
}
export type Pane = "agent" | "split" | "term";
export type TaskTab = "overview" | "plan" | "workspaces" | "changes" | "review";

export interface Toast {
  id: number;
  text: string;
  error: boolean;
}

interface Ctx {
  view: ViewName;
  setView: (v: ViewName) => void;
  sel: Sel | null;
  select: (s: Sel | null) => void;
  focus: TaskFocus;
  setFocus: (f: Partial<TaskFocus> | ((f: TaskFocus) => TaskFocus)) => void;
  views: Views;
  prefs: ViewPrefs;
  /** Change the organise settings of `target` (default: the current view). */
  updatePrefs: (f: (p: ViewPrefs) => ViewPrefs, target?: ViewName) => void;
  updateProjects: (f: (p: Views["projects"]) => Views["projects"]) => void;
  config: ConfigInfo | null;
  query: string;
  setQuery: (q: string) => void;
  dialog: DialogState;
  open: (d: DialogState) => void;
  palette: boolean;
  setPalette: (v: boolean) => void;
  toasts: Toast[];
  toast: (text: string, error?: boolean) => void;
  /** Show the task `name` (on `tab`) as soon as the lists have it: a task just made or
   *  renamed may take a tick to appear. */
  openTask: (name: string, tab?: TaskTab) => void;
  /** Run an action, toast its outcome. */
  run: <T>(label: string, p: () => Promise<T>) => Promise<T | undefined>;
}

const C = createContext<Ctx | null>(null);

export function useApp(): Ctx {
  const c = useContext(C);
  if (!c) throw new Error("useApp outside AppProvider");
  return c;
}

let toastId = 0;

const STORE_KEY = "fleet.views.v1";

/** The window's saved view settings, or `null` when it has none (or they do not parse). */
export function readStored(): Views | null {
  try {
    const raw = localStorage.getItem(STORE_KEY);
    if (!raw) return null;
    const v = JSON.parse(raw) as Partial<Views>;
    const d = defaultViews();
    return {
      tasks: { ...d.tasks, ...v.tasks },
      agents: { ...d.agents, ...v.agents },
      worktrees: { ...d.worktrees, ...v.worktrees },
      reviews: { ...d.reviews, ...v.reviews },
      machines: { ...d.machines, ...v.machines },
      projects: d.projects,
    };
  } catch {
    return null;
  }
}

export function store(v: Views) {
  try {
    localStorage.setItem(STORE_KEY, JSON.stringify({ ...v, projects: undefined }));
  } catch {
    // Storage full or disabled: the settings still apply to this window.
  }
}

/** The `projects` list as an order and pins. */
export function projectsOf(items: ProjectItem[]): Views["projects"] {
  const sorted = [...items].sort((a, b) => a.position - b.position);
  return { order: sorted.map((p) => p.name), pinned: sorted.filter((p) => p.pinned).map((p) => p.name) };
}

export function AppProvider({ children }: { children: React.ReactNode }) {
  const [view, setView] = useState<ViewName>("tasks");
  const [sel, select] = useState<Sel | null>(null);
  const [focus, setFocusState] = useState<TaskFocus>({ tab: "overview" });
  const setFocus = useCallback(
    (f: Partial<TaskFocus> | ((f: TaskFocus) => TaskFocus)) =>
      setFocusState((cur) => (typeof f === "function" ? f(cur) : { ...cur, ...f })),
    [],
  );
  const [config, setConfig] = useState<ConfigInfo | null>(null);
  const [query, setQuery] = useState("");
  const [dialog, open] = useState<DialogState>(null);
  const [palette, setPalette] = useState(false);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [wanted, setWanted] = useState<{ name: string; tab?: TaskTab; at: number } | null>(null);
  const { lists, link } = useFleet();
  useEffect(() => {
    if (!wanted) return;
    if (Date.now() - wanted.at > 60_000) return setWanted(null);
    const t = (lists.tasks ?? []).find((x) => x.name === wanted.name || x.old_names.includes(wanted.name));
    if (!t) return;
    setView("tasks");
    select({ kind: "task", task: t.key });
    // After the task screen's own "where to open" choice.
    setTimeout(() => setFocusState((f) => ({ ...f, tab: wanted.tab ?? "overview" })), 0);
    setWanted(null);
  }, [wanted, lists]);

  const toast = useCallback((text: string, error = false) => {
    const id = ++toastId;
    setToasts((t) => [...t, { id, text, error }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), error ? 9000 : 4000);
  }, []);

  // The window's own view settings. A window with none yet starts from the 0.4 shared
  // views.json (read once, never written).
  const [own, setOwn] = useState<Views>(() => readStored() ?? defaultViews());
  useEffect(() => {
    if (!inTauri()) return;
    if (readStored()) return;
    actions.viewsSeed().then(
      (v) => {
        setOwn(v);
        store(v);
      },
      (e) => toast(`views: ${String(e)}`, true),
    );
  }, [toast]);

  // What the dialogs offer: from the server, once connected (and again after a reconnect, as
  // the config may have changed).
  useEffect(() => {
    if (link !== "attached") return;
    actions.configInfo().then(setConfig).catch((e) => toast(`config: ${String(e)}`, true));
  }, [link, toast]);

  // Project order from the server, with a change of ours shown until the server has it.
  const [pendingProjects, setPendingProjects] = useState<Views["projects"] | null>(null);
  const served = useMemo(() => projectsOf(lists.projects ?? []), [lists.projects]);
  useEffect(() => setPendingProjects(null), [served]);
  const views = useMemo<Views>(
    () => ({ ...own, projects: pendingProjects ?? served }),
    [own, pendingProjects, served],
  );

  const run = useCallback(
    async <T,>(label: string, p: () => Promise<T>) => {
      toast(`${label}…`);
      try {
        const v = await p();
        toast(typeof v === "string" && v ? v : `${label}: done`);
        return v;
      } catch (e) {
        toast(`${label}: ${String(e)}`, true);
        return undefined;
      }
    },
    [toast],
  );

  const value = useMemo<Ctx>(
    () => ({
      view,
      setView: (v) => {
        setView(v);
        setQuery("");
      },
      sel,
      select,
      focus,
      setFocus,
      views,
      prefs: views[view],
      updatePrefs: (f, target = view) => {
        const next = { ...own, [target]: f(own[target]) };
        setOwn(next);
        store(next);
      },
      updateProjects: (f) => {
        const projects = f(views.projects);
        setPendingProjects(projects);
        if (!inTauri()) return;
        actions.projectsSet(projects).catch((e) => {
          setPendingProjects(null);
          toast(`project order: ${String(e)}`, true);
        });
      },
      config,
      query,
      setQuery,
      dialog,
      open,
      palette,
      setPalette,
      toasts,
      toast,
      openTask: (name, tab) => setWanted({ name, tab, at: Date.now() }),
      run,
    }),
    [view, sel, focus, setFocus, own, views, config, query, dialog, palette, toasts, toast, run],
  );
  return <C.Provider value={value}>{children}</C.Provider>;
}
