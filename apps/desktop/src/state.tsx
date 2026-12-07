// Window state shared by every component: the current view, the selection, the organise
// settings (views.json, shared with the TUI), the config the dialogs need, toasts, dialogs.
import { createContext, useCallback, useContext, useEffect, useMemo, useState } from "react";
import { actions } from "@/api/actions";
import { useFleet } from "@/api/server";
import { inTauri } from "@/api/shell";
import type { ConfigInfo, ViewName, ViewPrefs, Views } from "@/api/types";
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
}
export type TaskTab = "overview" | "plan" | "agents" | "terminals" | "changes" | "review";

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

export function AppProvider({ children }: { children: React.ReactNode }) {
  const [view, setView] = useState<ViewName>("tasks");
  const [sel, select] = useState<Sel | null>(null);
  const [focus, setFocusState] = useState<TaskFocus>({ tab: "overview" });
  const setFocus = useCallback(
    (f: Partial<TaskFocus> | ((f: TaskFocus) => TaskFocus)) =>
      setFocusState((cur) => (typeof f === "function" ? f(cur) : { ...cur, ...f })),
    [],
  );
  const [views, setViews] = useState<Views>(defaultViews());
  const [config, setConfig] = useState<ConfigInfo | null>(null);
  const [query, setQuery] = useState("");
  const [dialog, open] = useState<DialogState>(null);
  const [palette, setPalette] = useState(false);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [wanted, setWanted] = useState<{ name: string; tab?: TaskTab; at: number } | null>(null);
  const { lists } = useFleet();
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

  // views.json is shared with the TUI: read it at start and whenever the window comes back
  // to the front, and write only what changed (the shell re-reads the file first).
  const [viewsOk, setViewsOk] = useState(true);
  useEffect(() => {
    const load = () =>
      actions.viewsLoad().then(
        (v) => {
          setViews(v);
          setViewsOk(true);
        },
        (e) => {
          setViewsOk(false);
          toast(`views: ${String(e)}`, true);
        },
      );
    // The browser preview has no app shell: organise settings stay in the page.
    if (!inTauri()) return;
    void load();
    actions.configInfo().then(setConfig).catch((e) => toast(`config: ${String(e)}`, true));
    window.addEventListener("focus", load);
    return () => window.removeEventListener("focus", load);
  }, [toast]);

  const write = useCallback(
    (optimistic: Views, p: Promise<Views>) => {
      setViews(optimistic);
      p.then(setViews, (e) => toast(`views: ${String(e)}`, true));
    },
    [toast],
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
        const prefs = f(views[target]);
        const next = { ...views, [target]: prefs };
        // While the file does not parse, change only what is on screen (never save over it).
        if (viewsOk && inTauri()) write(next, actions.viewsSetPrefs(target, prefs));
        else setViews(next);
      },
      updateProjects: (f) => {
        const projects = f(views.projects);
        const next = { ...views, projects };
        if (viewsOk && inTauri()) write(next, actions.viewsSetProjects(projects));
        else setViews(next);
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
    [view, sel, focus, setFocus, views, viewsOk, config, query, dialog, palette, toasts, write, toast, run],
  );
  return <C.Provider value={value}>{children}</C.Provider>;
}
