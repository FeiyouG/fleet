// Window state shared by every component: the current view, the selection, the organise
// settings (views.json, shared with the TUI), the config the dialogs need, toasts, dialogs.
import { createContext, useCallback, useContext, useEffect, useMemo, useState } from "react";
import { actions } from "@/api/actions";
import type { ConfigInfo, ViewName, ViewPrefs, Views } from "@/api/types";
import { defaultViews } from "@/lib/organise";
import type { Sel } from "@/lib/rows";

export type DialogState =
  | { kind: "start"; repo?: string }
  | { kind: "close"; target: string }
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
  updatePrefs: (f: (p: ViewPrefs) => ViewPrefs) => void;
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

  useEffect(() => {
    actions.viewsLoad().then(setViews).catch(() => {});
    actions.configInfo().then(setConfig).catch(() => {});
  }, []);

  const save = useCallback((v: Views) => {
    setViews(v);
    actions.viewsSave(v).catch(() => {});
  }, []);

  const toast = useCallback((text: string, error = false) => {
    const id = ++toastId;
    setToasts((t) => [...t, { id, text, error }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), error ? 9000 : 4000);
  }, []);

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
      updatePrefs: (f) => save({ ...views, [view]: f(views[view]) }),
      updateProjects: (f) => save({ ...views, projects: f(views.projects) }),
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
    [view, sel, views, config, query, dialog, palette, toasts, save, toast, run],
  );
  return <C.Provider value={value}>{children}</C.Provider>;
}
