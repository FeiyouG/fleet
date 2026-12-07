// The right panel: whatever the sidebar selected.
import { Bot, Cloud, Laptop, Play } from "lucide-react";
import { actions } from "@/api/actions";
import { useFleet } from "@/api/server";
import { index } from "@/api/store";
import type { MachineItem, ReviewItem } from "@/api/types";
import { activityGlyph, activityTone, toneClass } from "@/lib/status";
import { useApp } from "@/state";
import { ReviewScreen } from "./ReviewScreen";
import { Empty, TaskDetail } from "./TaskDetail";
import { Button } from "./ui/button";

export function Detail() {
  const { sel } = useApp();
  if (!sel) return <Empty text="Select a task, a review or a machine." />;
  if (sel.kind === "task") return <TaskDetail sel={sel} />;
  if (sel.kind === "review") return <ReviewDetailPanel k={sel.key} />;
  return <MachineDetail k={sel.key} />;
}

function ReviewDetailPanel({ k }: { k: string }) {
  const app = useApp();
  const { lists } = useFleet();
  const ix = index(lists);
  const r: ReviewItem | undefined = ix.reviews.get(k);
  if (!r) return <Empty text="This review is no longer open." />;
  const project = app.config?.projects.find((p) => p.reviews === r.source)?.name;
  const wts = r.worktree_keys.map((x) => ix.worktrees.get(x)).filter(Boolean);
  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center gap-2 border-b border-zinc-800/80 px-4 py-2">
        {wts.length ? (
          <span className="text-[12px] text-zinc-400">
            Local:{" "}
            {wts.map((w) => (
              <button
                key={w!.key}
                className="no-drag mr-2 text-cyan-300 hover:underline"
                onClick={() => app.select({ kind: "task", worktree: w!.key })}
              >
                {w!.name}
              </button>
            ))}
          </span>
        ) : (
          <span className="text-[12px] text-zinc-500">No local worktree.</span>
        )}
        {r.agent_keys.map((a) => {
          const ag = ix.agents.get(a);
          return ag ? (
            <span key={a} className={toneClass[activityTone(ag.activity)]}>
              <Bot size={12} className="inline" /> {activityGlyph[ag.activity]}
            </span>
          ) : null;
        })}
        <Button
          className="ml-auto"
          variant="default"
          onClick={() =>
            app.run(wts.length ? "re-review" : "start review", () => actions.reviewStart(r.url, project))
          }
        >
          <Play size={12} /> {wts.length ? "Re-review" : "Start review agent"}
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <ReviewScreen reviewKey={k} fallback={r} />
      </div>
    </div>
  );
}

function MachineDetail({ k }: { k: string }) {
  const app = useApp();
  const { lists } = useFleet();
  const m: MachineItem | undefined = lists.machines.find((x) => x.key === k);
  if (!m) return <Empty text="This machine is gone." />;
  const local = m.provider === "local";
  const running = m.state.state === "running";
  const verb = (v: string, label: string) => (
    <Button onClick={() => app.run(`${label} ${m.name}`, () => actions.machine(m.name, v))}>{label}</Button>
  );
  const sessions = lists.panes.filter((p) => (p.machine ?? (local ? null : "?")) === (local ? null : m.name));
  return (
    <div className="space-y-3 overflow-y-auto p-4">
      <div className="flex items-center gap-2">
        {local ? <Laptop size={16} /> : <Cloud size={16} className="text-sky-400" />}
        <h1 className="text-[15px] font-semibold">{m.name}</h1>
        <span className="text-[12px] text-zinc-400">
          {m.provider} · {m.state.state}
          {"by" in m.state ? ` (${m.state.by})` : ""}
          {"reason" in m.state ? ` (${m.state.reason})` : ""}
        </span>
      </div>
      <div className="text-[12px] text-zinc-400">
        {m.size && `${m.size.vcpus} vCPU · ${Math.round(m.size.mem_mib / 1024)} GB · `}
        {m.cost_usd != null && `$${m.cost_usd.toFixed(2)} this month · `}
        profile {m.profile}
      </div>
      {!local && (
        <div className="flex flex-wrap gap-1.5">
          {running ? verb("pause", "Pause") : verb("resume", "Resume")}
          {verb("keep", "Keep awake 1h")}
          {verb("idle", "Idle pause: 10m → 30m → off")}
          {running ? verb("stop", "Stop") : verb("start", "Start")}
          <Button
            variant="danger"
            onClick={() =>
              app.open({
                kind: "confirm",
                title: `Delete machine ${m.name}?`,
                body: `Everything on it goes. Tasks on it: ${m.tasks.join(", ") || "none"}.`,
                run: () => app.run(`delete ${m.name}`, () => actions.machine(m.name, "delete")),
              })
            }
          >
            Delete…
          </Button>
        </div>
      )}
      <div>
        <h3 className="mb-1 text-[11px] font-semibold uppercase tracking-wide text-zinc-500">Tasks</h3>
        {m.tasks.length === 0 && <div className="text-[12px] text-zinc-500">None.</div>}
        {m.tasks.map((t) => {
          const w = lists.worktrees.find((x) => x.name === t);
          return (
            <button
              key={t}
              className="no-drag block text-[12.5px] text-cyan-300 hover:underline"
              onClick={() => w && app.select({ kind: "task", worktree: w.key })}
            >
              {t}
            </button>
          );
        })}
      </div>
      <div>
        <h3 className="mb-1 text-[11px] font-semibold uppercase tracking-wide text-zinc-500">
          tmux panes ({sessions.length})
        </h3>
        {sessions.slice(0, 200).map((p) => (
          <div key={p.key} className="flex gap-2 text-[12px] text-zinc-400">
            <span className="w-40 truncate font-mono">{`${p.session}:${p.window}.${p.pane}`}</span>
            <span className="w-24 truncate">{p.command}</span>
            <span className="truncate text-zinc-600">{p.cwd}</span>
          </div>
        ))}
      </div>
    </div>
  );
}
