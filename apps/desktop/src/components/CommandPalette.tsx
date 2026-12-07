// ⌘K: every action and every task, the way the TUI's leader menu and `/` work.
import { Command } from "cmdk";
import { useFleet } from "@/api/server";
import { shell } from "@/api/shell";
import { activityGlyph, activityTone, toneClass } from "@/lib/status";
import { useApp } from "@/state";
import { VIEWS } from "./TitleBar";

export function CommandPalette() {
  const app = useApp();
  const { lists } = useFleet();
  if (!app.palette) return null;
  const go = (f: () => void) => {
    app.setPalette(false);
    f();
  };
  const item = "flex cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-[12.5px] text-zinc-300 aria-selected:bg-zinc-800 aria-selected:text-zinc-50";
  const group = "px-1 py-1 text-[11px] text-zinc-500 [&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:py-1";
  return (
    <div className="fixed inset-0 z-50 flex items-start justify-center bg-black/40 pt-[12vh]" onClick={() => app.setPalette(false)}>
      <Command
        loop
        onClick={(e) => e.stopPropagation()}
        onKeyDown={(e) => e.key === "Escape" && app.setPalette(false)}
        className="w-[600px] max-w-[92vw] overflow-hidden rounded-xl border border-zinc-800 bg-zinc-900 shadow-2xl"
      >
        <Command.Input
          autoFocus
          placeholder="Type a task, a review, or a command…"
          className="h-11 w-full border-b border-zinc-800 bg-transparent px-4 text-[13px] outline-none placeholder:text-zinc-600"
        />
        <Command.List className="max-h-[420px] overflow-y-auto p-1.5">
          <Command.Empty className="p-4 text-[12px] text-zinc-500">No match.</Command.Empty>
          <Command.Group heading="Actions" className={group}>
            <Command.Item className={item} onSelect={() => go(() => app.open({ kind: "start" }))}>
              New task… <span className="ml-auto text-zinc-600">⌘N</span>
            </Command.Item>
            <Command.Item className={item} onSelect={() => go(() => app.open({ kind: "gc" }))}>
              Clean up finished work (gc)…
            </Command.Item>
            <Command.Item className={item} onSelect={() => go(() => void shell.refresh())}>
              Refresh now <span className="ml-auto text-zinc-600">⌘R</span>
            </Command.Item>
            <Command.Item className={item} onSelect={() => go(() => void shell.refresh(true))}>
              Refresh reviews from the forge <span className="ml-auto text-zinc-600">⇧⌘R</span>
            </Command.Item>
            {VIEWS.map(([v, label], i) => (
              <Command.Item key={v} className={item} onSelect={() => go(() => app.setView(v))}>
                Go to {label} <span className="ml-auto text-zinc-600">⌘{i + 1}</span>
              </Command.Item>
            ))}
            {(["project", "status", "machine", "none"] as const).map((g) => (
              <Command.Item key={g} className={item} onSelect={() => go(() => app.updatePrefs((p) => ({ ...p, group: g })))}>
                Group by {g}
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
                  <span className={a ? toneClass[activityTone(a.activity)] : "text-zinc-600"}>
                    {a ? activityGlyph[a.activity] : "■"}
                  </span>
                  {w.name}
                  <span className="truncate text-zinc-500">{a?.title ?? w.branch}</span>
                  <span className="ml-auto text-zinc-600">{w.repo}</span>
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
                onSelect={() => go(() => {
                  app.setView("reviews");
                  app.select({ kind: "review", key: r.key });
                })}
              >
                <span className="text-zinc-500">{r.display_id}</span> {r.title}
                <span className="ml-auto text-zinc-600">{r.author}</span>
              </Command.Item>
            ))}
          </Command.Group>
        </Command.List>
      </Command>
    </div>
  );
}
