// The right panel: whatever the sidebar selected.
import { Cloud, Laptop, Play } from "lucide-react";
import { actions } from "@/api/actions";
import { useFleet } from "@/api/server";
import { index } from "@/api/store";
import type { AgentItem, MachineItem, ReviewItem } from "@/api/types";
import { cn } from "@/lib/cn";
import { activityGlyph, activityTone } from "@/lib/status";
import { useApp } from "@/state";
import { Button, Kbd } from "./ui/button";
import { ReviewScreen } from "./ReviewScreen";
import { Glyph } from "./Sidebar";
import { Chip, Empty, Panel, TaskDetail } from "./TaskDetail";

export function Detail() {
  const { sel } = useApp();
  if (!sel)
    return (
      <div className="sky h-full">
      <Empty
        text="Nothing selected"
        body={
          <span className="flex items-center gap-1.5">
            Pick something on the left, or start a task with <Kbd>⌘N</Kbd>
          </span>
        }
      />
      </div>
    );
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
  const wts = r.worktree_keys.map((x) => ix.worktrees.get(x)).filter((w) => !!w);
  const agents = r.agent_keys.map((a) => ix.agents.get(a)).filter((a) => !!a);
  // Each worktree button carries its own agents' lights; agents with no local worktree
  // (a cloud task, say) still show on their own.
  const inWorktree = new Set(wts.flatMap((w) => w.agent_keys));
  const loose = agents.filter((a) => !inWorktree.has(a.key));
  const light = (a: AgentItem) => (
    <Glyph key={a.key} glyph={activityGlyph[a.activity]} tone={activityTone(a.activity)} />
  );
  return (
    <div className="sky h-full overflow-y-auto">
      <ReviewScreen
        reviewKey={k}
        fallback={r}
        aside={
          <>
            {wts.map((w) => {
              const t = ix.taskOfWorktree.get(w.key);
              return (
                <Button
                  key={w.key}
                  variant="ghost"
                  title={t ? `Open ${t.name}` : "A worktree fleet does not track"}
                  disabled={!t}
                  onClick={() => t && app.select({ kind: "task", task: t.key })}
                >
                  {agents.filter((a) => w.agent_keys.includes(a.key)).map(light)}
                  {t?.name ?? w.name}
                </Button>
              );
            })}
            {loose.length > 0 && (
              <span className="flex items-center gap-1 px-1" title="Agents on this review without a local worktree">
                {loose.map(light)}
              </span>
            )}
            <Button
              variant="default"
              onClick={() =>
                app.run(wts.length ? "re-review" : "start review", () => actions.reviewStart(r.url, project))
              }
            >
              <Play size={13} strokeWidth={2.25} /> {wts.length ? "Re-review" : "Review with an agent"}
            </Button>
          </>
        }
      />
    </div>
  );
}

function MachineDetail({ k }: { k: string }) {
  const app = useApp();
  const { lists } = useFleet();
  const m: MachineItem | undefined = lists.machines.find((x) => x.key === k);
  if (!m) return <Empty text="This machine is gone." />;
  const local = m.provider === "local";
  const running = m.state.state === "running" || local;
  const verb = (v: string, label: string) => (
    <Button onClick={() => app.run(`${label} ${m.name}`, () => actions.machine(m.name, v))}>{label}</Button>
  );
  const sessions = lists.panes.filter((p) => (p.machine ?? (local ? null : "?")) === (local ? null : m.name));
  return (
    <div className="sky h-full overflow-y-auto">
      <header className="px-8 pt-7">
        <div className="text-[13px] capitalize text-ink-3">{m.provider}</div>
        <div className="mt-1.5 flex items-center gap-3">
          <h1 className="selectable text-[28px] font-semibold leading-[1.15] tracking-[-0.03em]">{m.name}</h1>
        </div>
        <div className="mt-4 flex flex-wrap items-center gap-1.5">
          <Chip>
            <span className={cn("h-[6px] w-[6px] rounded-full", running ? "bg-ok" : "bg-ink-3")} />
            <span className={running ? "text-ok" : "text-ink-2"}>{m.state.state}</span>
            {"by" in m.state ? <span className="text-ink-3">{m.state.by}</span> : null}
            {"reason" in m.state ? <span className="text-ink-3">{m.state.reason}</span> : null}
          </Chip>
          <Chip>
            {local ? <Laptop size={13} strokeWidth={2} className="text-ink-3" /> : <Cloud size={13} strokeWidth={2} className="text-ink-3" />}
            {m.size ? `${m.size.vcpus} vCPU · ${Math.round(m.size.mem_mib / 1024)} GB` : local ? "This Mac" : m.provider}
          </Chip>
          {m.cost_usd != null && <Chip>${m.cost_usd.toFixed(2)} this month</Chip>}
          <Chip>profile {m.profile}</Chip>
        </div>
        {!local && (
          <div className="mt-5 flex flex-wrap gap-2">
            {m.state.state === "running" ? verb("pause", "Pause") : verb("resume", "Resume")}
            {verb("keep", "Keep awake 1h")}
            {verb("idle", "Idle pause: 10m → 30m → off")}
            {m.state.state === "running" ? verb("stop", "Stop") : verb("start", "Start")}
            {m.state.state === "running" && verb("credentials", "Push credentials")}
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
      </header>
      <div className="max-w-[1040px] space-y-4 px-8 py-8">
        <Panel title="Tasks" aside={m.tasks.length || undefined}>
          {m.tasks.length === 0 && <div className="px-4 py-3 text-[14px] text-ink-3">None.</div>}
          {m.tasks.map((name) => {
            const t = (lists.tasks ?? []).find((x) => x.name === name && !x.untracked);
            return (
              <button
                key={name}
                className="flex w-full items-center gap-3 px-4 py-2.5 text-left text-[14px] transition-colors hover:bg-hover"
                onClick={() => t && app.openTask(t.name)}
              >
                <span className="font-medium">{name}</span>
                {t?.project && <span className="ml-auto text-[13px] text-ink-3">{t.project}</span>}
              </button>
            );
          })}
        </Panel>
        <Panel title="tmux panes" aside={sessions.length}>
          {sessions.length === 0 && <div className="px-4 py-3 text-[14px] text-ink-3">None.</div>}
          {sessions.slice(0, 200).map((p) => (
            <div key={p.key} className="flex gap-4 px-4 py-2 text-[13px]">
              <span className="selectable w-56 truncate font-mono text-ink">{`${p.session}:${p.window}.${p.pane}`}</span>
              <span className="w-24 truncate text-ink-2">{p.command}</span>
              <span className="selectable truncate font-mono text-ink-3">{p.cwd}</span>
            </div>
          ))}
        </Panel>
      </div>
    </div>
  );
}

