// An agent as a chat, the same for every harness (spec: desktop, "Agent chat with the harness
// one click away"): your messages, the agent's replies, its tool calls folded into steps,
// todos, and permission and question cards it can be answered from. The harness's own TUI is
// the other side of the Chat | Harness toggle in the Agents tab.
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Circle,
  CircleDot,
  Loader2,
  MessageCircleQuestion,
  ShieldQuestion,
  Square,
  SquareTerminal,
  X,
} from "lucide-react";
import { chatActions, type ChatItem, type Conversation } from "@/api/chat";
import { cn } from "@/lib/cn";
import { modeChip } from "@/lib/status";
import { useApp } from "@/state";
import { Markdown } from "./Markdown";
import { Button } from "./ui/button";

type Kind<K extends ChatItem["kind"]> = Extract<ChatItem, { kind: K }>;
type Tool = Kind<"tool">;

/** Consecutive tool calls (and the reasoning between them) shown as one block of steps. */
type Row = { kind: "item"; item: ChatItem } | { kind: "steps"; id: string; items: ChatItem[] };

export function rows(items: ChatItem[]): Row[] {
  const out: Row[] = [];
  for (const it of items) {
    if (it.kind === "tool" || it.kind === "reasoning") {
      const last = out[out.length - 1];
      if (last?.kind === "steps") last.items.push(it);
      else out.push({ kind: "steps", id: `steps:${it.id}`, items: [it] });
    } else {
      out.push({ kind: "item", item: it });
    }
  }
  // A lone thought is not a step.
  return out.map((r) =>
    r.kind === "steps" && r.items.every((i) => i.kind === "reasoning") ? { kind: "item", item: r.items[0] } : r,
  );
}

/** The agent's mode (build, plan, a custom agent) as a coloured chip. */
export function ModeBadge({ mode }: { mode: string | null | undefined }) {
  if (!mode) return null;
  return (
    <span
      title={`Mode: ${mode}`}
      className={cn("rounded-full px-2 py-px font-mono text-[12px] capitalize leading-[18px]", modeChip(mode))}
    >
      {mode}
    </span>
  );
}

/** Harnesses fleet has a chat for (crates/fleet-core/src/agents/chat.rs `adapter_for`). */
export const CHAT_HARNESSES = ["opencode", "claude", "codex"];

export function AgentChat({
  chat,
  error,
  mode,
  onOpenHarness,
}: {
  chat: Conversation | null;
  error: string | null;
  /** The agent's current mode (from its run), shown next to the status. */
  mode?: string | null;
  onOpenHarness: () => void;
}) {
  const app = useApp();
  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const list = useMemo(() => rows(chat?.items ?? []), [chat?.items]);
  // Follow the newest item while the view is at the bottom.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [list]);
  if (!chat) {
    return (
      <div className="grid flex-1 place-items-center rounded-[14px] border border-line text-[13.5px] text-ink-3">
        {error ?? (
          <span className="flex items-center gap-2">
            <Loader2 size={14} className="animate-spin" /> Loading the conversation…
          </span>
        )}
      </div>
    );
  }
  const caps = chat.capabilities;
  const working = chat.status === "working";
  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-[14px] border border-line bg-panel">
      <div
        ref={scroller}
        onScroll={(e) => {
          const el = e.currentTarget;
          stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
        }}
        className="selectable min-h-0 flex-1 overflow-y-auto px-5 py-4"
      >
        {list.length === 0 && (
          <div className="py-10 text-center text-[13.5px] text-ink-3">Nothing said yet.</div>
        )}
        <div className="mx-auto flex max-w-[860px] flex-col gap-3">
          {list.map((r) =>
            r.kind === "steps" ? (
              <Steps key={r.id} items={r.items} />
            ) : (
              <Item key={r.item.id} item={r.item} chat={chat} onOpenHarness={onOpenHarness} />
            ),
          )}
        </div>
      </div>
      <div className="flex items-center gap-2 border-t border-line px-4 py-2 text-[12.5px] text-ink-3">
        <ModeBadge mode={mode} />
        <StatusDot status={chat.status} />
        <span>
          {
            {
              idle: "Idle",
              working: "Working…",
              waiting: "Waiting for you",
              stopped: "Stopped",
            }[chat.status]
          }
        </span>
        {error && <span className="truncate text-bad">{error}</span>}
        {!caps.live_text && chat.status !== "stopped" && (
          <span title="This harness writes its log per message, not per word">updates per message</span>
        )}
        <span className="ml-auto flex items-center gap-1">
          {working && caps.interrupt && (
            <Button
              variant="ghost"
              title="Stop this turn (the agent keeps its conversation)"
              onClick={() => app.run(`stop turn of ${chat.address}`, () => chatActions.interrupt(chat.address))}
            >
              <Square size={12} strokeWidth={2.25} /> Stop
            </Button>
          )}
          <Button variant="ghost" title="Show the harness's own TUI" onClick={onOpenHarness}>
            <SquareTerminal size={14} strokeWidth={1.75} /> {chat.harness}
          </Button>
        </span>
      </div>
    </div>
  );
}

function StatusDot({ status }: { status: Conversation["status"] }) {
  const c = {
    idle: "bg-ink-3",
    working: "bg-[var(--working,#22d3ee)] animate-pulse",
    waiting: "bg-[var(--warn,#eab308)]",
    stopped: "bg-line-strong",
  }[status];
  return <span className={cn("h-2 w-2 rounded-full", c)} />;
}

function Item({ item, chat, onOpenHarness }: { item: ChatItem; chat: Conversation; onOpenHarness: () => void }) {
  switch (item.kind) {
    case "user":
      return <UserMessage text={item.text} />;
    case "assistant":
      return <Markdown className="text-[14.5px] leading-[1.6]">{item.text}</Markdown>;
    case "reasoning":
      return <Thought text={item.text} />;
    case "tool":
      return <Steps items={[item]} />;
    case "todo":
      return <Todos item={item} />;
    case "permission":
      return <PermissionCard item={item} chat={chat} onOpenHarness={onOpenHarness} />;
    case "question":
      return <QuestionCard item={item} chat={chat} onOpenHarness={onOpenHarness} />;
    case "notice":
      return <div className="text-center text-[12.5px] text-ink-3">{item.text}</div>;
  }
}

function UserMessage({ text }: { text: string }) {
  const long = text.length > 700;
  const [all, setAll] = useState(false);
  return (
    <div className="ml-auto max-w-[82%] rounded-[16px] rounded-br-[6px] bg-raised px-4 py-2.5 text-[14px] leading-[1.55] text-ink shadow-[0_0_0_1px_var(--line)]">
      <div className="whitespace-pre-wrap break-words">{long && !all ? `${text.slice(0, 700)}…` : text}</div>
      {long && (
        <button className="mt-1 text-[12.5px] text-ink-3 hover:text-ink-2" onClick={() => setAll(!all)}>
          {all ? "Show less" : `Show all (${text.length.toLocaleString()} characters)`}
        </button>
      )}
    </div>
  );
}

function Thought({ text }: { text: string }) {
  const [open, setOpen] = useState(false);
  return (
    <button onClick={() => setOpen(!open)} className="text-left text-[13px] italic text-ink-3 hover:text-ink-2">
      {open ? <ChevronDown size={13} className="mr-1 inline" /> : <ChevronRight size={13} className="mr-1 inline" />}
      Thinking
      {open && <div className="mt-1 whitespace-pre-wrap not-italic">{text}</div>}
    </button>
  );
}

function toolIcon(status: Tool["status"]) {
  switch (status) {
    case "running":
    case "pending":
      return <Loader2 size={13} className="animate-spin text-ink-3" />;
    case "done":
      return <Check size={13} className="text-good" />;
    case "error":
      return <X size={13} className="text-bad" />;
  }
}

/** Tool calls folded into "N steps"; the running one stays visible. */
function Steps({ items }: { items: ChatItem[] }) {
  const tools = items.filter((i): i is Tool => i.kind === "tool");
  const running = tools.find((t) => t.status === "running" || t.status === "pending");
  const [open, setOpen] = useState(false);
  if (tools.length === 0) return null;
  const last = running ?? tools[tools.length - 1];
  const failed = tools.filter((t) => t.status === "error").length;
  return (
    <div className="rounded-[12px] border border-line">
      <button
        onClick={() => setOpen(!open)}
        className="flex w-full items-center gap-2 px-3 py-2 text-left text-[13px] text-ink-2 hover:bg-hover"
      >
        {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
        <span className="text-ink">
          {tools.length === 1 ? "1 step" : `${tools.length} steps`}
        </span>
        {failed > 0 && <span className="text-bad">{failed} failed</span>}
        {!open && (
          <span className="flex min-w-0 items-center gap-1.5 text-ink-3">
            {toolIcon(last.status)}
            <span className="font-mono text-[12px]">{last.name}</span>
            <span className="truncate font-mono text-[12px]">{last.title}</span>
          </span>
        )}
      </button>
      {open && (
        <div className="border-t border-line">
          {items.map((i) =>
            i.kind === "tool" ? (
              <ToolRow key={i.id} t={i} />
            ) : i.kind === "reasoning" ? (
              <div key={i.id} className="px-3 py-1.5">
                <Thought text={i.text} />
              </div>
            ) : null,
          )}
        </div>
      )}
    </div>
  );
}

function ToolRow({ t }: { t: Tool }) {
  const [open, setOpen] = useState(false);
  const [all, setAll] = useState(false);
  const out = t.output ?? "";
  const lines = out.split("\n");
  const shown = all ? out : lines.slice(0, 30).join("\n");
  const input = typeof t.input === "object" && t.input ? (t.input as Record<string, unknown>) : {};
  return (
    <div className="border-b border-line last:border-b-0">
      <button
        onClick={() => setOpen(!open)}
        className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-[12.5px] hover:bg-hover"
      >
        {toolIcon(t.status)}
        <span className="font-mono text-ink-2">{t.name}</span>
        <span className="truncate font-mono text-ink-3">{t.title}</span>
      </button>
      {open && (
        <div className="space-y-2 px-3 pb-3 font-mono text-[12px]">
          {Object.keys(input).length > 0 && (
            <pre className="max-h-[220px] overflow-auto whitespace-pre-wrap rounded-[8px] bg-[var(--term-bg)] p-2 text-ink-2">
              {typeof input.command === "string" ? input.command : JSON.stringify(input, null, 2)}
            </pre>
          )}
          {out && (
            <pre
              className={cn(
                "max-h-[360px] overflow-auto whitespace-pre-wrap rounded-[8px] bg-[var(--term-bg)] p-2",
                t.status === "error" ? "text-bad" : "text-ink-2",
              )}
            >
              {shown}
            </pre>
          )}
          {lines.length > 30 && (
            <button className="text-ink-3 hover:text-ink-2" onClick={() => setAll(!all)}>
              {all ? "Show less" : `Show more (+${lines.length - 30} lines)`}
            </button>
          )}
        </div>
      )}
    </div>
  );
}

function Todos({ item }: { item: Kind<"todo"> }) {
  const done = item.items.filter((t) => t.status === "completed").length;
  return (
    <div className="rounded-[12px] border border-line px-4 py-3">
      <div className="mb-1.5 text-[12.5px] text-ink-3">
        Todo · {done}/{item.items.length} done
      </div>
      <ul className="space-y-1 text-[13.5px]">
        {item.items.map((t, i) => (
          <li key={i} className="flex items-start gap-2">
            {t.status === "completed" ? (
              <Check size={14} className="mt-[3px] text-good" />
            ) : t.status === "in_progress" ? (
              <CircleDot size={14} className="mt-[3px] text-ink" />
            ) : (
              <Circle size={14} className="mt-[3px] text-ink-3" />
            )}
            <span className={cn(t.status === "completed" && "text-ink-3 line-through", t.status === "cancelled" && "text-ink-3")}>
              {t.text}
            </span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function Elsewhere({ onOpenHarness }: { onOpenHarness: () => void }) {
  return (
    <div className="mt-2 flex items-center gap-2 text-[13px] text-ink-3">
      Answer it in the harness.
      <Button variant="ghost" onClick={onOpenHarness}>
        <SquareTerminal size={14} strokeWidth={1.75} /> Open harness
      </Button>
    </div>
  );
}

function PermissionCard({
  item,
  chat,
  onOpenHarness,
}: {
  item: Kind<"permission">;
  chat: Conversation;
  onOpenHarness: () => void;
}) {
  const app = useApp();
  const [sent, setSent] = useState<string | null>(null);
  const open = item.state === "open" && chat.capabilities.permissions;
  return (
    <div
      className={cn(
        "rounded-[14px] border px-4 py-3",
        item.state === "open" ? "border-[var(--warn,#eab308)] bg-[color-mix(in_srgb,var(--warn,#eab308)_6%,transparent)]" : "border-line",
      )}
    >
      <div className="flex items-center gap-2 text-[14px] text-ink">
        <ShieldQuestion size={16} strokeWidth={1.75} />
        {item.title}
      </div>
      {item.detail && (
        <pre className="mt-2 max-h-[180px] overflow-auto whitespace-pre-wrap rounded-[8px] bg-[var(--term-bg)] p-2 font-mono text-[12.5px] text-ink-2">
          {item.detail}
        </pre>
      )}
      {open ? (
        <div className="mt-3 flex flex-wrap gap-2">
          {item.options.map((o, i) => (
            <Button
              key={o.id}
              variant={i === 0 ? "default" : o.id === "reject" || o.id === "deny" ? "danger" : "secondary"}
              disabled={sent !== null}
              onClick={async () => {
                setSent(o.id);
                const r = await app.run(o.label, async () => {
                  await chatActions.answerPermission(chat.address, item.request, o.id);
                  return `${o.label}: sent to ${chat.harness}`;
                });
                if (r === undefined) setSent(null);
              }}
            >
              {sent === o.id && <Loader2 size={13} className="animate-spin" />}
              {o.label}
            </Button>
          ))}
        </div>
      ) : item.state === "answered" ? (
        <div className="mt-2 text-[13px] text-ink-3">Answered.</div>
      ) : (
        <Elsewhere onOpenHarness={onOpenHarness} />
      )}
    </div>
  );
}

function QuestionCard({
  item,
  chat,
  onOpenHarness,
}: {
  item: Kind<"question">;
  chat: Conversation;
  onOpenHarness: () => void;
}) {
  const app = useApp();
  const [picked, setPicked] = useState<string[][]>(() => item.questions.map(() => []));
  const [other, setOther] = useState<string[]>(() => item.questions.map(() => ""));
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    setPicked(item.questions.map(() => []));
    setOther(item.questions.map(() => ""));
  }, [item.request, item.questions]);
  const open = item.state === "open" && chat.capabilities.questions;
  const answers = item.questions.map((_, i) => [...picked[i], ...(other[i].trim() ? [other[i].trim()] : [])]);
  const ready = answers.every((a) => a.length > 0);
  return (
    <div
      className={cn(
        "rounded-[14px] border px-4 py-3",
        item.state === "open" ? "border-[var(--warn,#eab308)] bg-[color-mix(in_srgb,var(--warn,#eab308)_6%,transparent)]" : "border-line",
      )}
    >
      {item.questions.map((q, qi) => (
        <div key={qi} className={cn(qi > 0 && "mt-4")}>
          <div className="flex items-start gap-2 text-[14px] text-ink">
            <MessageCircleQuestion size={16} strokeWidth={1.75} className="mt-[2px] shrink-0" />
            <span>
              {q.header && <span className="mr-2 text-[12.5px] uppercase tracking-wide text-ink-3">{q.header}</span>}
              {q.question}
            </span>
          </div>
          {open && (
            <div className="mt-2 flex flex-col gap-1.5 pl-6">
              {q.options.map((o) => {
                const on = picked[qi].includes(o.label);
                return (
                  <button
                    key={o.label}
                    onClick={() =>
                      setPicked((p) =>
                        p.map((x, i) =>
                          i !== qi ? x : q.multiple ? (on ? x.filter((l) => l !== o.label) : [...x, o.label]) : on ? [] : [o.label],
                        ),
                      )
                    }
                    className={cn(
                      "rounded-[10px] border px-3 py-2 text-left text-[13.5px] transition-colors",
                      on ? "border-focus bg-[color-mix(in_srgb,var(--focus)_10%,transparent)]" : "border-line hover:bg-hover",
                    )}
                  >
                    <span className="text-ink">{o.label}</span>
                    {o.description && <span className="ml-2 text-ink-3">{o.description}</span>}
                  </button>
                );
              })}
              <input
                value={other[qi]}
                onChange={(e) => setOther((o) => o.map((x, i) => (i === qi ? e.target.value : x)))}
                placeholder="Other…"
                className="rounded-[10px] border border-line bg-transparent px-3 py-2 text-[13.5px] text-ink outline-none placeholder:text-ink-3 focus:border-focus"
              />
            </div>
          )}
        </div>
      ))}
      {open ? (
        <div className="mt-3 flex gap-2 pl-6">
          <Button
            disabled={!ready || busy}
            onClick={async () => {
              setBusy(true);
              const r = await app.run("answer", async () => {
                await chatActions.answerQuestion(chat.address, item.request, answers);
                return `answer sent to ${chat.harness}`;
              });
              if (r === undefined) setBusy(false);
            }}
          >
            {busy && <Loader2 size={13} className="animate-spin" />}
            Answer
          </Button>
        </div>
      ) : item.state === "answered" ? (
        <div className="mt-2 text-[13px] text-ink-3">Answered.</div>
      ) : (
        <Elsewhere onOpenHarness={onOpenHarness} />
      )}
    </div>
  );
}
