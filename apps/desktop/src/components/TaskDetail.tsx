// The detail of a task (a worktree and its agents): Overview, Plan, MR, Terminal, and the
// actions of the TUI's leader menu for agent and worktree rows.
import { useEffect, useState } from "react";
import {
  ArrowDownToLine,
  ArrowUpFromLine,
  ExternalLink,
  GitBranch,
  MonitorUp,
  Pencil,
  Send,
  Square,
  SquareTerminal,
  Trash2,
} from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { actions, type TermSpec } from "@/api/actions";
import { useFleet } from "@/api/server";
import { agentsOf, index, primaryReview, reviewKey, taskOf } from "@/api/store";
import type { AgentItem, WorktreeItem } from "@/api/types";
import { cn } from "@/lib/cn";
import type { Sel } from "@/lib/rows";
import {
  activityGlyph,
  activityLabel,
  activityTone,
  ago,
  ciInfo,
  overallInfo,
  reviewInfo,
  toneClass,
} from "@/lib/status";
import { useApp } from "@/state";
import { PlanView } from "./PlanView";
import { ReviewScreen } from "./ReviewScreen";
import { Terminal } from "./Terminal";
import { Button } from "./ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "./ui/tabs";

type TabName = "overview" | "plan" | "review" | "terminal";

export function TaskDetail({ sel }: { sel: Extract<Sel, { kind: "task" }> }) {
  const { lists } = useFleet();
  const ix = index(lists);
  const w = sel.worktree ? ix.worktrees.get(sel.worktree) : undefined;
  const agents: AgentItem[] = w ? agentsOf(ix, w) : [];
  const agent =
    (sel.agent && ix.agents.get(sel.agent)) || agents[0] || undefined;
  const review = w ? primaryReview(ix, w) : null;
  const [tab, setTab] = useState<TabName>(agent?.plan_url ? "plan" : "overview");
  const key = sel.worktree ?? sel.agent;
  useEffect(() => {
    setTab(agent?.plan_url ? "plan" : "overview");
    // A new selection opens on its plan when one waits, else on the overview.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  if (!w && !agent) return <Empty text="This task is gone." />;
  const name = w?.name ?? agent?.cwd.split("/").pop() ?? "";
  const task = taskOf(ix, w?.path);
  const ov = w ? overallInfo[w.overall] : null;

  return (
    <div className="flex h-full flex-col">
      <div className="border-b border-zinc-800/80 px-4 pb-2 pt-3">
        <div className="flex items-center gap-2">
          {agent ? (
            <span className={toneClass[activityTone(agent.activity)]}>
              {activityGlyph[agent.activity]}
            </span>
          ) : (
            ov && <span className={toneClass[ov.tone]}>{ov.glyph}</span>
          )}
          <h1 className="selectable truncate text-[15px] font-semibold">{name}</h1>
          {ov && <span className={cn("text-[12px]", toneClass[ov.tone])}>{ov.label}</span>}
          {agent && (
            <span className={cn("text-[12px]", toneClass[activityTone(agent.activity)])}>
              · {activityLabel[agent.activity]}
            </span>
          )}
          {w?.branch && (
            <span className="ml-auto flex items-center gap-1 text-[11.5px] text-zinc-500">
              <GitBranch size={12} />
              <span className="selectable">{w.branch}</span>
            </span>
          )}
        </div>
        <div className="mt-1 flex flex-wrap items-center gap-x-2 text-[11.5px] text-zinc-500">
          {agent && (
            <span>
              {agent.adapter}
              {agent.mode ? ` · ${agent.mode}` : ""}
              {agent.model ? ` · ${agent.model.split("/").pop()}` : ""}
            </span>
          )}
          {agent?.last_activity && <span>· {ago(agent.last_activity)} ago</span>}
          {w && (
            <span>
              · ↑{w.ahead} ↓{w.behind}
              {w.dirty ? " · modified" : ""}
            </span>
          )}
          {review && (
            <button onClick={() => setTab("review")} className="no-drag hover:text-zinc-200">
              · {review.display_id}{" "}
              <span className={toneClass[reviewInfo[review.status].tone]}>
                {reviewInfo[review.status].label}
              </span>{" "}
              <span className={toneClass[ciInfo[review.ci].tone]}>{ciInfo[review.ci].glyph}</span>
            </button>
          )}
          {(agent?.machine ?? w?.machine) && <span>· ☁ {agent?.machine ?? w?.machine}</span>}
          {task?.created_at && <span>· created {ago(task.created_at)} ago</span>}
        </div>
      </div>

      <Tabs value={tab} onValueChange={(v) => setTab(v as TabName)} className="flex min-h-0 flex-1 flex-col">
        <TabsList>
          <TabsTrigger value="overview">Overview</TabsTrigger>
          <TabsTrigger value="plan" disabled={!agent?.plan_url}>
            Plan {agent?.plan_url && <span className="text-amber-400">◆</span>}
          </TabsTrigger>
          <TabsTrigger value="review" disabled={!review}>
            {review ? `MR ${review.display_id}` : "MR"}
          </TabsTrigger>
          <TabsTrigger value="terminal">Terminal</TabsTrigger>
        </TabsList>
        <TabsContent value="overview" className="min-h-0 flex-1 overflow-y-auto">
          <Overview w={w} agents={agent && !w ? [agent] : agents} />
        </TabsContent>
        <TabsContent value="plan" className="min-h-0 flex-1">
          {agent?.plan_url && <PlanView task={name} url={agent.plan_url} />}
        </TabsContent>
        <TabsContent value="review" className="min-h-0 flex-1 overflow-y-auto">
          {review && <ReviewScreen reviewKey={reviewKey(review)} fallback={review} />}
        </TabsContent>
        <TabsContent value="terminal" forceMount hidden={tab !== "terminal"} className="min-h-0 flex-1">
          {/* Keyed by the selection: a new task starts closed, so nothing attaches until the tab is shown. */}
          <TerminalTab key={key} name={name} w={w} agent={agent} active={tab === "terminal"} />
        </TabsContent>
      </Tabs>
      <ActionBar name={name} w={w} agent={agent} />
    </div>
  );
}

function Overview({ w, agents }: { w?: WorktreeItem; agents: AgentItem[] }) {
  return (
    <div className="space-y-3 p-4">
      {agents.map((a) => (
        <Card key={a.key} title={`Agent · ${a.adapter}`}>
          <Line k="State">
            <span className={toneClass[activityTone(a.activity)]}>
              {activityGlyph[a.activity]} {activityLabel[a.activity]}
            </span>
            {a.running_tool && <span className="text-zinc-500"> · running {a.running_tool}</span>}
          </Line>
          {a.title && <Line k="Title">{a.title}</Line>}
          {a.plan_title && <Line k="Plan">{a.plan_title}</Line>}
          <Line k="Mode / model">
            {a.mode ?? "—"} · {a.model ?? "default"}
          </Line>
          {a.pending.length > 0 && (
            <Line k="Waiting on">
              <span className="text-amber-400">{a.pending.join(", ")}</span>
            </Line>
          )}
          <Line k="Pane">{a.pane_target ?? "—"}</Line>
          <Line k="Directory">{a.cwd}</Line>
        </Card>
      ))}
      {w && (
        <Card title="Worktree">
          <Line k="Path">{w.path}</Line>
          <Line k="Branch">
            {w.branch ?? "(detached)"} {w.upstream && <span className="text-zinc-500">→ {w.upstream}</span>}
          </Line>
          <Line k="Sync">
            ↑{w.ahead} ↓{w.behind} · {w.dirty ? <span className="text-amber-400">modified</span> : "clean"}
          </Line>
          <Line k="Clean up (gc)">
            <span className={w.gc.verdict === "yes" ? "text-emerald-400" : "text-zinc-400"}>
              {w.gc.verdict}: {w.gc.reason}
            </span>
          </Line>
        </Card>
      )}
      {agents.length === 0 && !w && <Empty text="Nothing to show." />}
    </div>
  );
}

function Card({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="rounded-lg border border-zinc-800/80 bg-zinc-900/40">
      <div className="border-b border-zinc-800/80 px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wide text-zinc-500">
        {title}
      </div>
      <div className="space-y-1 px-3 py-2">{children}</div>
    </div>
  );
}

function Line({ k, children }: { k: string; children: React.ReactNode }) {
  return (
    <div className="flex gap-3 text-[12px]">
      <span className="w-28 shrink-0 text-zinc-500">{k}</span>
      <span className="selectable min-w-0 break-all text-zinc-200">{children}</span>
    </div>
  );
}

export function Empty({ text }: { text: string }) {
  return <div className="flex h-full items-center justify-center text-[12px] text-zinc-500">{text}</div>;
}

/** Attach to the agent's tmux pane (or a cloud task through fleet), or a shell here. */
function TerminalTab({
  name,
  w,
  agent,
  active,
}: {
  name: string;
  w?: WorktreeItem;
  agent?: AgentItem;
  active: boolean;
}) {
  const [mode, setMode] = useState<"agent" | "shell">(agent ? "agent" : "shell");
  const [opened, setOpened] = useState(false);
  useEffect(() => {
    if (active) setOpened(true);
  }, [active]);
  const spec: TermSpec | null =
    mode === "agent" && agent
      ? agent.machine
        ? { kind: "fleet", name }
        : agent.pane_target
          ? { kind: "tmux", target: agent.pane_target }
          : null
      : w
        ? { kind: "shell", cwd: w.path }
        : agent
          ? { kind: "shell", cwd: agent.cwd }
          : null;
  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center gap-1 border-b border-zinc-800/80 px-3 py-1">
        <Button variant={mode === "agent" ? "secondary" : "ghost"} disabled={!agent} onClick={() => setMode("agent")}>
          Agent
        </Button>
        <Button variant={mode === "shell" ? "secondary" : "ghost"} onClick={() => setMode("shell")}>
          Shell here
        </Button>
        <span className="ml-2 text-[11px] text-zinc-600">
          {mode === "agent" ? "tmux attach: closing this tab detaches, the agent keeps running" : w?.path}
        </span>
      </div>
      <div className="min-h-0 flex-1">
        {opened && spec ? (
          <Terminal key={JSON.stringify(spec)} spec={spec} active={active} />
        ) : (
          <Empty text={spec ? "" : "No tmux pane for this agent."} />
        )}
      </div>
    </div>
  );
}

function ActionBar({ name, w, agent }: { name: string; w?: WorktreeItem; agent?: AgentItem }) {
  const app = useApp();
  const [msg, setMsg] = useState("");
  const send = async () => {
    const text = msg.trim();
    if (!text) return;
    setMsg("");
    await app.run(`message to ${name}`, () => actions.send(name, text));
  };
  return (
    <div className="border-t border-zinc-800/80 bg-[#0e1014] px-3 py-2">
      {agent && (
        <div className="mb-2 flex items-end gap-2">
          <textarea
            value={msg}
            onChange={(e) => setMsg(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                void send();
              }
            }}
            rows={1}
            placeholder={`Message ${agent.adapter} in ${name}…  (Enter sends, ⇧Enter new line)`}
            className="max-h-32 min-h-[32px] flex-1 resize-none rounded-md border border-zinc-800 bg-zinc-900/70 px-2.5 py-1.5 text-[12.5px] outline-none placeholder:text-zinc-600 focus:border-cyan-700"
          />
          <Button variant="default" size="md" onClick={send} disabled={!msg.trim()}>
            <Send size={13} /> Send
          </Button>
        </div>
      )}
      <div className="flex flex-wrap items-center gap-1.5">
        {agent && (
          <Button
            variant="danger"
            onClick={() =>
              app.open({
                kind: "confirm",
                title: `Stop the agent in ${name}?`,
                body: "Its pane is closed. The conversation can be resumed later.",
                run: () => app.run(`stop ${name}`, () => actions.stop(name)),
              })
            }
          >
            <Square size={12} /> Stop
          </Button>
        )}
        {w && (
          <Button
            onClick={() =>
              // A path is never ambiguous; a cloud task is closed by its slug.
              app.open({ kind: "close", target: w.machine ? name : w.path, name })
            }
          >
            <Trash2 size={12} /> Close task…
          </Button>
        )}
        {w?.branch && (
          <Button onClick={() => app.run(`push ${w.branch}`, () => actions.push(w.path, w.branch!))}>
            <ArrowUpFromLine size={12} /> Push
          </Button>
        )}
        {w && (
          <Button onClick={() => app.run(`pull ${name}`, () => actions.pull(w.path))}>
            <ArrowDownToLine size={12} /> Pull
          </Button>
        )}
        {w && (
          <Button onClick={() => app.open({ kind: "rename", old: name })}>
            <Pencil size={12} /> Rename
          </Button>
        )}
        {agent?.pane_target && (
          <Button
            variant="ghost"
            title="Bring this pane to the front in your terminal app"
            onClick={() => app.run("focus", () => actions.focus(agent.pane_target!))}
          >
            <MonitorUp size={12} /> Open in terminal app
          </Button>
        )}
        {agent?.plan_url && !agent.plan_url.startsWith("remote:") && (
          <Button variant="ghost" onClick={() => openUrl(agent.plan_url!)}>
            <ExternalLink size={12} /> Plan in browser
          </Button>
        )}
        <span className="ml-auto text-[11px] text-zinc-600">
          <SquareTerminal size={11} className="mr-1 inline" />
          {w?.path ?? agent?.cwd}
        </span>
      </div>
    </div>
  );
}
