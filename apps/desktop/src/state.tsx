// Window state shared by every component: the current view, the selection, the organise
// settings (views.json, shared with the TUI), the config the dialogs need, toasts, dialogs.
import { createContext, useCallback, useContext, useEffect, useMemo, useState } from "react";
import { actions } from "@/api/actions";
import { inTauri } from "@/api/shell";
import type { ConfigInfo, ViewName, ViewPrefs, Views } from "@/api/types";
import { defaultViews } from "@/lib/organise";
import type { Sel } from "@/lib/rows";

export type DialogState =
  | { kind: "start"; repo?: string }
  /** `target`: the worktree path (or a cloud task's slug); `name` is what the dialog shows. */
  | { kind: "close"; target: string; name: string }
  | { kind: "gc" }
  | { kind: "rename"; old: string }
  | { kind: "confirm"; title: string; body: string; run: () => Promise<unknown> }
  | null;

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
  const [view, setView] = useState<ViewName>("agents");
  const [sel, select] = useState<Sel | null>(null);
  const [views, setViews] = useState<Views>(defaultViews());
  const [config, setConfig] = useState<ConfigInfo | null>(null);
  const [query, setQuery] = useState("");
  const [dialog, open] = useState<DialogState>(null);
  const [palette, setPalette] = useState(false);
  const [toasts, setToasts] = useState<Toast[]>([]);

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
      run,
    }),
    [view, sel, views, viewsOk, config, query, dialog, palette, toasts, write, toast, run],
  );
  return <C.Provider value={value}>{children}</C.Provider>;
}
