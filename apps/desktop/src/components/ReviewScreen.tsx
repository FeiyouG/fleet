// One MR/PR drawn by the app from the forge-neutral detail the server returns
// (GET /v1/reviews/{key}, fetched with the glab/gh login you already have): description,
// CI jobs, threads with their comments, changed files with diffs.
import { useLayoutEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Check, ChevronRight, ExternalLink, FileCode2, GitBranch, GitPullRequest, MessageSquare } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { shell } from "@/api/shell";
import type { Comment, FileChange, ReviewDetail, ReviewRow, Thread } from "@/api/types";
import { cn } from "@/lib/cn";
import { ago, ciInfo, jobTone, reviewInfo, toneBg, toneClass } from "@/lib/status";
import { Markdown } from "./Markdown";
import { Chip } from "./TaskDetail";
import { Button } from "./ui/button";

const open = (url: string) => void openUrl(url).catch(() => window.open(url, "_blank"));

export function ReviewScreen({
  reviewKey,
  fallback,
  compact,
  aside,
}: {
  reviewKey: string;
  fallback: ReviewRow;
  /** Inside a task: the task header already names the branch, so the header is smaller. */
  compact?: boolean;
  /** Extra controls on the right of the header (the Reviews view puts its agent actions here). */
  aside?: React.ReactNode;
}) {
  const q = useQuery({
    queryKey: ["review", reviewKey],
    queryFn: async () => JSON.parse(await shell.fetchReview(reviewKey)) as ReviewDetail,
  });
  const r = q.data?.review ?? fallback;
  const s = reviewInfo[r.status];
  const forge = r.source.startsWith("gitlab") ? "GitLab" : "GitHub";
  return (
    <div className="pb-10">
      <header className={cn("px-8", compact ? "pt-5" : "pt-7")}>
        <div className="flex items-start gap-4">
          <div className="min-w-0 flex-1">
            {!compact && <div className="text-[13px] text-ink-3">{r.source.split(":")[1] ?? r.source}</div>}
            <h1
              className={cn(
                "selectable font-semibold tracking-[-0.02em] text-ink",
                compact ? "text-[20px] leading-[1.25]" : "mt-1.5 text-[28px] leading-[1.15] tracking-[-0.03em]",
              )}
            >
              <span className="num font-normal text-ink-3">{r.display_id}</span> {r.title}
            </h1>
          </div>
          <div className="flex shrink-0 items-center gap-2 pt-1">
            {aside}
            <Button variant="secondary" onClick={() => open(r.url)}>
              <ExternalLink size={14} strokeWidth={1.75} /> {forge}
            </Button>
          </div>
        </div>
        <div className="mt-4 flex flex-wrap items-center gap-1.5">
          <Chip>
            <GitPullRequest size={13} strokeWidth={2} className={toneClass[s.tone]} />
            <span className={toneClass[s.tone]}>{s.label}</span>
          </Chip>
          {r.status !== "ci_failed" && (
            <Chip>
              <span className={toneClass[ciInfo[r.ci].tone]}>{ciInfo[r.ci].glyph}</span>
              {ciInfo[r.ci].label}
            </Chip>
          )}
          <Chip>
            <MessageSquare size={13} strokeWidth={2} className="text-ink-3" />
            {r.threads.unresolved ? (
              <span className="text-signal">{r.threads.unresolved} open</span>
            ) : (
              <span>All resolved</span>
            )}
            <span className="num text-ink-3">{r.threads.total}</span>
          </Chip>
          <Chip>
            <Check size={13} strokeWidth={2} className={r.approvals.length ? "text-ok" : "text-ink-3"} />
            {r.approvals.length ? r.approvals.join(", ") : <span className="text-ink-2">No approvals</span>}
          </Chip>
          {!compact && (
            <Chip>
              <GitBranch size={13} strokeWidth={2} className="text-ink-3" />
              <span className="selectable font-mono text-[12.5px]">
                {r.source_branch} <span className="text-ink-3">→</span> {r.target_branch}
              </span>
            </Chip>
          )}
          <span className="num px-1.5 text-[12.5px] text-ink-3">
            {r.author} · updated {ago(r.updated_at)} ago
          </span>
        </div>
      </header>

      <div className="mt-2 max-w-[1040px] px-8">
        {q.isLoading && <Skeleton />}
        {q.error && (
          <div className="mt-6 rounded-[10px] border border-bad/40 px-4 py-3 text-[14px] text-bad">
            {String(q.error)}
          </div>
        )}
        {q.data && <Body d={q.data} />}
      </div>
    </div>
  );
}

function Skeleton() {
  return (
    <div className="mt-8 space-y-3">
      {[92, 76, 84, 60].map((w, i) => (
        <div key={i} className="beacon h-3.5 rounded bg-sunken" style={{ width: `${w}%` }} />
      ))}
    </div>
  );
}

function Section({
  title,
  count,
  right,
  children,
}: {
  title: string;
  count?: React.ReactNode;
  right?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <section className="mt-10">
      <div className="mb-3.5 flex items-center gap-2.5">
        <h2 className="text-[14px] font-semibold tracking-[-0.01em] text-ink">{title}</h2>
        {count !== undefined && <span className="num text-[12.5px] text-ink-3">{count}</span>}
        <span className="h-px flex-1 bg-line" />
        {right}
      </div>
      {children}
    </section>
  );
}

type ThreadFilter = "open" | "all";

function Body({ d }: { d: ReviewDetail }) {
  const open_ = d.threads.filter((t) => t.resolvable && !t.resolved).length;
  const [filter, setFilter] = useState<ThreadFilter>(open_ ? "open" : "all");
  const shown = d.threads.filter((t) => filter === "all" || !t.resolvable || !t.resolved);
  return (
    <>
      <Section title="Description">
        {d.description.trim() ? (
          <Collapsible max={420} on="canvas">
            <Markdown>{d.description}</Markdown>
          </Collapsible>
        ) : (
          <div className="text-[14px] text-ink-3">No description.</div>
        )}
      </Section>

      {d.pipeline.length > 0 && (
        <Section title="Pipeline" count={d.pipeline.length}>
          <div className="overflow-hidden rounded-[14px] border border-line bg-raised">
            {d.pipeline.map((j, i) => (
              <button
                key={i}
                onClick={() => j.url && open(j.url)}
                className="flex w-full items-center gap-3 border-line px-4 py-2.5 text-left text-[14px] transition-colors hover:bg-hover [&:not(:first-child)]:border-t"
              >
                <span
                  className={cn(
                    "h-2 w-2 rounded-full",
                    toneBg[jobTone(j.status)],
                    j.status === "running" && "beacon",
                  )}
                />
                {j.stage && <span className="text-ink-3">{j.stage}</span>}
                {j.stage && <span className="text-ink-3/50">/</span>}
                <span className="text-ink">{j.name}</span>
                <span className={cn("ml-auto text-[13px] capitalize", toneClass[jobTone(j.status)])}>{j.status}</span>
              </button>
            ))}
          </div>
        </Section>
      )}

      <Section
        title="Conversation"
        count={d.threads.length}
        right={
          d.threads.length > 0 && (
            <div className="flex rounded-full bg-hover p-[3px]">
              {(["open", "all"] as const).map((f) => (
                <button
                  key={f}
                  onClick={() => setFilter(f)}
                  className={cn(
                    "h-6 rounded-full px-3 text-[12.5px] font-medium transition-colors",
                    filter === f ? "bg-raised text-ink shadow-[0_0_0_1px_var(--line)]" : "text-ink-3 hover:text-ink-2",
                  )}
                >
                  {f === "open" ? `Open ${open_}` : `All ${d.threads.length}`}
                </button>
              ))}
            </div>
          )
        }
      >
        <div className="space-y-3">
          {d.threads.length === 0 && <div className="text-[14px] text-ink-3">No comments yet.</div>}
          {d.threads.length > 0 && shown.length === 0 && (
            <div className="text-[14px] text-ink-3">Every thread is resolved.</div>
          )}
          {shown.map((t, i) => (
            <ThreadCard key={i} t={t} />
          ))}
        </div>
      </Section>

      {d.truncated && (
        <div className="mt-6 text-[14px] text-ink-2">
          Only the first 500 files and threads are shown. Open it on the forge for the rest.
        </div>
      )}

      <Section
        title="Files"
        count={d.files.length}
        right={
          <span className="num text-[12.5px]">
            <span className="text-ok">+{d.files.reduce((n, f) => n + f.added, 0)}</span>{" "}
            <span className="text-bad">−{d.files.reduce((n, f) => n + f.removed, 0)}</span>
          </span>
        }
      >
        <div className="overflow-hidden rounded-[14px] border border-line bg-raised">
          {d.files.map((f) => (
            <FileDiff key={f.path} f={f} />
          ))}
        </div>
      </Section>
    </>
  );
}

const BOTS = /bot|coderabbit|renovate|dependabot|sonar|codecov/i;

function ThreadCard({ t }: { t: Thread }) {
  const resolved = t.resolvable && t.resolved;
  const [expanded, setExpanded] = useState(!resolved);
  return (
    <article
      className={cn(
        "overflow-hidden rounded-[14px] border bg-raised",
        t.resolvable && !t.resolved ? "border-line-strong" : "border-line",
      )}
    >
      <button
        onClick={() => setExpanded(!expanded)}
        className="flex w-full items-center gap-2.5 px-4 py-2.5 text-left transition-colors hover:bg-hover"
      >
        <ChevronRight size={13} className={cn("shrink-0 text-ink-3 transition-transform", expanded && "rotate-90")} />
        {t.path ? (
          <>
            <FileCode2 size={14} strokeWidth={1.75} className="shrink-0 text-ink-3" />
            <span className="selectable min-w-0 truncate font-mono text-[13px] text-ink-2">
              {t.path}
              {t.line ? <span className="text-ink-3">:{t.line}</span> : ""}
            </span>
          </>
        ) : (
          <>
            <MessageSquare size={14} strokeWidth={1.75} className="shrink-0 text-ink-3" />
            <span className="text-[13.5px] text-ink-2">General</span>
          </>
        )}
        <span className="ml-auto flex shrink-0 items-center gap-3">
          {!expanded && t.comments[0] && (
            <span className="text-[13px] text-ink-3">
              {t.comments[0].author}
              {t.comments.length > 1 && ` +${t.comments.length - 1}`}
            </span>
          )}
          {t.resolvable && (
            <span
              className={cn(
                "flex items-center gap-1.5 rounded-full px-2 py-px text-[12.5px] font-medium",
                t.resolved ? "text-ok" : "bg-signal-soft text-signal",
              )}
            >
              <span className={cn("h-[5px] w-[5px] rounded-full", t.resolved ? "bg-ok" : "lamp-warn bg-signal")} />
              {t.resolved ? "Resolved" : "Open"}
            </span>
          )}
        </span>
      </button>
      {expanded && (
        <div className="border-t border-line">
          {t.comments.map((c, j) => (
            <CommentView key={j} c={c} first={j === 0} />
          ))}
        </div>
      )}
    </article>
  );
}

function Avatar({ name }: { name: string }) {
  const bot = BOTS.test(name);
  const letters = name
    .replace(/[^A-Za-z0-9 _-]/g, "")
    .split(/[\s_-]+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((w) => w[0]!.toUpperCase())
    .join("");
  return (
    <span
      className={cn(
        "grid h-7 w-7 shrink-0 place-items-center rounded-full font-mono text-[12px] font-medium",
        bot ? "border border-dashed border-line-strong text-ink-3" : "bg-select text-ink",
      )}
    >
      {letters || "?"}
    </span>
  );
}

/** Forge user names for bots can be long ids (group_123_bot_ab12…): show a short one. */
function displayName(a: string) {
  if (/^group_\d+_bot_/.test(a) || /^project_\d+_bot_/.test(a)) return "bot";
  return a.replace(/\[bot\]$/, "");
}

function CommentView({ c, first }: { c: Comment; first: boolean }) {
  const name = displayName(c.author);
  const bot = BOTS.test(c.author);
  return (
    <div className={cn("flex gap-3 px-4 py-3.5", !first && "border-t border-dashed border-line")}>
      <Avatar name={name} />
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2 text-[13.5px]">
          <span className="font-medium text-ink">{name}</span>
          {bot && (
            <span className="rounded-full border border-line px-1.5 text-[12px] leading-[17px] text-ink-3">bot</span>
          )}
          <span className="num text-[12.5px] text-ink-3">{ago(c.created_at)} ago</span>
        </div>
        <Collapsible max={bot ? 260 : 420} className="mt-1.5">
          <Markdown>{c.body}</Markdown>
        </Collapsible>
      </div>
    </div>
  );
}

/** Long bodies (a bot's 5,000-character walkthrough) start folded, with "Show more". */
function Collapsible({
  max,
  children,
  className,
  on = "raised",
}: {
  max: number;
  children: React.ReactNode;
  className?: string;
  /** The surface it sits on, so the fade matches. */
  on?: "raised" | "canvas";
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [tall, setTall] = useState(false);
  const [open, setOpen] = useState(false);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const check = () => setTall(el.scrollHeight > max + 40);
    check();
    const ro = new ResizeObserver(check);
    ro.observe(el);
    return () => ro.disconnect();
  }, [max]);
  return (
    <div className={className}>
      <div
        ref={ref}
        className={cn("relative", tall && !open && "overflow-hidden")}
        style={tall && !open ? { maxHeight: max } : undefined}
      >
        {children}
        {tall && !open && (
          <div className={cn("pointer-events-none absolute inset-x-0 bottom-0 h-20 bg-gradient-to-t to-transparent", on === "raised" ? "from-raised" : "from-canvas")} />
        )}
      </div>
      {tall && (
        <button onClick={() => setOpen(!open)} className="mt-2 text-[13px] font-medium text-ink-2 hover:text-ink">
          {open ? "Show less" : "Show more"}
        </button>
      )}
    </div>
  );
}

const HUNK = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/;

/** Each diff line with its old and new line numbers, as the forge shows them. */
function numbered(diff: string) {
  let a = 0;
  let b = 0;
  return diff.split("\n").map((l) => {
    const h = HUNK.exec(l);
    if (h) {
      a = Number(h[1]);
      b = Number(h[2]);
      return { l, kind: "hunk" as const, a: "", b: "" };
    }
    if (l.startsWith("+")) return { l, kind: "add" as const, a: "", b: String(b++) };
    if (l.startsWith("-")) return { l, kind: "del" as const, a: String(a++), b: "" };
    if (l.startsWith("\\")) return { l, kind: "meta" as const, a: "", b: "" };
    return { l, kind: "ctx" as const, a: String(a++), b: String(b++) };
  });
}

export function FileDiff({ f }: { f: FileChange }) {
  const [open, setOpen] = useState(false);
  const total = f.added + f.removed;
  // Five squares, like the forge's diffstat: how big the change is, then how much of it is new.
  const bar = total ? Math.min(5, Math.max(1, Math.ceil(Math.log10(total + 1) * 2))) : 0;
  const adds = total ? Math.round((f.added / total) * bar) : 0;
  return (
    <div className="border-line [&:not(:first-child)]:border-t">
      <button
        onClick={() => setOpen(!open)}
        className="flex w-full items-center gap-3 px-4 py-2.5 text-left transition-colors hover:bg-hover"
      >
        <ChevronRight size={13} className={cn("shrink-0 text-ink-3 transition-transform", open && "rotate-90")} />
        <span
          className={cn(
            "w-[64px] shrink-0 text-[12.5px]",
            f.status === "added" ? "text-ok" : f.status === "removed" || f.status === "deleted" ? "text-bad" : "text-ink-3",
          )}
        >
          {f.status}
        </span>
        <span className="selectable min-w-0 flex-1 truncate font-mono text-[13px] text-ink">
          {f.old_path ? <span className="text-ink-3">{f.old_path} → </span> : null}
          {f.path}
        </span>
        <span className="num shrink-0 text-[12.5px]">
          <span className="text-ok">+{f.added}</span> <span className="text-bad">−{f.removed}</span>
        </span>
        <span className="flex shrink-0 gap-[2px]">
          {Array.from({ length: 5 }, (_, i) => (
            <span
              key={i}
              className={cn("h-2 w-2 rounded-[2px]", i < adds ? "bg-ok" : i < bar ? "bg-bad" : "bg-line")}
            />
          ))}
        </span>
      </button>
      {open && (
        <div className="selectable max-h-[560px] overflow-auto border-t border-line bg-sunken py-1.5 font-mono text-[12.5px] leading-[1.65]">
          <table className="w-full border-collapse">
            <tbody>
              {numbered(f.diff).map((x, i) => (
                <tr
                  key={i}
                  className={cn(
                    x.kind === "add" && "bg-[var(--diff-add)]",
                    x.kind === "del" && "bg-[var(--diff-del)]",
                  )}
                >
                  <td className="w-12 select-none pr-2 text-right align-top text-ink-3/70">{x.a}</td>
                  <td className="w-12 select-none pr-3 text-right align-top text-ink-3/70">{x.b}</td>
                  <td
                    className={cn(
                      "whitespace-pre pr-4",
                      x.kind === "hunk" && "py-0.5 text-scan",
                      (x.kind === "add" || x.kind === "del") && "text-ink",
                      x.kind === "ctx" && "text-ink-2",
                      x.kind === "meta" && "text-ink-3",
                    )}
                  >
                    {x.l || " "}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {f.truncated && <div className="px-4 py-1 text-ink-3">Cut here. Open it in the browser for the rest.</div>}
        </div>
      )}
    </div>
  );
}
