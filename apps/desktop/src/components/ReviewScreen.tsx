// One MR/PR drawn by the app from the forge-neutral detail the server returns
// (GET /v1/reviews/{key}, fetched with the glab/gh login you already have): description,
// CI jobs, threads with their comments, changed files with diffs.
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { ChevronDown, ChevronRight, ExternalLink, MessageSquare } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { shell } from "@/api/shell";
import type { FileChange, ReviewDetail, ReviewRow } from "@/api/types";
import { cn } from "@/lib/cn";
import { ago, ciInfo, jobTone, reviewInfo, toneClass } from "@/lib/status";
import { Button } from "./ui/button";

/** Links in forge markdown open in the browser, never in the app's own window. */
const mdComponents = {
  a: ({ href, children }: { href?: string; children?: React.ReactNode }) => (
    <a
      href={href}
      onClick={(e) => {
        e.preventDefault();
        if (href) void openUrl(href);
      }}
    >
      {children}
    </a>
  ),
};

export function ReviewScreen({ reviewKey, fallback }: { reviewKey: string; fallback: ReviewRow }) {
  const q = useQuery({
    queryKey: ["review", reviewKey],
    queryFn: async () => JSON.parse(await shell.fetchReview(reviewKey)) as ReviewDetail,
  });
  const r = q.data?.review ?? fallback;
  const s = reviewInfo[r.status];
  return (
    <div className="space-y-3 p-4">
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <div className="selectable text-[14px] font-semibold">
            <span className="text-zinc-500">{r.display_id}</span> {r.title}
          </div>
          <div className="mt-0.5 text-[11.5px] text-zinc-500">
            <span className="selectable">
              {r.source_branch} → {r.target_branch}
            </span>{" "}
            · by {r.author} · updated {ago(r.updated_at)} ago
          </div>
        </div>
        <Button variant="ghost" onClick={() => openUrl(r.url)}>
          <ExternalLink size={12} /> Open in browser
        </Button>
      </div>
      <div className="flex flex-wrap gap-1.5 text-[11.5px]">
        <Chip className={toneClass[s.tone]}>{s.label}</Chip>
        {r.status !== "ci_failed" && (
          <Chip className={toneClass[ciInfo[r.ci].tone]}>
            {ciInfo[r.ci].glyph} {ciInfo[r.ci].label}
          </Chip>
        )}
        <Chip>
          {r.approvals.length ? `approved by ${r.approvals.join(", ")}` : "no approvals"}
        </Chip>
        <Chip className={r.threads.unresolved ? "text-amber-400" : ""}>
          <MessageSquare size={11} className="mr-1 inline" />
          {r.threads.unresolved} unresolved / {r.threads.total}
        </Chip>
      </div>

      {q.isLoading && <div className="text-[12px] text-zinc-500">Loading the review…</div>}
      {q.error && (
        <div className="rounded-md border border-red-500/30 bg-red-500/10 p-2 text-[12px] text-red-300">
          {String(q.error)}
        </div>
      )}
      {q.data && <Body d={q.data} />}
    </div>
  );
}

function Chip({ children, className }: { children: React.ReactNode; className?: string }) {
  return (
    <span className={cn("rounded-full border border-zinc-800 bg-zinc-900/70 px-2 py-0.5 text-zinc-300", className)}>
      {children}
    </span>
  );
}

function Block({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section>
      <h3 className="mb-1.5 text-[11px] font-semibold uppercase tracking-wide text-zinc-500">{title}</h3>
      {children}
    </section>
  );
}

function Body({ d }: { d: ReviewDetail }) {
  return (
    <>
      <Block title="Description">
        <div className="markdown selectable rounded-lg border border-zinc-800/80 bg-zinc-900/40 px-3 py-2 text-[12.5px] leading-relaxed">
          {d.description.trim() ? (
            <ReactMarkdown remarkPlugins={[remarkGfm]} components={mdComponents}>
              {d.description}
            </ReactMarkdown>
          ) : (
            <span className="text-zinc-500">No description.</span>
          )}
        </div>
      </Block>
      {d.pipeline.length > 0 && (
        <Block title="Pipeline">
          <div className="flex flex-wrap gap-1.5">
            {d.pipeline.map((j, i) => (
              <button
                key={i}
                onClick={() => j.url && openUrl(j.url)}
                className="no-drag rounded-md border border-zinc-800 bg-zinc-900/60 px-2 py-0.5 text-[11.5px] hover:border-zinc-600"
              >
                <span className={toneClass[jobTone(j.status)]}>●</span> {j.stage ? `${j.stage} / ` : ""}
                {j.name} <span className="text-zinc-500">{j.status}</span>
              </button>
            ))}
          </div>
        </Block>
      )}
      <Block title={`Threads (${d.threads.length})`}>
        <div className="space-y-2">
          {d.threads.length === 0 && <div className="text-[12px] text-zinc-500">No comments.</div>}
          {d.threads.map((t, i) => (
            <div
              key={i}
              className={cn(
                "rounded-lg border bg-zinc-900/40 px-3 py-2",
                t.resolvable && !t.resolved ? "border-amber-500/30" : "border-zinc-800/80",
              )}
            >
              <div className="mb-1 flex items-center gap-2 text-[11px] text-zinc-500">
                {t.path ? (
                  <span className="selectable font-mono">
                    {t.path}
                    {t.line ? `:${t.line}` : ""}
                  </span>
                ) : (
                  <span>General</span>
                )}
                {t.resolvable && (
                  <span className={t.resolved ? "text-emerald-400" : "text-amber-400"}>
                    {t.resolved ? "resolved" : "unresolved"}
                  </span>
                )}
              </div>
              {t.comments.map((c, j) => (
                <div key={j} className="mt-1.5 text-[12.5px]">
                  <span className="font-medium text-zinc-300">{c.author}</span>{" "}
                  <span className="text-[11px] text-zinc-600">{ago(c.created_at)} ago</span>
                  <div className="markdown selectable text-zinc-300">
                    <ReactMarkdown remarkPlugins={[remarkGfm]} components={mdComponents}>
                      {c.body}
                    </ReactMarkdown>
                  </div>
                </div>
              ))}
            </div>
          ))}
        </div>
      </Block>
      {d.truncated && (
        <div className="text-[12px] text-amber-400">
          Only the first 500 files and threads are shown. Open it on the forge for the rest.
        </div>
      )}
      <Block title={`Files (${d.files.length})`}>
        <div className="space-y-1">
          {d.files.map((f) => (
            <FileDiff key={f.path} f={f} />
          ))}
        </div>
      </Block>
    </>
  );
}

function FileDiff({ f }: { f: FileChange }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="rounded-md border border-zinc-800/80">
      <button
        onClick={() => setOpen(!open)}
        className="no-drag flex w-full items-center gap-2 px-2 py-1 text-left text-[12px] hover:bg-zinc-900"
      >
        {open ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
        <span className="w-16 text-[10.5px] uppercase text-zinc-500">{f.status}</span>
        <span className="selectable min-w-0 flex-1 truncate font-mono text-[11.5px]">
          {f.old_path ? `${f.old_path} → ` : ""}
          {f.path}
        </span>
        <span className="text-emerald-400">+{f.added}</span>
        <span className="text-red-400">−{f.removed}</span>
      </button>
      {open && (
        <pre className="selectable max-h-[480px] overflow-auto border-t border-zinc-800/80 bg-[#0a0b0e] py-1 font-mono text-[11.5px] leading-[1.45]">
          {f.diff.split("\n").map((l, i) => (
            <div
              key={i}
              className={cn(
                "px-3",
                l.startsWith("+") && "bg-emerald-500/10 text-emerald-300",
                l.startsWith("-") && "bg-red-500/10 text-red-300",
                l.startsWith("@@") && "text-cyan-400",
              )}
            >
              {l || " "}
            </div>
          ))}
          {f.truncated && <div className="px-3 text-zinc-500">… cut here, open it in the browser for the rest</div>}
        </pre>
      )}
    </div>
  );
}
