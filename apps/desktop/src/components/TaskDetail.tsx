// A task (spec: task-ui): Overview, Plan, Workspaces, Changes and Review, with the CLI's
// verbs on everything shown. Verbs take addresses (`task`, `task/ws`, `task/ws/term`), so
// the app, the TUI and `fleet` mean the same thing by each.
import { useEffect, useMemo, useRef, useState } from "react";
import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import {
  ArrowDownToLine,
  ArrowUp,
  ArrowUpFromLine,
  ChevronDown,
  Cloud,
  Code2,
  Cpu,
  FileDiff as FileDiffIcon,
  GitBranch,
  GitPullRequest,
  Laptop,
  Maximize2,
  Minimize2,
  PanelRightClose,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Square,
  TerminalSquare,
  Trash2,
  UserPlus,
  X,
} from "lucide-react";
import { actions, type TermSpec } from "@/api/actions";
import { chatActions, useChat } from "@/api/chat";
import { useFleet } from "@/api/server";
import {
  agentWorkspaces,
  awake,
  index,
  reviewKey,
  runOf,
  terminalsOf,
  workspacesOf,
  type Index,
} from "@/api/store";
import type { AgentItem, FileChange, Lists, TaskItem, TerminalItem, WorkspaceItem } from "@/api/types";
import { cn } from "@/lib/cn";
import type { Sel } from "@/lib/rows";
import {
  activityGlyph,
  activityTone,
  agentStateLabel,
  ago,
  ciInfo,
  reviewInfo,
  taskStateInfo,
  toneClass,
} from "@/lib/status";
import { useApp, type TaskTab } from "@/state";
import { Scope } from "./Mark";
import { AgentChat, CHAT_HARNESSES, ModeBadge } from "./AgentChat";
import { PlanView } from "./PlanView";
import { FileDiff, ReviewScreen } from "./ReviewScreen";
import { Glyph } from "./Sidebar";
import { Terminal } from "./Terminal";
import { Button, Kbd } from "./ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "./ui/tabs";

/** A unique viewer session name per view: closing it ends the viewer, never the process. */
let viewerSeq = 0;
const newViewer = () => `app${Date.now().toString(36)}${++viewerSeq}`;

export function TaskDetail({ sel }: { sel: Extract<Sel, { kind: "task" }> }) {
  const app = useApp();
  const { lists } = useFleet();
  const ix = index(lists);
  const task = ix.tasks.get(sel.task);
  const wss = task ? workspacesOf(ix, task) : [];
  const agents = task ? agentWorkspaces(ix, task) : [];
  const withPlan = agents.filter((w) => runOf(ix, w)?.plan_url);
  const { focus, setFocus } = app;

  // A new selection opens where it is needed: a waiting plan, a question, else the overview.
  useEffect(() => {
    if (!task) return;
    const pick = (sel.ws && ix.workspaces.get(sel.ws)) || agents[0];
    const run = pick ? runOf(ix, pick) : undefined;
    const tab: TaskTab =
      run?.activity === "wait_plan" && run.plan_url
        ? "plan"
        : run?.activity === "wait_question" || run?.activity === "wait_permission"
          ? "workspaces"
          : sel.ws
            ? "workspaces"
            : "overview";
    setFocus({ tab, ws: pick?.key, term: undefined, pane: undefined, want: undefined });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sel.task, sel.ws]);

  if (!task) return <Empty text="This task is gone." />;
  const st = taskStateInfo[task.state];
  const focused = (focus.ws && ix.workspaces.get(focus.ws)) || agents[0] || wss[0];
  const review = task.review;
  return (
    <div className="sky flex h-full flex-col">
      <header className="px-8 pt-7">
        <div className="flex items-center gap-2 text-[13px] text-ink-3">
          <span>{task.project ?? "Outside projects"}</span>
          {task.state === "needs_you" && (
            <span className="flex items-center gap-1.5 rounded-full bg-signal-soft px-2 py-px text-[12.5px] font-medium text-signal">
              <span className="lamp-warn h-[5px] w-[5px] rounded-full bg-signal" />
              Needs you
            </span>
          )}
          {task.untracked && <span className="text-ink-2">· started outside fleet</span>}
        </div>
        <h1 className="selectable mt-1.5 truncate text-[28px] font-semibold leading-[1.15] tracking-[-0.03em] text-ink">
          {task.name}
        </h1>
        {task.title && <p className="selectable mt-1 truncate text-[15px] text-ink-2">{task.title}</p>}
        <div className="mt-4 flex flex-wrap items-center gap-1.5">
          <Chip>
            <Glyph glyph={st.glyph} tone={st.tone} className="!h-auto !w-auto" />
            <span className={toneClass[st.tone]}>{st.label}</span>
          </Chip>
          {task.branch && (
            <Chip title="Task branch → base">
              <GitBranch size={13} strokeWidth={2} className="text-ink-3" />
              <span className="selectable font-mono text-[12.5px]">{task.branch}</span>
              <span className="font-mono text-[12.5px] text-ink-3">→ {task.base ?? "main"}</span>
            </Chip>
          )}
          {review && (
            <Chip onClick={() => setFocus({ tab: "review" })} title="Open the review">
              <GitPullRequest size={13} strokeWidth={2} className={toneClass[reviewInfo[review.status].tone]} />
              <span className="num">{review.display_id}</span>
              <span className={toneClass[reviewInfo[review.status].tone]}>{reviewInfo[review.status].label}</span>
              <span className={toneClass[ciInfo[review.ci].tone]} title={ciInfo[review.ci].label}>
                {ciInfo[review.ci].glyph}
              </span>
            </Chip>
          )}
          {task.preset && <Chip title="Preset">{task.preset}</Chip>}
          <Chip title="Agents">
            <Cpu size={13} strokeWidth={2} className="text-ink-3" />
            {agents.length === 1 ? "1 agent" : `${agents.length} agents`}
          </Chip>
          {task.created_at && <span className="num px-1.5 text-[13px] text-ink-3">created {ago(task.created_at)} ago</span>}
        </div>
      </header>

      <Tabs
        value={focus.tab}
        onValueChange={(v) => setFocus({ tab: v as TaskTab })}
        className="mt-6 flex min-h-0 flex-1 flex-col"
      >
        <TabsList>
          <TabsTrigger value="overview">Overview</TabsTrigger>
          <TabsTrigger value="plan" disabled={!withPlan.length}>
            Plan
            {withPlan.some((w) => runOf(ix, w)?.activity === "wait_plan") && (
              <span className="h-1.5 w-1.5 rounded-full bg-signal" />
            )}
          </TabsTrigger>
          <TabsTrigger value="workspaces" disabled={!wss.length}>
            Workspaces <span className="num text-[12px] text-ink-3">{wss.length || ""}</span>
          </TabsTrigger>
          <TabsTrigger value="changes" disabled={task.untracked || !wss.length}>
            Changes
          </TabsTrigger>
          <TabsTrigger value="review" disabled={!review}>
            Review
            {review && <span className="num text-[12px] text-ink-3">{review.display_id}</span>}
          </TabsTrigger>
        </TabsList>
        <TabsContent value="overview" className="min-h-0 flex-1 overflow-y-auto">
          <Overview task={task} ix={ix} lists={lists} active={focus.tab === "overview"} />
        </TabsContent>
        <TabsContent value="plan" className="flex min-h-0 flex-1 flex-col">
          {focus.tab === "plan" && <PlanTab ix={ix} wss={withPlan} />}
        </TabsContent>
        <TabsContent value="workspaces" className="flex min-h-0 flex-1 flex-col">
          {focus.tab === "workspaces" && <WorkspacesTab task={task} ix={ix} lists={lists} wss={wss} />}
        </TabsContent>
        <TabsContent value="changes" className="min-h-0 flex-1 overflow-y-auto">
          {focus.tab === "changes" && <ChangesTab ix={ix} wss={wss} />}
        </TabsContent>
        <TabsContent value="review" className="min-h-0 flex-1 overflow-y-auto">
          {review && focus.tab === "review" && <ReviewScreen reviewKey={reviewKey(review)} fallback={review} compact />}
        </TabsContent>
      </Tabs>
      <ActionBar task={task} ws={focused?.agent ? focused : agents[0]} ix={ix} />
    </div>
  );
}

// ───────────────────────── small parts ─────────────────────────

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
        <span className="text-[14px] font-semibold text-ink">{title}</span>
        {aside && <span className="ml-auto flex items-center gap-1 text-[13px] text-ink-3">{aside}</span>}
      </div>
      <div className="divide-y divide-line px-1 pb-1">{children}</div>
    </section>
  );
}

function Line({ k, children, mono }: { k: string; children: React.ReactNode; mono?: boolean }) {
  return (
    <div className="flex gap-4 px-3 py-2.5 text-[14px]">
      <span className="w-32 shrink-0 text-ink-3">{k}</span>
      <span className={cn("selectable min-w-0 break-words text-ink", mono && "break-all font-mono text-[13px] leading-[21px]")}>
        {children}
      </span>
    </div>
  );
}

export function Empty({ text, body }: { text: string; body?: React.ReactNode }) {
  return <Scope title={text} body={body} />;
}

/** Pill switcher (agents, terminals, workspaces), as the view capsule in the title bar. */
function Pills<T extends string>({
  items,
  value,
  onChange,
  aside,
}: {
  items: { key: T; label: React.ReactNode; title?: string }[];
  value: T | undefined;
  onChange: (k: T) => void;
  aside?: React.ReactNode;
}) {
  return (
    <div className="flex flex-wrap items-center gap-2 px-8 py-2.5">
      <div className="flex flex-wrap rounded-full bg-hover p-[3px]">
        {items.map((i) => (
          <button
            key={i.key}
            title={i.title}
            onClick={() => onChange(i.key)}
            className={cn(
              "flex h-[26px] items-center gap-1.5 rounded-full px-3 text-[13px] font-medium transition-colors",
              value === i.key ? "bg-raised text-ink shadow-[0_0_0_1px_var(--line)]" : "text-ink-3 hover:text-ink-2",
            )}
          >
            {i.label}
          </button>
        ))}
      </div>
      {aside}
    </div>
  );
}

function MachineLabel({ w, lists }: { w: WorkspaceItem; lists: Lists }) {
  const m = lists.machines.find((x) => x.id === w.machine_id || x.name === w.machine_name);
  const state = w.remote && m && m.state.state !== "running" ? m.state.state : null;
  return (
    <span className="flex items-center gap-1 text-ink-2" title={w.remote ? "Sandbox" : "This Mac"}>
      {w.remote ? <Cloud size={13} strokeWidth={2} className="text-ink-3" /> : <Laptop size={13} strokeWidth={2} className="text-ink-3" />}
      {w.machine_name}
      {state && <span className="text-ink-3">· {state}</span>}
    </span>
  );
}

function agentGlyph(ix: Index, w: WorkspaceItem) {
  const run = runOf(ix, w);
  const a = run?.activity ?? w.agent?.activity ?? "none";
  if (w.agent?.stopped) return <Glyph glyph="■" tone={w.agent.stopped.startsWith("crashed") ? "bad" : "dim"} />;
  return <Glyph glyph={activityGlyph[a]} tone={activityTone(a)} />;
}

// ───────────────────────── Overview ─────────────────────────

function Overview({ task, ix, lists, active }: { task: TaskItem; ix: Index; lists: Lists; active: boolean }) {
  const app = useApp();
  const wss = workspacesOf(ix, task);
  const waiting = wss.filter((w) => runOf(ix, w)?.activity.startsWith("wait"));
  const [lines, setLines] = useState<Record<string, string>>({});
  // The last line on each agent's screen, refreshed while the Overview is shown. Sandboxes
  // publish theirs (nothing runs on a cloud machine for it); only this Mac's are asked.
  const live = wss.filter((w) => w.agent && !w.agent.stopped && !w.remote).map((w) => w.address);
  const liveKey = live.join(" ");
  useEffect(() => {
    if (!active || !live.length) return;
    let gone = false;
    const tick = () =>
      actions.screenLines(live).then(
        (v) => !gone && setLines(v),
        () => {},
      );
    void tick();
    const t = setInterval(tick, 5000);
    return () => {
      gone = true;
      clearInterval(t);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active, liveKey]);
  const first = wss.find((w) => w.worktree)?.worktree;
  const pushState = !first
    ? "—"
    : !first.upstream
      ? "not on the forge yet"
      : first.ahead
        ? `↑${first.ahead} not pushed${first.behind ? ` · ↓${first.behind} to pull` : ""}`
        : first.behind
          ? `↓${first.behind} to pull`
          : "pushed";
  const mode = wss.find((w) => w.agent?.mode)?.agent?.mode;
  return (
    <div className="max-w-[1040px] space-y-4 px-8 py-6">
      {waiting.map((w) => {
        const run = runOf(ix, w)!;
        return (
          <div key={w.key} className="flex items-center gap-4 rounded-[14px] border border-signal/25 bg-signal-soft px-4 py-3.5">
            <Glyph glyph={activityGlyph[run.activity]} tone="warn" className="text-[16px]" />
            <div className="min-w-0 flex-1">
              <div className="text-[15px] font-medium text-ink">
                <span className="font-mono text-[14px]">{w.address}</span>{" "}
                {run.activity === "wait_plan"
                  ? "is waiting for you to review its plan."
                  : run.activity === "wait_question"
                    ? "asked you a question."
                    : "needs your permission to continue."}
              </div>
              {run.pending.length > 0 && <div className="mt-0.5 truncate text-[13.5px] text-ink-2">{run.pending.join(" · ")}</div>}
            </div>
            <Button
              variant={run.activity === "wait_plan" ? "default" : "secondary"}
              size="md"
              onClick={() => app.setFocus({ tab: run.activity === "wait_plan" ? "plan" : "workspaces", ws: w.key })}
            >
              {run.activity === "wait_plan" ? "Review plan" : "Answer"}
            </Button>
          </div>
        );
      })}
      <Panel title="Task" aside={task.kind === "review" ? "review" : undefined}>
        {task.title && <Line k="Title">{task.title}</Line>}
        {task.prompt && (
          <Line k="First prompt">
            <Expandable text={task.prompt} />
          </Line>
        )}
        {!task.untracked && (
          <Line k="Context">
            <ContextEditor task={task} />
          </Line>
        )}
        {(task.preset || mode) && (
          <Line k="Preset · mode">
            {task.preset ?? "—"} · {mode ?? "default"}
          </Line>
        )}
        {task.branch && (
          <Line k="Branch" mono>
            {task.branch} <span className="text-ink-3">→ {task.base ?? "main"}</span>
          </Line>
        )}
        {task.branch && <Line k="Push">{pushState}</Line>}
        {task.old_names.length > 0 && <Line k="Was">{task.old_names.join(", ")}</Line>}
      </Panel>
      {task.review && (
        <Panel title="Review" aside={<span className="num">{task.review.display_id}</span>}>
          <Line k="Title">{task.review.title}</Line>
          <Line k="State">
            <span className={toneClass[reviewInfo[task.review.status].tone]}>{reviewInfo[task.review.status].label}</span>
          </Line>
          <Line k="CI">
            <span className={toneClass[ciInfo[task.review.ci].tone]}>
              {ciInfo[task.review.ci].glyph} {ciInfo[task.review.ci].label.replace(/^CI /, "")}
            </span>
          </Line>
          <Line k="Threads">
            <span className={task.review.threads.unresolved ? "text-signal" : "text-ink"}>
              {task.review.threads.unresolved} open
            </span>
            <span className="text-ink-3"> · {task.review.threads.resolved} resolved</span>
          </Line>
          <Line k="Approvals">{task.review.approvals.length ? task.review.approvals.join(", ") : "none yet"}</Line>
        </Panel>
      )}
      <Panel
        title="Workspaces"
        aside={
          !task.untracked && (
            <>
              <Button variant="ghost" onClick={() => app.open({ kind: "addAgent", task: task.name })} title="Add agent (⇧⌘A)">
                <UserPlus size={14} strokeWidth={1.75} /> Add agent
              </Button>
              <Button
                variant="ghost"
                title="Your own terminal, in a workspace without an agent"
                onClick={() => app.run(`terminal in ${task.name}`, () => actions.termAdd(task.name, { mine: true }))}
              >
                <Plus size={14} strokeWidth={1.75} /> Your workspace
              </Button>
            </>
          )
        }
      >
        {wss.length === 0 && (
          <div className="flex items-center gap-3 px-3 py-3 text-[14px] text-ink-2">
            Parked: no workspace. Its branch and review are kept.
            <Button
              className="ml-auto"
              onClick={() => app.open({ kind: "addAgent", task: task.name })}
            >
              Reopen with an agent
            </Button>
          </div>
        )}
        {wss.map((w) => (
          <WorkspaceLine key={w.key} w={w} ix={ix} lists={lists} line={w.remote ? (w.screen_line ?? undefined) : lines[w.address]} untracked={task.untracked} />
        ))}
      </Panel>
    </div>
  );
}

function Expandable({ text }: { text: string }) {
  const [open, setOpen] = useState(false);
  const long = text.length > 280 || text.split("\n").length > 4;
  return (
    <span className="block">
      <span className={cn("block whitespace-pre-wrap", !open && long && "line-clamp-4")}>{text}</span>
      {long && (
        <button className="mt-1 text-[13px] text-ink-3 hover:text-ink-2" onClick={() => setOpen(!open)}>
          {open ? "Show less" : "Show more"}
        </button>
      )}
    </span>
  );
}

function ContextEditor({ task }: { task: TaskItem }) {
  const app = useApp();
  const [edit, setEdit] = useState(false);
  const [v, setV] = useState(task.context ?? "");
  useEffect(() => setV(task.context ?? ""), [task.context]);
  if (!edit)
    return (
      <span className="flex items-start gap-2">
        <span className={cn("whitespace-pre-wrap", !task.context && "text-ink-3")}>
          {task.context || "None. Agents added later get it in their brief."}
        </span>
        <button className="shrink-0 text-ink-3 hover:text-ink" title="Edit the context" onClick={() => setEdit(true)}>
          <Pencil size={13} strokeWidth={1.75} />
        </button>
      </span>
    );
  return (
    <span className="block">
      <textarea
        autoFocus
        value={v}
        onChange={(e) => setV(e.target.value)}
        rows={4}
        className="w-full resize-y rounded-[10px] border border-line-strong bg-sunken px-3 py-2 text-[14px] text-ink outline-none focus:border-focus"
      />
      <span className="mt-2 flex gap-2">
        <Button
          onClick={async () => {
            setEdit(false);
            await app.run(`context of ${task.name}`, () => actions.taskEdit(task.name, { context: v }));
          }}
        >
          Save
        </Button>
        <Button variant="ghost" onClick={() => setEdit(false)}>
          Cancel
        </Button>
      </span>
    </span>
  );
}

function WorkspaceLine({
  w,
  ix,
  lists,
  line,
  untracked,
}: {
  w: WorkspaceItem;
  ix: Index;
  lists: Lists;
  line?: string;
  untracked: boolean;
}) {
  const app = useApp();
  const run = runOf(ix, w);
  const a = w.agent;
  const wt = w.worktree;
  const terms = terminalsOf(ix, w);
  return (
    <div className="px-3 py-3 text-[14px]">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        {a ? agentGlyph(ix, w) : <Glyph glyph="·" tone="dim" />}
        <button
          className="font-mono text-[13.5px] text-ink hover:underline"
          onClick={() => app.setFocus({ tab: "workspaces", ws: w.key, term: undefined, pane: undefined })}
        >
          {w.address || w.name}
        </button>
        <span className="text-ink-2">{a ? a.harness : "your workspace"}</span>
        <MachineLabel w={w} lists={lists} />
        {a && <span className="text-ink-3">{(run?.model ?? a.model ?? "default model").split("/").pop()}</span>}
        {a && <ModeBadge mode={run?.mode ?? a.mode} />}
        {a && (
          <span className={toneClass[a.stopped ? (a.stopped.startsWith("crashed") ? "bad" : "dim") : activityTone(run?.activity ?? a.activity)]}>
            {agentStateLabel({ stopped: a.stopped, activity: run?.activity ?? a.activity, paused: a.paused })}
            {run?.last_activity && <span className="text-ink-3"> for {ago(run.last_activity)}</span>}
          </span>
        )}
      </div>
      {line && <div className="selectable mt-1.5 truncate pl-[30px] font-mono text-[12.5px] text-ink-2">{line}</div>}
      <div className="mt-1.5 flex flex-wrap items-center gap-2 pl-[30px] text-[13px] text-ink-3">
        {terms.map((t) => (
          <button
            key={t.key}
            className="rounded-full border border-line px-2 py-px font-mono text-[12px] hover:border-line-strong hover:text-ink-2"
            onClick={() => app.setFocus({ tab: "workspaces", ws: w.key, term: t.key, pane: a ? "split" : "term" })}
          >
            {t.name}
            {!t.running && " (ended)"}
          </button>
        ))}
        {wt && (
          <span className="num">
            {wt.dirty ? <span className="text-ink-2">modified</span> : "clean"} ·{" "}
            {wt.upstream ? `↑${wt.ahead} ↓${wt.behind}` : "not on the forge"}
          </span>
        )}
        {w.pending.map((p) => (
          <span key={p} className="text-ink-2">
            pending: {p}
          </span>
        ))}
        {!untracked && wt && wt.behind > 0 && (
          <Button variant="ghost" onClick={() => app.run(`pull ${w.address}`, () => actions.taskPull(w.address))}>
            <ArrowDownToLine size={14} strokeWidth={1.75} /> Pull
          </Button>
        )}
        {!untracked && wt && (wt.ahead > 0 || !wt.upstream) && w.local_branch && (
          <Button variant="ghost" onClick={() => app.run(`push ${w.address}`, () => actions.taskPush(w.address))}>
            <ArrowUpFromLine size={14} strokeWidth={1.75} /> Push
          </Button>
        )}
      </div>
    </div>
  );
}

// ───────────────────────── Plan ─────────────────────────

function PlanTab({ ix, wss }: { ix: Index; wss: WorkspaceItem[] }) {
  const { focus, setFocus } = useApp();
  // The plan that waits first; the others one click away.
  const sorted = [...wss].sort(
    (a, b) => Number(runOf(ix, b)?.activity === "wait_plan") - Number(runOf(ix, a)?.activity === "wait_plan"),
  );
  const cur = sorted.find((w) => w.key === focus.ws) ?? sorted[0];
  if (!cur) return <Empty text="No agent has a plan." />;
  const run = runOf(ix, cur)!;
  return (
    <>
      {sorted.length > 1 && (
        <Pills
          items={sorted.map((w) => ({
            key: w.key,
            label: (
              <>
                {agentGlyph(ix, w)}
                {w.name}
              </>
            ),
          }))}
          value={cur.key}
          onChange={(k) => setFocus({ ws: k })}
        />
      )}
      <div className="min-h-0 flex-1">
        <PlanView key={cur.key} task={cur.address} url={run.plan_url!} />
      </div>
    </>
  );
}

// ───────────────────────── Workspaces ─────────────────────────

/** One process of a task, attached only while shown. A paused sandbox waits for a click. */
function ProcessView({
  address,
  w,
  lists,
  label,
  controls,
}: {
  address: string;
  w: WorkspaceItem;
  lists: Lists;
  label: React.ReactNode;
  controls?: React.ReactNode;
}) {
  const [woken, setWoken] = useState(awake(lists, w));
  const viewer = useMemo(() => newViewer(), [address]);
  const spec: TermSpec = { kind: "address", address, viewer };
  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-[14px] border border-line bg-[var(--term-bg)]">
      <div
        className="flex items-center gap-2 border-b border-line px-3 py-1.5 text-[12.5px] text-ink-3"
        title="Leaving this view detaches; it keeps running."
      >
        <span className="min-w-0 flex-1 truncate font-mono text-ink-2">{label}</span>
        {controls && <span className="flex shrink-0 items-center gap-0.5">{controls}</span>}
      </div>
      <div className="min-h-0 flex-1">
        {woken ? (
          <Terminal key={address} spec={spec} active />
        ) : (
          <div className="grid h-full place-items-center">
            <Button onClick={() => setWoken(true)}>Wake {w.machine_name} and attach</Button>
          </div>
        )}
      </div>
    </div>
  );
}

/** A small icon button in a pane's header. */
function PaneButton({ title, onClick, children, bad }: { title: string; onClick: () => void; children: React.ReactNode; bad?: boolean }) {
  return (
    <button
      title={title}
      aria-label={title}
      onClick={onClick}
      className={cn("grid h-6 w-6 place-items-center rounded-md text-ink-3 hover:bg-hover hover:text-ink", bad && "hover:!text-bad")}
    >
      {children}
    </button>
  );
}

/** Show a terminal of a workspace (⌘T): its first running one, else a new one. Without a
 *  workspace, a new workspace of your own with its terminal. */
export async function showTerminal(app: ReturnType<typeof useApp>, ix: Index, task: TaskItem, ws?: WorkspaceItem) {
  const pane = ws && !ws.agent ? "term" : "split";
  const running = ws ? terminalsOf(ix, ws).find((t) => t.running) : undefined;
  if (ws && running) {
    app.setFocus({ tab: "workspaces", ws: ws.key, term: running.key, pane });
    return;
  }
  const at = ws?.address || task.name;
  const addr = await app.run(`terminal in ${at}`, () => (ws ? actions.termAdd(ws.address) : actions.termAdd(task.name, { mine: true })));
  if (addr) app.setFocus({ tab: "workspaces", ws: ws?.key, pane: ws ? pane : "term", want: addr });
}

/** Add another terminal to a workspace and show it. */
async function addTerminal(app: ReturnType<typeof useApp>, ws: WorkspaceItem) {
  const addr = await app.run(`terminal in ${ws.address}`, () => actions.termAdd(ws.address));
  if (addr) app.setFocus({ want: addr, pane: ws.agent ? "split" : "term" });
}

/** Every workspace of the task, one at a time: an agent's shows the agent (chat or its
 *  harness) and, when asked, its terminal beside it; one of your own shows its terminal. */
function WorkspacesTab({ task, ix, lists, wss }: { task: TaskItem; ix: Index; lists: Lists; wss: WorkspaceItem[] }) {
  const app = useApp();
  const { focus, setFocus } = app;
  // A terminal just asked for opens as soon as the lists have it.
  useEffect(() => {
    if (!focus.want) return;
    const t = [...ix.terminals.values()].find((x) => x.address === focus.want);
    if (t) setFocus({ term: t.key, ws: t.workspace_key, want: undefined });
  }, [focus.want, ix, setFocus]);
  const cur = wss.find((w) => w.key === focus.ws) ?? wss.find((w) => w.agent) ?? wss[0];
  const a = cur?.agent;
  const untracked = task.untracked;
  // On a sandbox only opencode's chat is served (through the sandbox's private link to its port).
  const hasChat =
    !!a && !untracked && !a.stopped && (cur.remote ? a.harness === "opencode" : CHAT_HARNESSES.includes(a.harness));
  const harnessOpen = !hasChat || focus.harness === true;
  const { chat, error } = useChat(cur && hasChat && !harnessOpen ? cur.address : null);
  if (!cur) return <Empty text="No workspace." />;
  const run = runOf(ix, cur);
  const terms = terminalsOf(ix, cur);
  const term = terms.find((t) => t.key === focus.term) ?? terms.find((t) => t.running) ?? terms[0];
  // An agent's workspace shows the agent alone until a terminal is asked for.
  const pane = !a ? "term" : term ? (focus.pane ?? "agent") : "agent";
  const openHarness = () => {
    // Prompts held for the chat go to the harness's own dialog before it shows. A sandbox
    // holds none: asking would wake it and open its link for nothing.
    if (!cur.remote) void chatActions.release(cur.address).catch(() => {});
    setFocus({ harness: true });
  };

  const agentView = !a ? null : untracked ? (
    run?.pane_target ? (
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-[14px] border border-line bg-[var(--term-bg)]">
        <Terminal key={run.key} spec={{ kind: "tmux", target: run.pane_target }} active />
      </div>
    ) : (
      <Empty text="Started outside fleet, in no tmux pane." body={<span className="font-mono">fleet task adopt {cur.path}</span>} />
    )
  ) : a.stopped ? (
    <div className="grid flex-1 place-items-center rounded-[14px] border border-line">
      <div className="text-center">
        <div className="text-[15px] text-ink">{cur.address} is {a.stopped}.</div>
        <Button className="mt-3" onClick={() => app.run(`restart ${cur.address}`, () => actions.taskRestart(cur.address))}>
          <RotateCcw size={14} strokeWidth={1.75} /> Restart it
        </Button>
      </div>
    </div>
  ) : harnessOpen ? (
    <ProcessView address={cur.address} w={cur} lists={lists} label={`${cur.address} · ${a.harness}`} />
  ) : (
    <AgentChat chat={chat} error={error} mode={run?.mode ?? a.mode} onOpenHarness={openHarness} />
  );

  const termView = term && (
    <ProcessView
      key={term.key}
      address={term.address}
      w={cur}
      lists={lists}
      label={
        terms.length > 1 ? (
          <span className="flex flex-wrap gap-1">
            {terms.map((t) => (
              <button
                key={t.key}
                onClick={() => setFocus({ term: t.key })}
                className={cn(
                  "rounded-full px-2 py-px font-mono text-[12px]",
                  t.key === term.key ? "bg-raised text-ink shadow-[0_0_0_1px_var(--line)]" : "text-ink-3 hover:text-ink-2",
                )}
              >
                {t.name}
                {!t.running && " (ended)"}
              </button>
            ))}
          </span>
        ) : (
          term.address
        )
      }
      controls={
        <>
          <PaneButton title="New terminal in this workspace" onClick={() => void addTerminal(app, cur)}>
            <Plus size={14} strokeWidth={1.75} />
          </PaneButton>
          {a && pane === "split" && (
            <PaneButton title="Enlarge the terminal" onClick={() => setFocus({ pane: "term" })}>
              <Maximize2 size={13} strokeWidth={1.75} />
            </PaneButton>
          )}
          {a && pane === "term" && (
            <PaneButton title="Show the agent beside it" onClick={() => setFocus({ pane: "split" })}>
              <Minimize2 size={13} strokeWidth={1.75} />
            </PaneButton>
          )}
          {a && (
            <PaneButton title="Enlarge the agent (hide the terminal; it keeps running)" onClick={() => setFocus({ pane: "agent" })}>
              <PanelRightClose size={14} strokeWidth={1.75} />
            </PaneButton>
          )}
          {!untracked && (
            <PaneButton title="Close this terminal (⌘⌫): whatever runs in it ends" bad onClick={() => closeTerminal(app, term)}>
              <X size={14} strokeWidth={1.75} />
            </PaneButton>
          )}
        </>
      }
    />
  );

  return (
    <>
      <Pills
        items={wss.map((w) => ({
          key: w.key,
          title: w.agent ? w.address : `${w.address}: your workspace`,
          label: (
            <>
              {w.agent ? agentGlyph(ix, w) : <TerminalSquare size={13} strokeWidth={1.75} className="text-ink-3" />}
              {w.name}
            </>
          ),
        }))}
        value={cur.key}
        onChange={(k) => setFocus({ ws: k, term: undefined, pane: undefined })}
        aside={
          !untracked && (
            <span className="ml-auto flex flex-wrap items-center gap-1">
              {hasChat && (
                <span className="mr-1 inline-flex rounded-full p-0.5 shadow-[0_0_0_1px_var(--line)]">
                  {(["Chat", "Harness"] as const).map((v) => {
                    const on = (v === "Harness") === harnessOpen;
                    return (
                      <button
                        key={v}
                        onClick={() => (v === "Harness" ? openHarness() : setFocus({ harness: false }))}
                        title={v === "Chat" ? "The conversation, the same for every harness" : `${a!.harness}'s own TUI`}
                        className={cn(
                          "rounded-full px-3 py-1 text-[12.5px]",
                          on ? "bg-raised text-ink shadow-[0_0_0_1px_var(--line)]" : "text-ink-3 hover:text-ink-2",
                        )}
                      >
                        {v}
                      </button>
                    );
                  })}
                </span>
              )}
              {a && (
                <>
                  <ModeBadge mode={run?.mode ?? a.mode} />
                  <Button
                    variant="ghost"
                    title="Change the model (⌘M): it resumes its conversation"
                    onClick={() => app.open({ kind: "model", address: cur.address, current: run?.model ?? a.model })}
                  >
                    {(run?.model ?? a.model)?.split("/").pop() ?? "default model"}
                  </Button>
                  <Button
                    variant="ghost"
                    title="Restart: a new run of the same conversation"
                    onClick={() =>
                      app.open({
                        kind: "confirm",
                        title: `Restart ${cur.address}?`,
                        body: "It continues its conversation in a new run.",
                        run: () => app.run(`restart ${cur.address}`, () => actions.taskRestart(cur.address)),
                      })
                    }
                  >
                    <RotateCcw size={14} strokeWidth={1.75} /> Restart
                  </Button>
                  <Button
                    variant="ghost"
                    title="Stop: the run ends; its checkout, terminals and conversation stay"
                    onClick={() =>
                      app.open({
                        kind: "confirm",
                        title: `Stop ${cur.address}?`,
                        body: "Its checkout, terminals and conversation stay. Restart brings it back.",
                        run: () => app.run(`stop ${cur.address}`, () => actions.taskStop(cur.address)),
                      })
                    }
                  >
                    <Square size={13} strokeWidth={2} /> Stop
                  </Button>
                </>
              )}
              <Button variant="ghost" title="What it changed" onClick={() => setFocus({ tab: "changes", ws: cur.key })}>
                <FileDiffIcon size={14} strokeWidth={1.75} /> Diff
              </Button>
              <Button variant="ghost" title="Open in editor" onClick={() => app.run(`open ${cur.address}`, () => actions.openEditor(cur.address))}>
                <Code2 size={14} strokeWidth={1.75} /> Editor
              </Button>
              {a && pane === "agent" && (
                <Button variant="ghost" title="Show a terminal of this workspace beside the agent (⌘T)" onClick={() => void showTerminal(app, ix, task, cur)}>
                  <TerminalSquare size={14} strokeWidth={1.75} /> Terminal
                </Button>
              )}
              <Button
                variant="ghost"
                className="hover:!text-bad"
                title={a ? "Close this workspace: its agent, terminals, checkout and branch" : "Close this workspace: its terminals and checkout"}
                onClick={() => app.open({ kind: "closeAddr", address: cur.address })}
              >
                <Trash2 size={14} strokeWidth={1.75} />
              </Button>
              <NewMenu app={app} ix={ix} task={task} />
            </span>
          )
        }
      />
      <div className="mx-8 mb-4 flex min-h-0 flex-1 gap-3">
        {pane !== "term" && agentView}
        {pane !== "agent" &&
          (termView ? (
            <div className={cn("flex min-h-0 flex-col", pane === "split" ? "w-[44%] min-w-[320px]" : "flex-1")}>{termView}</div>
          ) : (
            <Empty
              text="No terminal in this workspace."
              body={
                !untracked && (
                  <Button className="mt-3" onClick={() => void addTerminal(app, cur)}>
                    <Plus size={14} strokeWidth={1.75} /> Terminal
                  </Button>
                )
              }
            />
          ))}
      </div>
    </>
  );
}

/** "New": an agent (the add-agent dialog picks which) or a terminal in a workspace of your own. */
function NewMenu({ app, ix, task }: { app: ReturnType<typeof useApp>; ix: Index; task: TaskItem }) {
  const item =
    "flex cursor-default items-center gap-2 rounded-md px-2.5 py-1.5 text-[13px] text-ink outline-none data-[highlighted]:bg-hover";
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <Button title="New agent (⇧⌘A) or terminal">
          <Plus size={14} strokeWidth={1.75} /> New <ChevronDown size={13} strokeWidth={1.75} />
        </Button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          align="end"
          sideOffset={6}
          className="z-50 min-w-[220px] rounded-[10px] border border-line bg-raised p-1 shadow-lg"
        >
          <DropdownMenu.Item className={item} onSelect={() => app.open({ kind: "addAgent", task: task.name })}>
            <UserPlus size={14} strokeWidth={1.75} className="text-ink-3" />
            Agent…
            <span className="ml-auto text-[12px] text-ink-3">its own checkout</span>
          </DropdownMenu.Item>
          <DropdownMenu.Item className={item} onSelect={() => void showTerminal(app, ix, task)}>
            <TerminalSquare size={14} strokeWidth={1.75} className="text-ink-3" />
            Terminal
            <span className="ml-auto text-[12px] text-ink-3">your workspace</span>
          </DropdownMenu.Item>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

/** Close a terminal: it ends after a confirm (⌘⌫). */
export function closeTerminal(app: ReturnType<typeof useApp>, t: TerminalItem) {
  app.open({
    kind: "confirm",
    title: `Close ${t.address}?`,
    body: "Whatever runs in it ends.",
    run: async () => {
      const p = await actions.taskClosePlan(t.address);
      return app.run(`close ${t.address}`, () => actions.applyPlan(p.id));
    },
  });
}

// ───────────────────────── Changes ─────────────────────────

function ChangesTab({ ix, wss }: { ix: Index; wss: WorkspaceItem[] }) {
  const app = useApp();
  const { focus, setFocus } = app;
  const cur = wss.find((w) => w.key === focus.ws) ?? wss[0];
  const [files, setFiles] = useState<FileChange[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [n, setN] = useState(0);
  useEffect(() => {
    if (!cur) return;
    setFiles(null);
    setErr(null);
    actions.taskChanges(cur.address).then(setFiles, (e) => setErr(String(e)));
  }, [cur?.address, n]);
  if (!cur) return <Empty text="No workspace." />;
  const wt = cur.worktree;
  const added = files?.reduce((s, f) => s + f.added, 0) ?? 0;
  const removed = files?.reduce((s, f) => s + f.removed, 0) ?? 0;
  return (
    <>
      <Pills
        items={wss.map((w) => ({ key: w.key, label: <>{w.agent ? agentGlyph(ix, w) : null}{w.name}</> }))}
        value={cur.key}
        onChange={(k) => setFocus({ ws: k })}
        aside={
          <span className="ml-auto flex items-center gap-1">
            {wt && (
              <span className="num px-2 text-[13px] text-ink-3">
                {wt.upstream ? `↑${wt.ahead} ↓${wt.behind}` : "not on the forge"}
              </span>
            )}
            <Button variant="ghost" onClick={() => setN((x) => x + 1)} title="Refresh">
              <RefreshCw size={14} strokeWidth={1.75} />
            </Button>
            <Button variant="ghost" onClick={() => app.run(`pull ${cur.address}`, () => actions.taskPull(cur.address))}>
              <ArrowDownToLine size={14} strokeWidth={1.75} /> Pull
            </Button>
            <Button variant="ghost" onClick={() => app.run(`push ${cur.address}`, () => actions.taskPush(cur.address))}>
              <ArrowUpFromLine size={14} strokeWidth={1.75} /> Push
            </Button>
          </span>
        }
      />
      <div className="max-w-[1100px] px-8 pb-8">
        {err && <div className="text-[14px] text-bad">{err}</div>}
        {!files && !err && <div className="beacon text-[14px] text-ink-3">Comparing with the base…</div>}
        {files && files.length === 0 && <Empty text="No changes against the base." />}
        {files && files.length > 0 && (
          <section className="overflow-hidden rounded-[14px] border border-line bg-raised">
            <div className="flex items-center gap-2 px-4 py-2.5 text-[14px]">
              <span className="font-semibold">{files.length === 1 ? "1 file" : `${files.length} files`}</span>
              <span className="num text-[13px]">
                <span className="text-ok">+{added}</span> <span className="text-bad">−{removed}</span>
              </span>
              <span className="ml-auto font-mono text-[12.5px] text-ink-3">{cur.local_branch}</span>
            </div>
            {files.map((f) => (
              <FileDiff key={f.path} f={f} />
            ))}
          </section>
        )}
      </div>
    </>
  );
}

// ───────────────────────── the action bar ─────────────────────────

function ActionBar({ task, ws, ix }: { task: TaskItem; ws?: WorkspaceItem; ix: Index }) {
  const app = useApp();
  const [msg, setMsg] = useState("");
  const ref = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    const t = ref.current;
    if (!t) return;
    t.style.height = "0px";
    t.style.height = `${Math.min(t.scrollHeight, 160)}px`;
  }, [msg]);
  const run: AgentItem | undefined = ws ? runOf(ix, ws) : undefined;
  const canSend = !!ws?.agent && !ws.agent.stopped && !task.untracked;
  const send = async () => {
    const text = msg.trim();
    if (!text || !ws) return;
    setMsg("");
    await app.run(`message to ${ws.address}`, () => actions.taskSend(ws.address, text));
  };
  return (
    <footer className="border-t border-line bg-panel px-8 py-3">
      <div className="flex items-center gap-3">
        {canSend ? (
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
              placeholder={`Message ${ws!.address}${run ? "" : " (stopped: restart it first)"}`}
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
        ) : (
          <span className="flex-1 text-[13.5px] text-ink-3">
            {task.untracked ? (
              <>
                Started outside fleet. <span className="font-mono">fleet task adopt</span> makes it a task.
              </>
            ) : (
              "No running agent to message."
            )}
          </span>
        )}
        {!task.untracked && (
          <div className="flex items-center gap-1">
            <Button variant="ghost" title="Add an agent (⇧⌘A)" onClick={() => app.open({ kind: "addAgent", task: task.name })}>
              <UserPlus size={15} strokeWidth={1.75} /> Agent
            </Button>
            <Button variant="ghost" size="icon" title="Rename the task" onClick={() => app.open({ kind: "rename", old: task.name })}>
              <Pencil size={15} strokeWidth={1.75} />
            </Button>
            <span className="mx-1.5 h-5 w-px bg-line" />
            <Button
              variant="ghost"
              title="Stop every agent and terminal of the task; everything stays"
              onClick={() =>
                app.open({
                  kind: "confirm",
                  title: `Stop ${task.name}?`,
                  body: "Every agent and terminal ends. Checkouts, records and conversations stay; restart brings them back.",
                  run: () => app.run(`stop ${task.name}`, () => actions.taskStop(task.name)),
                })
              }
            >
              <Square size={13} strokeWidth={2} /> Stop
            </Button>
            <Button
              variant="ghost"
              className="hover:!text-bad"
              title="Close the task: every workspace and its local branch (the forge branch stays)"
              onClick={() => app.open({ kind: "closeAddr", address: task.name })}
            >
              <Trash2 size={15} strokeWidth={1.75} /> Close
            </Button>
          </div>
        )}
      </div>
      {canSend && (
        <div className="mt-1.5 flex items-center gap-3 pl-1 text-[12px] text-ink-3">
          <span>
            <Kbd className="h-[18px] text-[12px]">↵</Kbd> send
          </span>
          <span>
            <Kbd className="h-[18px] text-[12px]">⇧↵</Kbd> new line
          </span>
          <span className="selectable ml-auto truncate font-mono">{ws?.path}</span>
        </div>
      )}
    </footer>
  );
}
