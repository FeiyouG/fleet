// The detail of a task (a worktree and its agents): Overview, Plan, MR, Terminal, and the
// actions of the TUI's leader menu for agent and worktree rows.
import { useEffect, useRef, useState } from "react";
import {
  ArrowDownToLine,
  ArrowUp,
  ArrowUpFromLine,
  Cloud,
  ExternalLink,
  GitBranch,
  GitPullRequest,
  Laptop,
  MonitorUp,
  Pencil,
  Square,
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
import { Scope } from "./Mark";
import { PlanView } from "./PlanView";
import { ReviewScreen } from "./ReviewScreen";
import { Glyph } from "./Sidebar";
import { Terminal } from "./Terminal";
import { Button, Kbd } from "./ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "./ui/tabs";

type TabName = "overview" | "plan" | "review" | "terminal";

export function TaskDetail({ sel }: { sel: Extract<Sel, { kind: "task" }> }) {
  const { lists } = useFleet();
  const ix = index(lists);
  const w = sel.worktree ? ix.worktrees.get(sel.worktree) : undefined;
  const agents: AgentItem[] = w ? agentsOf(ix, w) : [];
  const agent = (sel.agent && ix.agents.get(sel.agent)) || agents[0] || undefined;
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
  const machine = agent?.machine ?? w?.machine;
  const state = agent
    ? { glyph: activityGlyph[agent.activity], tone: activityTone(agent.activity), label: activityLabel[agent.activity] }
    : ov
      ? { glyph: ov.glyph, tone: ov.tone, label: ov.label }
      : null;
  // The agent's activity leads; the task's overall state also shows when it says more
  // (an idle agent on a failed pipeline, a ready or merged MR).
  const extra = agent && ov && ["failed", "ready", "merged"].includes(w!.overall) ? ov : null;

  return (
    <div className="sky flex h-full flex-col">
      <header className="px-8 pt-7">
        <div className="flex items-center gap-2 text-[13px] text-ink-3">
          <span>{w?.repo ?? "Outside projects"}</span>
          {w?.overall === "needs_you" && (
            <span className="flex items-center gap-1.5 rounded-full bg-signal-soft px-2 py-px text-[12.5px] font-medium text-signal">
              <span className="lamp-warn h-[5px] w-[5px] rounded-full bg-signal" />
              Needs you
            </span>
          )}
        </div>
        <h1 className="selectable mt-1.5 truncate text-[28px] font-semibold leading-[1.15] tracking-[-0.03em] text-ink">
          {name}
        </h1>
        {(agent?.plan_title ?? agent?.title) && (
          <p className="selectable mt-1 truncate text-[15px] text-ink-2">{agent?.plan_title ?? agent?.title}</p>
        )}
        <div className="mt-4 flex flex-wrap items-center gap-1.5">
          {state && (
            <Chip>
              <Glyph glyph={state.glyph} tone={state.tone} className="!h-auto !w-auto" />
              <span className={toneClass[state.tone]}>{state.label}</span>
              {agent?.running_tool && <span className="text-ink-3">{agent.running_tool}</span>}
            </Chip>
          )}
          {extra && (
            <Chip title="Task">
              <Glyph glyph={extra.glyph} tone={extra.tone} className="!h-auto !w-auto" />
              <span className={toneClass[extra.tone]}>{extra.label}</span>
            </Chip>
          )}
          {agent && (
            <Chip>
              {agent.adapter}
              {agent.model && <span className="text-ink-3">{agent.model.split("/").pop()}</span>}
            </Chip>
          )}
          {w?.branch && (
            <Chip title="Branch">
              <GitBranch size={13} strokeWidth={2} className="text-ink-3" />
              <span className="selectable font-mono text-[12.5px]">{w.branch}</span>
              {(w.ahead > 0 || w.behind > 0) && (
                <span className="num text-[12px] text-ink-3">
                  ↑{w.ahead} ↓{w.behind}
                </span>
              )}
              {w.dirty && <span className="text-ink-2">modified</span>}
            </Chip>
          )}
          {review && (
            <Chip onClick={() => setTab("review")} title="Open the review">
              <GitPullRequest size={13} strokeWidth={2} className={toneClass[reviewInfo[review.status].tone]} />
              <span className="num">{review.display_id}</span>
              <span className={toneClass[reviewInfo[review.status].tone]}>{reviewInfo[review.status].label}</span>
              <span className={toneClass[ciInfo[review.ci].tone]} title={ciInfo[review.ci].label}>
                {ciInfo[review.ci].glyph}
              </span>
              <span className="font-mono text-[12.5px] text-ink-3" title="Target branch">
                → {review.target_branch}
              </span>
            </Chip>
          )}
          <Chip title="Machine">
            {machine ? <Cloud size={13} strokeWidth={2} className="text-ink-3" /> : <Laptop size={13} strokeWidth={2} className="text-ink-3" />}
            {machine ?? "This Mac"}
          </Chip>
          {(agent?.last_activity || task?.created_at) && (
            <span className="num px-1.5 text-[13px] text-ink-3">
              {agent?.last_activity ? "active" : "created"} {ago(agent?.last_activity ?? task?.created_at)} ago
            </span>
          )}
        </div>
      </header>

      <Tabs value={tab} onValueChange={(v) => setTab(v as TabName)} className="mt-6 flex min-h-0 flex-1 flex-col">
        <TabsList>
          <TabsTrigger value="overview">Overview</TabsTrigger>
          <TabsTrigger value="plan" disabled={!agent?.plan_url}>
            Plan
            {agent?.plan_url && agent.activity === "wait_plan" && (
              <span className="h-1.5 w-1.5 rounded-full bg-signal" />
            )}
          </TabsTrigger>
          <TabsTrigger value="review" disabled={!review}>
            Review
            {review && <span className="num text-[12px] text-ink-3">{review.display_id}</span>}
          </TabsTrigger>
          <TabsTrigger value="terminal">Terminal</TabsTrigger>
        </TabsList>
        <TabsContent value="overview" className="min-h-0 flex-1 overflow-y-auto">
          <Overview w={w} agents={agent && !w ? [agent] : agents} onPlan={() => setTab("plan")} />
        </TabsContent>
        <TabsContent value="plan" className="min-h-0 flex-1">
          {agent?.plan_url && <PlanView task={name} url={agent.plan_url} />}
        </TabsContent>
        <TabsContent value="review" className="min-h-0 flex-1 overflow-y-auto">
          {review && <ReviewScreen reviewKey={reviewKey(review)} fallback={review} compact />}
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

/** A property of the task, as a quiet pill. Clickable when it leads somewhere. */
export function Chip({
  children,
  onClick,
  title,
}: {
  children: React.ReactNode;
  onClick?: () => void;
  title?: string;
}) {
  const cls =
    "flex h-[28px] items-center gap-1.5 rounded-full border border-line bg-raised px-2.5 text-[13px] text-ink";
  return onClick ? (
    <button title={title} onClick={onClick} className={cn(cls, "transition-colors hover:border-line-strong hover:bg-hover")}>
      {children}
    </button>
  ) : (
    <span title={title} className={cls}>
      {children}
    </span>
  );
}

function Overview({ w, agents, onPlan }: { w?: WorktreeItem; agents: AgentItem[]; onPlan: () => void }) {
  const waiting = agents.find((a) => a.activity.startsWith("wait"));
  return (
    <div className="max-w-[1000px] space-y-4 px-8 py-6">
      {waiting && (
        <div className="flex items-center gap-4 rounded-[14px] border border-signal/25 bg-signal-soft px-4 py-3.5">
          <Glyph glyph={activityGlyph[waiting.activity]} tone="warn" className="text-[16px]" />
          <div className="min-w-0 flex-1">
            <div className="text-[15px] font-medium text-ink">
              {waiting.activity === "wait_plan"
                ? "The agent is waiting for you to review its plan."
                : waiting.activity === "wait_question"
                  ? "The agent asked you a question."
                  : "The agent needs your permission to continue."}
            </div>
            {waiting.pending.length > 0 && (
              <div className="mt-0.5 truncate text-[13.5px] text-ink-2">{waiting.pending.join(" · ")}</div>
            )}
          </div>
          {waiting.plan_url && (
            <Button variant="default" size="md" onClick={onPlan}>
              Review plan
            </Button>
          )}
        </div>
      )}
      {agents.map((a) => (
        <Panel key={a.key} title="Agent" aside={a.adapter}>
          <Line k="State">
            <span className={toneClass[activityTone(a.activity)]}>
              {activityGlyph[a.activity]} {activityLabel[a.activity]}
            </span>
            {a.running_tool && <span className="text-ink-3"> · running {a.running_tool}</span>}
          </Line>
          {a.title && <Line k="Title">{a.title}</Line>}
          <Line k="Mode · model">
            {a.mode ?? "default"} · {a.model ?? "default"}
          </Line>
          {a.pending.length > 0 && (
            <Line k="Waiting on">
              <span className="text-signal">{a.pending.join(", ")}</span>
            </Line>
          )}
          <Line k="Pane" mono>
            {a.pane_target ?? "—"}
          </Line>
          <Line k="Directory" mono>
            {a.cwd}
          </Line>
        </Panel>
      ))}
      {w && (
        <Panel title="Worktree" aside={w.is_main ? "main checkout" : undefined}>
          <Line k="Path" mono>
            {w.path}
          </Line>
          <Line k="Branch" mono>
            {w.branch ?? "(detached)"} {w.upstream && <span className="text-ink-3">→ {w.upstream}</span>}
          </Line>
          <Line k="Sync">
            <span className="num">
              ↑{w.ahead} ↓{w.behind}
            </span>{" "}
            · {w.dirty ? <span className="text-ink">modified</span> : "clean"}
          </Line>
          <Line k="Clean up">
            <span className={w.gc.verdict === "yes" ? "text-ok" : "text-ink-2"}>
              {w.gc.verdict === "yes" ? "Safe to close" : w.gc.verdict === "no" ? "Keep" : "Maybe"}
            </span>
            <span className="text-ink-3"> · {w.gc.reason}</span>
          </Line>
        </Panel>
      )}
      {agents.length === 0 && !w && <Empty text="Nothing to show." />}
    </div>
  );
}

export function Panel({
  title,
  aside,
  children,
  className,
}: {
  title: string;
  aside?: React.ReactNode;
  children: React.ReactNode;
  className?: string;
}) {
  return (
    <section className={cn("overflow-hidden rounded-[14px] border border-line bg-raised", className)}>
      <div className="flex items-center gap-2 px-4 pb-1 pt-3">
        <span className="text-[13px] font-semibold text-ink">{title}</span>
        {aside && <span className="ml-auto text-[13px] text-ink-3">{aside}</span>}
      </div>
      <div className="divide-y divide-line px-1 pb-1">{children}</div>
    </section>
  );
}

function Line({ k, children, mono }: { k: string; children: React.ReactNode; mono?: boolean }) {
  return (
    <div className="flex gap-4 px-3 py-2.5 text-[14px]">
      <span className="w-32 shrink-0 text-ink-3">{k}</span>
      <span className={cn("selectable min-w-0 break-all text-ink", mono && "font-mono text-[13px] leading-[21px]")}>
        {children}
      </span>
    </div>
  );
}

export function Empty({ text, body }: { text: string; body?: React.ReactNode }) {
  return <Scope title={text} body={body} />;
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
      <div className="flex items-center gap-3 px-8 py-2.5">
        <div className="flex rounded-full bg-hover p-[3px]">
          {(["agent", "shell"] as const).map((m) => (
            <button
              key={m}
              disabled={m === "agent" && !agent}
              onClick={() => setMode(m)}
              className={cn(
                "h-[26px] rounded-full px-3 text-[13px] font-medium transition-colors disabled:opacity-40",
                mode === m ? "bg-raised text-ink shadow-[0_0_0_1px_var(--line)]" : "text-ink-3 hover:text-ink-2",
              )}
            >
              {m === "agent" ? "Agent" : "Shell here"}
            </button>
          ))}
        </div>
        <span className="truncate text-[13px] text-ink-3">
          {mode === "agent" ? "Attached with tmux. Leaving this tab detaches; the agent keeps running." : w?.path}
        </span>
      </div>
      <div className="mx-8 mb-5 min-h-0 flex-1 overflow-hidden rounded-[14px] border border-line bg-[var(--term-bg)]">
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
  const ref = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    const t = ref.current;
    if (!t) return;
    t.style.height = "0px";
    t.style.height = `${Math.min(t.scrollHeight, 160)}px`;
  }, [msg]);
  const send = async () => {
    const text = msg.trim();
    if (!text) return;
    setMsg("");
    await app.run(`message to ${name}`, () => actions.send(name, text));
  };
  return (
    <footer className="border-t border-line bg-panel px-8 py-3">
      <div className="flex items-center gap-3">
        {agent && (
          <div className="flex min-w-0 flex-1 items-end gap-2 rounded-[22px] border border-line-strong bg-raised py-1.5 pl-4 pr-1.5 transition-[border-color,box-shadow] focus-within:border-focus focus-within:shadow-[0_0_0_3px_color-mix(in_srgb,var(--focus)_22%,transparent)]">
            <textarea
              ref={ref}
              value={msg}
              onChange={(e) => setMsg(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  void send();
                }
              }}
              rows={1}
              placeholder={`Message ${agent.adapter}`}
              className="min-h-[28px] flex-1 resize-none bg-transparent py-1 text-[14.5px] leading-[20px] text-ink outline-none placeholder:text-ink-3"
            />
            <button
              onClick={send}
              disabled={!msg.trim()}
              title="Send (Enter)"
              className="grid h-7 w-7 place-items-center rounded-full bg-primary text-on-primary transition-opacity disabled:bg-line-strong disabled:text-ink-3"
            >
              <ArrowUp size={15} strokeWidth={2.25} />
            </button>
          </div>
        )}
        <div className={cn("flex items-center gap-1", !agent && "flex-1")}>
          {w?.branch && (
            <Button variant="ghost" title="Push" onClick={() => app.run(`push ${w.branch}`, () => actions.push(w.path, w.branch!))}>
              <ArrowUpFromLine size={15} strokeWidth={1.75} /> Push
            </Button>
          )}
          {w && (
            <Button variant="ghost" title="Pull" onClick={() => app.run(`pull ${name}`, () => actions.pull(w.path))}>
              <ArrowDownToLine size={15} strokeWidth={1.75} /> Pull
            </Button>
          )}
          {w && (
            <Button variant="ghost" size="icon" title="Rename" onClick={() => app.open({ kind: "rename", old: name })}>
              <Pencil size={15} strokeWidth={1.75} />
            </Button>
          )}
          {agent?.pane_target && (
            <Button
              variant="ghost"
              size="icon"
              title="Bring this pane to the front in your terminal app"
              onClick={() => app.run("focus", () => actions.focus(agent.pane_target!))}
            >
              <MonitorUp size={15} strokeWidth={1.75} />
            </Button>
          )}
          {agent?.plan_url && !agent.plan_url.startsWith("remote:") && (
            <Button variant="ghost" size="icon" title="Plan in browser" onClick={() => openUrl(agent.plan_url!)}>
              <ExternalLink size={15} strokeWidth={1.75} />
            </Button>
          )}
          {!agent && <span className="flex-1" />}
          <span className="mx-1.5 h-5 w-px bg-line" />
          {agent && (
            <Button
              variant="ghost"
              title="Stop the agent"
              onClick={() =>
                app.open({
                  kind: "confirm",
                  title: `Stop the agent in ${name}?`,
                  body: "Its pane is closed. The conversation can be resumed later.",
                  run: () => app.run(`stop ${name}`, () => actions.stop(name)),
                })
              }
            >
              <Square size={13} strokeWidth={2} /> Stop
            </Button>
          )}
          {w && (
            <Button
              variant="ghost"
              className="hover:!text-bad"
              title="Close the task: remove its worktree and branch"
              onClick={() =>
                // A path is never ambiguous; a cloud task is closed by its slug.
                app.open({ kind: "close", target: w.machine ? name : w.path, name })
              }
            >
              <Trash2 size={15} strokeWidth={1.75} /> Close
            </Button>
          )}
        </div>
      </div>
      {agent && (
        <div className="mt-1.5 flex items-center gap-3 pl-1 text-[12px] text-ink-3">
          <span>
            <Kbd className="h-[18px] text-[12px]">↵</Kbd> send
          </span>
          <span>
            <Kbd className="h-[18px] text-[12px]">⇧↵</Kbd> new line
          </span>
          <span className="selectable ml-auto truncate font-mono">{w?.path ?? agent.cwd}</span>
        </div>
      )}
    </footer>
  );
}
