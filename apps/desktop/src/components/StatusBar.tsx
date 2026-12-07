// The telemetry strip along the bottom: the whole fleet at a glance, and the server link.
// A count filters the list to that status; clicking it again shows everything.
import { RefreshCw } from "lucide-react";
import { connect, useFleet } from "@/api/server";
import { shell } from "@/api/shell";
import type { StatusFilter } from "@/api/types";
import { cn } from "@/lib/cn";
import { index } from "@/api/store";
import { agentRows, reviewRows, worktreeRows } from "@/lib/rows";
import { ago, statusInfo, toneBg } from "@/lib/status";
import { useApp } from "@/state";

const SHOWN: StatusFilter[] = ["needs_you", "working", "ready", "failed", "idle", "merged"];

export function StatusBar() {
  const app = useApp();
  const { link, lists, error } = useFleet();
  // Count exactly the rows the list would show for each status (agents in Agents, worktrees in
  // Worktrees, reviews in Reviews), so a count and its filter always agree.
  const ix = index(lists);
  const rows =
    app.view === "worktrees"
      ? worktreeRows(lists, ix)
      : app.view === "reviews"
        ? reviewRows(lists, ix, app.config?.projects ?? [])
        : agentRows(lists, ix);
  const counts = new Map<StatusFilter, number>();
  for (const r of rows) counts.set(r.status, (counts.get(r.status) ?? 0) + 1);
  // Machines has no status filter: its counts are the agents', and a click opens Agents filtered.
  const target = app.view === "machines" ? "agents" : app.view;
  const lamp = link === "attached" ? "bg-ok" : link === "error" ? "bg-bad" : "beacon bg-ink-3";
  return (
    <footer className="flex h-[30px] shrink-0 items-center gap-1 border-t border-line bg-panel px-3 text-[12.5px] text-ink-3">
      {SHOWN.filter((s) => counts.get(s)).map((s) => {
        const i = statusInfo[s];
        const on = app.views[target].status === s;
        return (
          <button
            key={s}
            title={on ? "Show every status" : `Only ${i.label.toLowerCase()}`}
            onClick={() => {
              app.updatePrefs((p) => ({ ...p, status: on ? null : s }), target);
              if (target !== app.view) app.setView(target);
            }}
            className={cn(
              "flex h-[22px] items-center gap-1.5 rounded-full px-2 transition-colors hover:bg-hover hover:text-ink-2",
              on && "bg-select text-ink",
            )}
          >
            <span
              className={cn(
                "h-[6px] w-[6px] rounded-full",
                toneBg[i.tone],
                s === "needs_you" && "lamp-warn",
                s === "working" && "lamp-info beacon",
              )}
            />
            <span className="num text-ink-2">{counts.get(s)}</span>
            {i.label.toLowerCase()}
          </button>
        );
      })}
      <span className="flex-1" />
      {link === "error" ? (
        <button className="flex items-center gap-1.5 px-2 text-bad" title={error ?? ""} onClick={() => connect(true)}>
          <span className="h-[6px] w-[6px] rounded-full bg-bad" />
          {error?.includes("version") ? "Server on another version. Restart it" : "No server. Retry"}
        </button>
      ) : (
        <span className="flex items-center gap-1.5 px-2" title={error ?? undefined}>
          <span className={cn("h-[6px] w-[6px] rounded-full", lamp)} />
          {link === "attached" ? "Connected" : "Reconnecting"}
          <span className="text-ink-3/70">· updated {ago(lists.meta.taken_at)} ago</span>
        </span>
      )}
      <button
        title="Refresh now (⌘R); ⇧⌘R also asks the forge"
        onClick={() => shell.refresh().catch(() => {})}
        className="grid h-[22px] w-[22px] place-items-center rounded-full hover:bg-hover hover:text-ink"
      >
        <RefreshCw size={12} strokeWidth={2} />
      </button>
    </footer>
  );
}
