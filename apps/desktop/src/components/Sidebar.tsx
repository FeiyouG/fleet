// The left list: the current view's rows in sections (project, status, machine or none), with
// the organise controls on top. Same rules and settings as the TUI (views.json).
import { useMemo } from "react";
import { ChevronDown, ChevronRight, Cloud, GitPullRequest, Laptop, Pin, Search } from "lucide-react";
import { Kbd } from "./ui/button";
import { useFleet } from "@/api/server";
import { index, type Index } from "@/api/store";
import type { Group, Sort, StatusFilter } from "@/api/types";
import { cn } from "@/lib/cn";
import { arrange, GROUPS, matches, organise, SORTS, STATUS_ORDER, type Section } from "@/lib/organise";
import {
  sameSel,
  agentRows,
  machinesByProvider,
  reviewRows,
  taskRows,
  words,
  type ReviewRowData,
  type Sel,
  type TaskRow,
} from "@/lib/rows";
import {
  activityGlyph,
  activityTone,
  ago,
  ciInfo,
  reviewInfo,
  statusInfo,
  taskStateInfo,
  toneClass,
} from "@/lib/status";
import { useApp } from "@/state";

export { sameSel };

/** The rows of the current view in display order (for the list and for arrow keys). */
export function useSections() {
  const { lists } = useFleet();
  const { view, prefs, views, config, query } = useApp();
  return useMemo(() => {
    const ix = index(lists);
    // Config order; repos seen in the lists but not (yet) in the config the app read follow.
    const names = [...(config?.projects ?? []).map((p) => p.name)];
    for (const w of lists.worktrees) if (!names.includes(w.repo)) names.push(w.repo);
    for (const t of lists.tasks ?? []) if (t.project && !names.includes(t.project)) names.push(t.project);
    const known = config?.projects ?? [];
    const withReviews = new Set(
      known.length ? known.filter((p) => p.reviews).map((p) => p.name) : names,
    );
    const projects = arrange(names, views.projects)
      .filter((n) => view !== "reviews" || withReviews.has(n))
      .map((name) => ({ name, pinned: views.projects.pinned.includes(name) }));
    if (view === "machines") return { ix, sections: [] as Section<TaskRow | ReviewRowData>[] };
    const rows =
      view === "agents"
        ? agentRows(lists, ix)
        : view === "tasks"
          ? taskRows(lists, ix)
          : reviewRows(lists, ix, config?.projects ?? []);
    const filtered = (rows as ReturnType<typeof agentRows | typeof reviewRows>).filter((r) => {
      const d = r.data as TaskRow & ReviewRowData;
      const hay =
        "review" in d && d.review && "worktree_keys" in d.review
          ? words(d.review.title, d.review.display_id, d.review.author, d.review.source_branch, r.project)
          : words(
              r.name,
              d.task?.title,
              d.task?.branch,
              d.task?.old_names.join(" "),
              d.task?.review?.display_id,
              d.agent?.title,
              d.agent?.adapter,
              d.agent?.plan_title,
              d.workspaces.map((w) => w.address).join(" "),
              r.project,
              r.machine,
            );
      return matches(hay, query);
    });
    const sections = organise<TaskRow | ReviewRowData>(
      filtered as never,
      prefs,
      projects,
      ix.local,
    );
    return { ix, sections };
  }, [lists, view, prefs, views.projects, config, query]);
}

export function Sidebar() {
  const app = useApp();
  const { loaded } = useFleet();
  const { ix, sections } = useSections();
  const empty = loaded && app.view !== "machines" && sections.every((s) => s.rows.length === 0);
  return (
    <div className="flex h-full flex-col bg-panel">
      {app.view !== "machines" && <Controls />}
      <div className="flex-1 overflow-y-auto px-2 pb-6">
        {!loaded && <div className="label px-3 py-4">Connecting…</div>}
        {app.view === "machines" ? (
          <MachineList />
        ) : (
          sections.map((s) => <SectionBlock key={s.label ?? "all"} s={s} ix={ix} />)
        )}
        {empty && (
          <div className="px-3 py-6 text-[14px] text-ink-3">
            Nothing here{app.query ? " for this filter" : ""}.
          </div>
        )}
      </div>
    </div>
  );
}

/** A TUI glyph in a fixed box, so every row's title lines up. */
export function Glyph({ glyph, tone, className }: { glyph: string; tone: keyof typeof toneClass; className?: string }) {
  return (
    <span
      className={cn(
        "inline-flex h-[18px] w-[18px] shrink-0 items-center justify-center font-mono text-[13px] leading-none",
        toneClass[tone],
        glyph === "●" && tone === "info" && "beacon [text-shadow:0_0_10px_var(--scan-glow)]",
        tone === "warn" && "[text-shadow:0_0_10px_var(--signal-glow)]",
        className,
      )}
    >
      {glyph}
    </span>
  );
}

function Select<T extends string>({
  value,
  options,
  onChange,
  label,
}: {
  value: T;
  options: T[];
  onChange: (v: T) => void;
  label: string;
}) {
  return (
    <label className="group relative flex items-center gap-1.5 rounded-[6px] px-1.5 py-1 hover:bg-hover">
      <span className="label">{label}</span>
      <span className="text-[13px] font-medium capitalize text-ink">{value}</span>
      <ChevronDown size={12} className="text-ink-3" />
      <select
        value={value}
        onChange={(e) => onChange(e.target.value as T)}
        className="absolute inset-0 opacity-0"
        aria-label={label}
      >
        {options.map((o) => (
          <option key={o} value={o}>
            {o}
          </option>
        ))}
      </select>
    </label>
  );
}

function Controls() {
  const { prefs, updatePrefs, query, setQuery } = useApp();
  return (
    <div className="space-y-2 px-3 pb-1 pt-3">
      <div className="flex h-9 items-center gap-2 rounded-[10px] border border-line bg-sunken px-3 transition-[border-color,box-shadow] focus-within:border-focus focus-within:shadow-[0_0_0_3px_color-mix(in_srgb,var(--focus)_22%,transparent)]">
        <Search size={14} strokeWidth={1.75} className="text-ink-3" />
        <input
          id="sidebar-filter"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Filter"
          className="h-full flex-1 bg-transparent text-[14px] outline-none placeholder:text-ink-3"
        />
        <Kbd>/</Kbd>
      </div>
      <div className="-mx-1.5 flex items-center gap-1">
        <Select<Group>
          label="Group"
          value={prefs.group}
          options={GROUPS}
          onChange={(g) => updatePrefs((p) => ({ ...p, group: g }))}
        />
        <Select<Sort>
          label="Sort"
          value={prefs.sort}
          options={SORTS}
          onChange={(s) => updatePrefs((p) => ({ ...p, sort: s }))}
        />
        <span className="flex-1" />
        <StatusSelect />
      </div>
    </div>
  );
}

/** "Show": every status, or only one (the TUI's `Space v s`). */
function StatusSelect() {
  const { prefs, updatePrefs } = useApp();
  const cur = prefs.status ? statusInfo[prefs.status] : null;
  return (
    <label className="group relative flex items-center gap-1.5 rounded-[6px] px-1.5 py-1 hover:bg-hover">
      <span className="label">Show</span>
      {cur && <span className={cn("font-mono text-[12px]", toneClass[cur.tone])}>{cur.glyph}</span>}
      <span className="text-[13px] font-medium text-ink">{cur ? cur.label : "All"}</span>
      <ChevronDown size={12} className="text-ink-3" />
      <select
        value={prefs.status ?? ""}
        onChange={(e) => updatePrefs((p) => ({ ...p, status: (e.target.value || null) as StatusFilter | null }))}
        className="absolute inset-0 opacity-0"
        aria-label="Show"
      >
        <option value="">All</option>
        {STATUS_ORDER.map((s) => (
          <option key={s} value={s}>
            {statusInfo[s].label}
          </option>
        ))}
      </select>
    </label>
  );
}

function SectionBlock({ s, ix }: { s: Section<TaskRow | ReviewRowData>; ix: Index }) {
  const { prefs, updatePrefs, updateProjects, view } = useApp();
  const folded = s.label !== null && prefs.collapsed.includes(s.label);
  const toggle = () =>
    s.label &&
    updatePrefs((p) => ({
      ...p,
      collapsed: folded ? p.collapsed.filter((c) => c !== s.label) : [...p.collapsed, s.label!],
    }));
  const needs = s.rows.filter((r) => r.status === "needs_you").length;
  return (
    <section className="mt-2 first:mt-0">
      {s.label !== null && (
        <div className="group sticky top-0 z-[1] flex items-center gap-1 bg-panel px-1.5 pb-1 pt-2">
          <button onClick={toggle} className="flex flex-1 items-center gap-1.5 text-left">
            <ChevronRight
              size={12}
              className={cn("text-ink-3 transition-transform", !folded && "rotate-90")}
            />
            <span
              className={cn(
                "inline-block text-[12.5px] font-semibold text-ink-3",
                s.kind === "project" && "text-ink-2",
              )}
            >
              {s.title}
            </span>
            <span className="num text-[12px] text-ink-3">{s.rows.length}</span>
            {needs > 0 && <span className="num text-[12px] text-signal">◆{needs}</span>}
          </button>
          {s.kind === "project" && (
            <button
              title={s.pinned ? "Unpin project" : "Pin project to the top"}
              onClick={() =>
                updateProjects((p) =>
                  p.pinned.includes(s.label!)
                    ? { ...p, pinned: p.pinned.filter((x) => x !== s.label) }
                    : { ...p, pinned: [...p.pinned, s.label!] },
                )
              }
              className={cn(
                "rounded p-1",
                s.pinned ? "text-ink" : "text-ink-3 opacity-0 hover:text-ink group-hover:opacity-100",
              )}
            >
              <Pin size={12} />
            </button>
          )}
        </div>
      )}
      {!folded && (
        <div className="space-y-px">
          {s.rows.map((r) =>
            view === "reviews" ? (
              <ReviewLine key={r.key} d={r.data as ReviewRowData} />
            ) : view === "tasks" ? (
              <TaskLine key={r.key} d={r.data as TaskRow} ix={ix} sort={prefs.sort} created={r.created} />
            ) : (
              <AgentLine key={r.key} d={r.data as TaskRow} />
            ),
          )}
        </div>
      )}
    </section>
  );
}

function RowShell({ sel, children }: { sel: Sel; children: React.ReactNode }) {
  const app = useApp();
  const on = sameSel(app.sel, sel);
  return (
    <button
      data-selected={on}
      onClick={() => app.select(sel)}
      className={cn(
        "relative flex w-full items-start gap-2.5 rounded-[10px] px-2.5 py-2 text-left transition-colors",
        on ? "bg-select" : "hover:bg-hover",
      )}
    >
      {children}
    </button>
  );
}

function Age({ v }: { v: string }) {
  return v === "—" ? null : <span className="num shrink-0 pt-px text-[12px] text-ink-3">{v}</span>;
}

/** A task: its state, name, title, review, number of agents and age; parked and untracked
 *  tasks are marked. */
function TaskLine({ d, ix, sort, created }: { d: TaskRow; ix: Index; sort: Sort; created: number }) {
  const t = d.task!;
  const st = taskStateInfo[t.state];
  const agents = d.workspaces.filter((w) => w.agent).length;
  const sandbox = d.workspaces.find((w) => w.remote)?.machine_name;
  const age = sort === "created" && created ? ago(new Date(created).toISOString()) : ago(t.last_activity ?? t.created_at);
  return (
    <RowShell sel={d.sel}>
      <Glyph glyph={st.glyph} tone={st.tone} className="mt-px" />
      <span className="min-w-0 flex-1">
        <span className="flex min-w-0 items-center gap-1.5 text-[14.5px] font-medium leading-[20px] text-ink">
          <span className="truncate">{t.name}</span>
          {t.state === "parked" && <span className="shrink-0 text-[12px] font-normal text-ink-3">parked</span>}
          {t.untracked && <span className="shrink-0 text-[12px] font-normal text-ink-3">untracked</span>}
        </span>
        <span className="mt-0.5 flex min-w-0 items-center gap-1.5 text-[13px] leading-[18px] text-ink-2">
          <span className="truncate">{t.title ?? t.prompt ?? t.branch ?? "no title yet"}</span>
        </span>
        <span className="mt-1 flex items-center gap-2 text-[12px] text-ink-3">
          {d.review && (
            <span className="num flex items-center gap-1">
              {d.review.display_id}
              {d.review.ci !== "none" && (
                <span className={toneClass[ciInfo[d.review.ci].tone]}>{ciInfo[d.review.ci].glyph}</span>
              )}
            </span>
          )}
          <span className="num">{agents === 1 ? "1 agent" : `${agents} agents`}</span>
          {sandbox && (
            <span className="num flex items-center gap-1" title={`on ${sandbox ?? ix.local}`}>
              <Cloud size={12} strokeWidth={1.75} /> {sandbox}
            </span>
          )}
        </span>
      </span>
      <Age v={age} />
    </RowShell>
  );
}

/** An agent: its address, state, title and machine. */
function AgentLine({ d }: { d: TaskRow }) {
  const a = d.agent!;
  const stopped = d.ws?.agent?.stopped;
  return (
    <RowShell sel={d.sel}>
      <Glyph glyph={activityGlyph[a.activity]} tone={activityTone(a.activity)} className="mt-px" />
      <span className="min-w-0 flex-1">
        <span className="block truncate font-mono text-[14px] font-medium leading-[20px] text-ink">
          {a.address ?? a.cwd.split("/").pop()}
        </span>
        <span className="mt-0.5 flex min-w-0 items-center gap-1.5 text-[13px] leading-[18px] text-ink-2">
          <span className="truncate">{a.plan_title ?? a.title ?? stopped ?? "no title"}</span>
        </span>
        <span className="mt-1 flex items-center gap-2 text-[12px] text-ink-3">
          <span>{a.adapter}</span>
          {a.model && <span className="truncate">{a.model.split("/").pop()}</span>}
          {a.machine && (
            <span className="num flex items-center gap-1">
              <Cloud size={12} strokeWidth={1.75} /> {a.machine}
            </span>
          )}
        </span>
      </span>
      <Age v={ago(a.last_activity)} />
    </RowShell>
  );
}

function ReviewLine({ d }: { d: ReviewRowData }) {
  const r = d.review;
  const s = reviewInfo[r.status];
  return (
    <RowShell sel={d.sel}>
      <GitPullRequest size={15} strokeWidth={1.75} className={cn("mt-0.5 shrink-0", toneClass[s.tone])} />
      <span className="min-w-0 flex-1">
        <span className="block truncate text-[14.5px] font-medium leading-[20px] text-ink">{r.title}</span>
        <span className="mt-0.5 flex min-w-0 items-center gap-1.5 text-[13px] leading-[18px] text-ink-2">
          <span className="num text-ink-3">{r.display_id}</span>
          <span className="truncate">{r.author}</span>
          <span className={cn("shrink-0", toneClass[s.tone])}>· {s.label}</span>
          {d.worktrees.length > 0 && <span className="shrink-0 text-ink-3">· local</span>}
        </span>
      </span>
      {r.ci !== "none" && (
        <span className={cn("num pt-px text-[13px]", toneClass[ciInfo[r.ci].tone])}>{ciInfo[r.ci].glyph}</span>
      )}
      <Age v={ago(r.updated_at)} />
    </RowShell>
  );
}

function MachineList() {
  const { lists } = useFleet();
  return (
    <>
      {machinesByProvider(lists).map(([provider, ms]) => (
        <section key={provider} className="mt-3">
          <div className="flex items-center gap-1.5 px-1.5 py-1.5">
            <span className="text-[12.5px] font-semibold capitalize text-ink-2">{provider}</span>
            <span className="num text-[12px] text-ink-3">{ms.length}</span>
          </div>
          <div className="space-y-px">
            {ms.map((m) => {
              const up = m.state.state === "running" || provider === "local";
              return (
                <RowShell key={m.key} sel={{ kind: "machine", key: m.key }}>
                  <span className="mt-0.5 shrink-0 text-ink-2">
                    {provider === "local" ? (
                      <Laptop size={15} strokeWidth={1.75} />
                    ) : (
                      <Cloud size={15} strokeWidth={1.75} />
                    )}
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-[14.5px] font-medium leading-[20px]">{m.name}</span>
                    <span className="mt-0.5 flex items-center gap-1.5 text-[13px] text-ink-2">
                      <span className={cn("h-1.5 w-1.5 rounded-full", up ? "bg-ok" : "bg-ink-3")} />
                      {m.state.state}
                      {m.size ? ` · ${m.size.vcpus} vCPU · ${Math.round(m.size.mem_mib / 1024)} GB` : ""}
                      {m.tasks.length ? ` · ${m.tasks.length} tasks` : ""}
                    </span>
                  </span>
                  {m.cost_usd != null && <span className="num pt-px text-[12px] text-ink-3">${m.cost_usd.toFixed(2)}</span>}
                </RowShell>
              );
            })}
          </div>
        </section>
      ))}
    </>
  );
}
