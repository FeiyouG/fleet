// ⌘K: every action and every task, the way the TUI's leader menu and `/` work.
import { Command } from "cmdk";
import { ArrowRight, GitPullRequest, Layers, Plus, RefreshCw, Search, Sparkles, Trash2 } from "lucide-react";
import { useFleet } from "@/api/server";
import { shell } from "@/api/shell";
import { activityGlyph, activityTone } from "@/lib/status";
import { useApp } from "@/state";
import { Glyph } from "./Sidebar";
import { Kbd } from "./ui/button";
import { VIEWS } from "./TitleBar";

const item =
  "flex h-10 items-center gap-3 rounded-[8px] px-3 text-[14px] text-ink-2 aria-selected:bg-select aria-selected:text-ink [&_svg]:text-ink-3";
const group =
  "px-2 pb-1 [&_[cmdk-group-heading]]:px-3 [&_[cmdk-group-heading]]:pb-1.5 [&_[cmdk-group-heading]]:pt-4 [&_[cmdk-group-heading]]:text-[12.5px] [&_[cmdk-group-heading]]:font-semibold [&_[cmdk-group-heading]]:text-ink-3";

export function CommandPalette() {
  const app = useApp();
  const { lists } = useFleet();
  if (!app.palette) return null;
  const go = (f: () => void) => {
    app.setPalette(false);
    f();
  };
  const icon = { size: 16, strokeWidth: 1.75 };
  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-[rgb(4_5_7/0.55)] pt-[13vh] backdrop-blur-[6px]"
      onClick={() => app.setPalette(false)}
    >
      <Command
        loop
        onClick={(e) => e.stopPropagation()}
        onKeyDown={(e) => e.key === "Escape" && app.setPalette(false)}
        className="rise w-[640px] max-w-[92vw] overflow-hidden rounded-[18px] border border-line bg-raised shadow-pop"
      >
        <div className="flex items-center gap-3 border-b border-line px-5">
          <Search size={18} strokeWidth={1.75} className="text-ink-3" />
          <Command.Input
            autoFocus
            placeholder="Type a task, a review, or a command"
            className="h-[58px] flex-1 bg-transparent text-[17px] text-ink outline-none placeholder:text-ink-3"
          />
          <Kbd>esc</Kbd>
        </div>
        <Command.List className="max-h-[440px] overflow-y-auto pb-2">
          <Command.Empty className="px-5 py-8 text-center text-[14px] text-ink-3">No match.</Command.Empty>
          <Command.Group heading="Actions" className={group}>
            <Command.Item className={item} onSelect={() => go(() => app.open({ kind: "start" }))}>
              <Plus {...icon} /> New task <Kbd className="ml-auto">⌘N</Kbd>
            </Command.Item>
            <Command.Item
              className={item}
              keywords={["gc", "garbage collect"]}
              onSelect={() => go(() => app.open({ kind: "gc" }))}
            >
              <Trash2 {...icon} /> Clean up finished work
            </Command.Item>
            <Command.Item className={item} onSelect={() => go(() => void shell.refresh())}>
              <RefreshCw {...icon} /> Refresh now <Kbd className="ml-auto">⌘R</Kbd>
            </Command.Item>
            <Command.Item className={item} onSelect={() => go(() => void shell.refresh(true))}>
              <Sparkles {...icon} /> Refresh reviews from the forge <Kbd className="ml-auto">⇧⌘R</Kbd>
            </Command.Item>
            {VIEWS.map(([v, label], i) => (
              <Command.Item key={v} className={item} onSelect={() => go(() => app.setView(v))}>
                <ArrowRight {...icon} /> Go to {label} <Kbd className="ml-auto">⌘{i + 1}</Kbd>
              </Command.Item>
            ))}
            {(["project", "status", "machine", "none"] as const).map((g) => (
              <Command.Item
                key={g}
                className={item}
                onSelect={() => go(() => app.updatePrefs((p) => ({ ...p, group: g })))}
              >
                <Layers {...icon} /> Group by {g}
              </Command.Item>
            ))}
          </Command.Group>
          <Command.Group heading="Tasks" className={group}>
            {lists.worktrees.map((w) => {
              const a = w.agent_keys.length ? lists.agents.find((x) => x.key === w.agent_keys[0]) : undefined;
              return (
                <Command.Item
                  key={w.key}
                  value={`${w.name} ${w.repo} ${w.branch ?? ""} ${a?.title ?? ""}`}
                  className={item}
                  onSelect={() => go(() => app.select({ kind: "task", worktree: w.key, agent: a?.key }))}
                >
                  <Glyph glyph={a ? activityGlyph[a.activity] : "■"} tone={a ? activityTone(a.activity) : "dim"} />
                  <span className="shrink-0 font-medium text-ink">{w.name}</span>
                  <span className="truncate text-ink-3">{a?.title ?? w.branch}</span>
                  <span className="ml-auto shrink-0 font-mono text-[12.5px] text-ink-3">{w.repo}</span>
                </Command.Item>
              );
            })}
          </Command.Group>
          <Command.Group heading="Reviews" className={group}>
            {lists.reviews.map((r) => (
              <Command.Item
                key={r.key}
                value={`${r.display_id} ${r.title} ${r.author}`}
                className={item}
                onSelect={() =>
                  go(() => {
                    app.setView("reviews");
                    app.select({ kind: "review", key: r.key });
                  })
                }
              >
                <GitPullRequest {...icon} />
                <span className="num shrink-0 text-[13px] text-ink-3">{r.display_id}</span>
                <span className="truncate text-ink">{r.title}</span>
                <span className="ml-auto shrink-0 text-[13px] text-ink-3">{r.author}</span>
              </Command.Item>
            ))}
          </Command.Group>
        </Command.List>
      </Command>
    </div>
  );
}
