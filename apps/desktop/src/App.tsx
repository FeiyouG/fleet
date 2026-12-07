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
import { Notifier } from "@/lib/notify";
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

  // Banners, like the TUI's (rate-limited per task).
  const notifier = useRef(new Notifier());
  useEffect(() => {
    const banners = notifier.current.observe(lists);
    if (!banners.length || !inTauri()) return;
    void (async () => {
      let ok = await isPermissionGranted();
      if (!ok) ok = (await requestPermission()) === "granted";
      if (ok) banners.forEach((b) => sendNotification({ title: b.title, body: b.body }));
    })();
  }, [lists]);

  // Keyboard: ⌘K palette, ⌘+/⌘−/⌘0 zoom, ⌘1-4 views, ⌘N new, ⌘R refresh, ↑/↓ (or j/k) move, / filter.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const typing = (e.target as HTMLElement)?.closest("input, textarea, select, .xterm");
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
  }, [app, sections]);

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
