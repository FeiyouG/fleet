import { useEffect, useRef } from "react";
import { Group, Panel, Separator } from "react-resizable-panels";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { start, useFleet } from "@/api/server";
import { inTauri, shell } from "@/api/shell";
import { CommandPalette } from "@/components/CommandPalette";
import { Detail } from "@/components/Detail";
import { Dialogs } from "@/components/Dialogs";
import { Sidebar, sameSel, useSections } from "@/components/Sidebar";
import { TitleBar, VIEWS } from "@/components/TitleBar";
import { StatusBar } from "@/components/StatusBar";
import { Toasts } from "@/components/Toasts";
import { actions } from "@/api/actions";
import { index, runOf } from "@/api/store";
import { closeTerminal } from "@/components/TaskDetail";
import { Notifier, type Banner } from "@/lib/notify";
import { applyZoom, zoomBy, zoomLevel } from "@/lib/zoom";
import { AppProvider, useApp } from "@/state";

export default function App() {
  return (
    <AppProvider>
      <Shell />
    </AppProvider>
  );
}

function Shell() {
  const app = useApp();
  const { lists } = useFleet();
  const { sections } = useSections();
  useEffect(() => {
    void start();
    applyZoom(zoomLevel());
  }, []);

  // Banners, like the TUI's (rate-limited per agent and task). Clicking one brings the window
  // to the front: then it opens that task on the tab that answers it.
  const notifier = useRef(new Notifier());
  const lastBanner = useRef<{ b: Banner; at: number } | null>(null);
  useEffect(() => {
    const onFocus = () => {
      const l = lastBanner.current;
      lastBanner.current = null;
      // Only right after a banner: that focus is most likely its click (the plugin reports no
      // click on macOS). Later, coming back to the window goes where you left it.
      if (!l || Date.now() - l.at > 30_000) return;
      app.toast(`Opened ${l.b.title}`);
      app.setView("tasks");
      app.select({ kind: "task", task: l.b.open.task, ws: l.b.open.ws });
      setTimeout(() => app.setFocus({ tab: l.b.open.tab, ws: l.b.open.ws }), 0);
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [app]);
  useEffect(() => {
    const banners = notifier.current.observe(lists);
    if (banners.length && !document.hasFocus()) lastBanner.current = { b: banners[banners.length - 1], at: Date.now() };
    if (!banners.length || !inTauri()) return;
    void (async () => {
      let ok = await isPermissionGranted();
      if (!ok) ok = (await requestPermission()) === "granted";
      if (ok) banners.forEach((b) => sendNotification({ title: b.title, body: b.body }));
    })();
  }, [lists]);

  // Keyboard: ⌘K palette, ⌘+/⌘−/⌘0 zoom, ⌘1-4 views, ⌘N new task, ⇧⌘A add agent, ⌘T new
  // terminal, ⌘W close the view (the process keeps running), ⌘⌫ close the terminal, ⌘M model,
  // ⌘R refresh, ↑/↓ (or j/k) move, / filter.
  useEffect(() => {
    const ix = index(lists);
    const task = app.sel?.kind === "task" ? ix.tasks.get(app.sel.task) : undefined;
    const ws = app.focus.ws ? ix.workspaces.get(app.focus.ws) : undefined;
    const term = app.focus.term ? ix.terminals.get(app.focus.term) : undefined;
    const onKey = (e: KeyboardEvent) => {
      const typing = (e.target as HTMLElement)?.closest("input, textarea, select, .xterm");
      const live = task && !task.untracked;
      if (e.metaKey && e.shiftKey && e.key.toLowerCase() === "a") {
        e.preventDefault();
        if (live) app.open({ kind: "addAgent", task: task!.name });
        return;
      }
      if (e.metaKey && !e.shiftKey && e.key === "t") {
        e.preventDefault();
        if (live) {
          const at = ws?.address || task!.name;
          void app.run(`terminal in ${at}`, () => actions.termAdd(at, { mine: !ws }));
        }
        return;
      }
      if (e.metaKey && e.key === "w") {
        // Close the view, not the process: back to the Overview, which attaches nothing.
        e.preventDefault();
        if (task) app.setFocus({ tab: "overview" });
        return;
      }
      if (e.metaKey && e.key === "Backspace" && !typing) {
        e.preventDefault();
        if (term && ["agents", "terminals"].includes(app.focus.tab)) closeTerminal(app, term);
        return;
      }
      if (e.metaKey && e.key === "m" && !e.shiftKey) {
        e.preventDefault();
        const w = ws?.agent ? ws : undefined;
        if (live && w) app.open({ kind: "model", address: w.address, current: runOf(ix, w)?.model ?? w.agent!.model });
        return;
      }
      if (e.metaKey && ["=", "+", "-", "0"].includes(e.key)) {
        e.preventDefault();
        zoomBy(e.key === "0" ? 0 : e.key === "-" ? -1 : 1);
      } else if (e.metaKey && e.key === "k") {
        e.preventDefault();
        app.setPalette(!app.palette);
      } else if (e.metaKey && ["1", "2", "3", "4"].includes(e.key)) {
        e.preventDefault();
        app.setView(VIEWS[Number(e.key) - 1][0]);
      } else if (e.metaKey && e.key === "n") {
        e.preventDefault();
        app.open({ kind: "start" });
      } else if (e.metaKey && e.key.toLowerCase() === "r") {
        e.preventDefault();
        void shell.refresh(e.shiftKey);
      } else if (!typing && !app.dialog && !app.palette) {
        if (e.key === "/") {
          e.preventDefault();
          document.getElementById("sidebar-filter")?.focus();
        } else if (["ArrowDown", "ArrowUp", "j", "k"].includes(e.key)) {
          e.preventDefault();
          const flat = sections.flatMap((s) =>
            s.label && app.prefs.collapsed.includes(s.label) ? [] : s.rows.map((r) => r.data.sel),
          );
          if (!flat.length) return;
          const i = flat.findIndex((x) => sameSel(app.sel, x));
          const d = e.key === "ArrowDown" || e.key === "j" ? 1 : -1;
          app.select(flat[Math.max(0, Math.min(flat.length - 1, i + d))]);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [app, sections, lists]);

  return (
    <div className="flex h-full flex-col bg-canvas">
      <TitleBar />
      <Group orientation="horizontal" className="min-h-0 flex-1">
        <Panel defaultSize="30" minSize={260} maxSize="50">
          <Sidebar />
        </Panel>
        <Separator className="w-px bg-line transition-colors hover:bg-line-strong data-[separator=active]:bg-focus" />
        <Panel minSize={420}>
          <Detail />
        </Panel>
      </Group>
      <StatusBar />
      <Dialogs />
      <CommandPalette />
      <Toasts />
    </div>
  );
}
