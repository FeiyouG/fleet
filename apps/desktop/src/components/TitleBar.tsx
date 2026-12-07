// The top strip: the four views (as the TUI's tabs), the command palette, the server link.
import { Plus, RefreshCw } from "lucide-react";
import { connect, useFleet } from "@/api/server";
import { shell } from "@/api/shell";
import type { ViewName } from "@/api/types";
import { cn } from "@/lib/cn";
import { ago } from "@/lib/status";
import { useApp } from "@/state";
import { Button, Kbd } from "./ui/button";

// The TUI's tab order (1 Agents, 2 Machines, 3 Worktrees, 4 Reviews).
export const VIEWS: [ViewName, string][] = [
  ["agents", "Agents"],
  ["machines", "Machines"],
  ["worktrees", "Worktrees"],
  ["reviews", "Reviews"],
];

export function TitleBar() {
  const app = useApp();
  const { link, lists, error } = useFleet();
  const needs = lists.worktrees.filter((w) => w.overall === "needs_you").length;
  return (
    <div className="drag flex h-11 shrink-0 items-center gap-3 border-b border-zinc-800/80 bg-[#0e1014] pl-[84px] pr-3">
      <div className="flex items-center gap-0.5">
        {VIEWS.map(([v, label], i) => (
          <button
            key={v}
            title={`${label} (⌘${i + 1})`}
            onClick={() => app.setView(v)}
            className={cn(
              "no-drag rounded-md px-2.5 py-1 text-[12px]",
              app.view === v ? "bg-zinc-800 text-zinc-50" : "text-zinc-500 hover:text-zinc-200",
            )}
          >
            {label}
            {v === "agents" && needs > 0 && <span className="ml-1 text-amber-400">◆{needs}</span>}
          </button>
        ))}
      </div>
      <button
        onClick={() => app.setPalette(true)}
        className="no-drag mx-auto flex h-7 w-[340px] items-center gap-2 rounded-md border border-zinc-800 bg-zinc-900/70 px-2.5 text-[12px] text-zinc-500 hover:border-zinc-700"
      >
        Search or run a command…
        <span className="ml-auto">
          <Kbd>⌘K</Kbd>
        </span>
      </button>
      <div className="flex items-center gap-2 text-[11px]">
        {link === "error" ? (
          <button className="no-drag text-red-400" title={error ?? ""} onClick={() => connect(true)}>
            ● {error?.includes("version") ? "restart server" : "no server"}
          </button>
        ) : (
          <span
            className={link === "attached" ? "text-emerald-400" : "text-amber-400"}
            title={error ?? undefined}
          >
            ● {link}
          </span>
        )}
        <span className="text-zinc-600">{ago(lists.meta.taken_at)} ago</span>
        <Button
          variant="ghost"
          size="icon"
          title="Refresh now (⌘R); ⇧⌘R also asks the forge"
          onClick={() => shell.refresh().catch(() => {})}
        >
          <RefreshCw size={13} />
        </Button>
        <Button variant="default" onClick={() => app.open({ kind: "start" })} title="New task (⌘N)">
          <Plus size={13} /> New
        </Button>
      </div>
    </div>
  );
}
