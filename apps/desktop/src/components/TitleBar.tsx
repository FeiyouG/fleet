// The top strip: the mark, the four views (as the TUI's tabs), the command palette and the
// New button. The strip drags the window (and a double-click zooms it): Tauri's
// `data-tauri-drag-region="deep"` covers the whole subtree, and its buttons and inputs still
// click, because Tauri never starts a drag from an interactive element.
import { Plus, Search } from "lucide-react";
import { useFleet } from "@/api/server";
import { index } from "@/api/store";
import { agentRows } from "@/lib/rows";
import type { ViewName } from "@/api/types";
import { cn } from "@/lib/cn";
import { useApp } from "@/state";
import { Wordmark } from "./Mark";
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
  const { lists } = useFleet();
  // The same rows the Agents list shows, so the badge and the list agree.
  const needs = agentRows(lists, index(lists)).filter((r) => r.status === "needs_you").length;
  return (
    <header
      data-tauri-drag-region="deep"
      className="relative z-10 flex h-[54px] shrink-0 items-center gap-3 border-b border-line bg-panel pl-[92px] pr-3"
    >
      <div className="flex min-w-0 flex-1 items-center gap-5">
        <Wordmark />
        <nav className="flex items-center gap-0.5 rounded-full bg-hover p-[3px]">
          {VIEWS.map(([v, label], i) => {
            const on = app.view === v;
            return (
              <button
                key={v}
                title={`${label}  ⌘${i + 1}`}
                onClick={() => app.setView(v)}
                className={cn(
                  "flex h-[28px] items-center gap-1.5 rounded-full px-3 text-[13.5px] font-medium transition-all duration-150",
                  on ? "bg-raised text-ink shadow-[0_1px_2px_rgb(0_0_0/0.18),0_0_0_1px_var(--line)]" : "text-ink-3 hover:text-ink-2",
                )}
              >
                {label}
                {v === "agents" && needs > 0 && (
                  <span className="lamp-warn num grid h-[17px] min-w-[17px] place-items-center rounded-full bg-signal px-1 text-[11.5px] font-semibold text-[var(--on-signal)]">
                    {needs}
                  </span>
                )}
              </button>
            );
          })}
        </nav>
      </div>
      <button
        onClick={() => app.setPalette(true)}
        className="flex h-[34px] w-[clamp(200px,26vw,380px)] items-center gap-2.5 rounded-full border border-line bg-sunken px-3.5 text-[13.5px] text-ink-3 transition-colors hover:border-line-strong hover:text-ink-2"
      >
        <Search size={14} strokeWidth={2} />
        Search or run a command
        <Kbd className="ml-auto">⌘K</Kbd>
      </button>
      <div className="flex items-center">
        <Button variant="default" onClick={() => app.open({ kind: "start" })} title="New task (⌘N)">
          <Plus size={15} strokeWidth={2.4} /> New task
        </Button>
      </div>
    </header>
  );
}
