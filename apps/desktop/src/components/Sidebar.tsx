// The left list: the current view's rows in sections (project, status, machine or none), with
// the organise controls on top. Same rules and settings as the TUI (views.json).
import { useMemo } from "react";
import { ChevronDown, ChevronRight, Cloud, GitPullRequest, Laptop, Pin, Search } from "lucide-react";
import { useFleet } from "@/api/server";
import { index, type Index } from "@/api/store";
import type { Group, Sort, StatusFilter } from "@/api/types";
import { cn } from "@/lib/cn";
import { arrange, GROUPS, matches, organise, SORTS, STATUS_ORDER, type Section } from "@/lib/organise";
import {
  agentRows,
  machinesByProvider,
  reviewRows,
  worktreeRows,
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
  overallInfo,
  reviewInfo,
  statusInfo,
  toneClass,
} from "@/lib/status";
import { useApp } from "@/state";

export function sameSel(a: Sel | null, b: Sel): boolean {
  if (!a || a.kind !== b.kind) return false;
  if (a.kind === "task" && b.kind === "task")
    return a.worktree ? a.worktree === b.worktree : a.agent === b.agent;
  return "key" in a && "key" in b && a.key === b.key;
}

/** The rows of the current view in display order (for the list and for arrow keys). */
export function useSections() {
  const { lists } = useFleet();
  const { view, prefs, views, config, query } = useApp();
  return useMemo(() => {
    const ix = index(lists);
    // Config order; repos seen in the lists but not (yet) in the config the app read follow.
    const names = [...(config?.projects ?? []).map((p) => p.name)];
    for (const w of lists.worktrees) if (!names.includes(w.repo)) names.push(w.repo);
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
        : view === "worktrees"
          ? worktreeRows(lists, ix)
          : reviewRows(lists, ix, config?.projects ?? []);
    const filtered = (rows as ReturnType<typeof agentRows | typeof reviewRows>).filter((r) => {
      const d = r.data as TaskRow & ReviewRowData;
      const hay =
        "review" in d && d.review && "worktree_keys" in d.review
          ? words(d.review.title, d.review.display_id, d.review.author, d.review.source_branch, r.project)
          : words(
              r.name,
              d.worktree?.branch,
              d.agent?.title,
              d.agent?.adapter,
              d.agent?.plan_title,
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
  return (
    <div className="flex h-full flex-col bg-[#0e1014]">
      {app.view !== "machines" && <Controls />}
      <div className="flex-1 overflow-y-auto px-1.5 pb-4">
        {!loaded && <div className="p-4 text-zinc-500">Loading…</div>}
        {app.view === "machines" ? (
          <MachineList />
        ) : (
          sections.map((s) => <SectionBlock key={s.label ?? "all"} s={s} ix={ix} />)
        )}
        {loaded && app.view !== "machines" && sections.every((s) => s.rows.length === 0) && (
          <div className="p-4 text-[12px] text-zinc-500">Nothing here{app.query ? " for this filter" : ""}.</div>
        )}
      </div>
    </div>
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
    <label className="flex items-center gap-1 text-[11px] text-zinc-500">
      {label}
      <select
        value={value}
        onChange={(e) => onChange(e.target.value as T)}
        className="no-drag rounded border border-zinc-800 bg-zinc-900 px-1 py-0.5 text-[11px] text-zinc-200 outline-none"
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
    <div className="space-y-2 border-b border-zinc-800/80 px-3 py-2.5">
      <div className="flex items-center gap-1.5 rounded-md border border-zinc-800 bg-zinc-900/70 px-2">
        <Search size={12} className="text-zinc-500" />
        <input
          id="sidebar-filter"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Filter  (/)"
          className="h-7 flex-1 bg-transparent text-[12px] outline-none placeholder:text-zinc-600"
        />
      </div>
      <div className="flex items-center justify-between gap-2">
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
      </div>
      <div className="flex flex-wrap gap-1">
        {STATUS_ORDER.map((s: StatusFilter) => {
          const on = prefs.status === s;
          const i = statusInfo[s];
          return (
            <button
              key={s}
              onClick={() => updatePrefs((p) => ({ ...p, status: on ? null : s }))}
              className={cn(
                "no-drag rounded-full border px-2 py-px text-[11px]",
                on
                  ? "border-cyan-600 bg-cyan-500/10 text-cyan-200"
                  : "border-zinc-800 text-zinc-500 hover:text-zinc-300",
              )}
            >
              <span className={toneClass[i.tone]}>{i.glyph}</span> {i.label}
            </button>
          );
        })}
      </div>
    </div>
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
    <div className="mt-2">
      {s.label !== null && (
        <div className="group flex items-center gap-1 px-1.5 py-1 text-[11px] font-semibold uppercase tracking-wide text-zinc-500">
          <button onClick={toggle} className="no-drag flex flex-1 items-center gap-1 text-left">
            {folded ? <ChevronRight size={12} /> : <ChevronDown size={12} />}
            <span className={s.kind === "project" ? "text-zinc-300" : ""}>{s.label}</span>
            <span className="font-normal text-zinc-600">{s.rows.length}</span>
            {needs > 0 && <span className="font-normal text-amber-400">◆{needs}</span>}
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
                "no-drag rounded p-0.5",
                s.pinned ? "text-amber-300" : "text-zinc-600 opacity-0 group-hover:opacity-100",
              )}
            >
              <Pin size={11} />
            </button>
          )}
        </div>
      )}
      {!folded &&
        s.rows.map((r) =>
          view === "reviews" ? (
            <ReviewLine key={r.key} d={r.data as ReviewRowData} />
          ) : (
            <TaskLine key={r.key} d={r.data as TaskRow} ix={ix} sort={prefs.sort} created={r.created} />
          ),
        )}
    </div>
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
        "no-drag flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left",
        on ? "bg-zinc-800/90 text-zinc-50" : "text-zinc-300 hover:bg-zinc-800/40",
      )}
    >
      {children}
    </button>
  );
}

function TaskLine({ d, ix, sort, created }: { d: TaskRow; ix: Index; sort: Sort; created: number }) {
  const a = d.agent;
  const w = d.worktree;
  const glyph = a ? activityGlyph[a.activity] : w ? overallInfo[w.overall].glyph : "■";
  const tone = a ? activityTone(a.activity) : w ? overallInfo[w.overall].tone : "dim";
  const remote = (a?.machine ?? w?.machine) != null;
  const age =
    sort === "created" && created ? ago(new Date(created).toISOString()) : ago(a?.last_activity ?? w?.last_activity);
  return (
    <RowShell sel={d.sel}>
      <span className={cn("w-3 text-center", toneClass[tone])}>{glyph}</span>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-[12.5px]">{w?.name ?? a?.cwd.split("/").pop()}</span>
        <span className="block truncate text-[11px] text-zinc-500">
          {a?.plan_title ?? a?.title ?? w?.branch ?? (a ? "no title" : "no agent")}
        </span>
      </span>
      {d.review && (
        <span className={cn("text-[10.5px]", toneClass[ciInfo[d.review.ci].tone])}>
          {d.review.display_id}
        </span>
      )}
      {remote && (
        <span title={`on ${a?.machine ?? w?.machine ?? ix.local}`}>
          <Cloud size={11} className="text-sky-400" />
        </span>
      )}
      {age !== "—" && <span className="w-6 text-right text-[10.5px] text-zinc-600">{age}</span>}
    </RowShell>
  );
}

function ReviewLine({ d }: { d: ReviewRowData }) {
  const r = d.review;
  const s = reviewInfo[r.status];
  return (
    <RowShell sel={d.sel}>
      <GitPullRequest size={12} className={toneClass[s.tone]} />
      <span className="min-w-0 flex-1">
        <span className="block truncate text-[12.5px]">{r.title}</span>
        <span className="block truncate text-[11px] text-zinc-500">
          {r.display_id} · {r.author} · <span className={toneClass[s.tone]}>{s.label}</span>
          {d.worktrees.length > 0 && " · local"}
        </span>
      </span>
      <span className={cn("text-[11px]", toneClass[ciInfo[r.ci].tone])}>{ciInfo[r.ci].glyph}</span>
      <span className="w-6 text-right text-[10.5px] text-zinc-600">{ago(r.updated_at)}</span>
    </RowShell>
  );
}

function MachineList() {
  const { lists } = useFleet();
  return (
    <>
      {machinesByProvider(lists).map(([provider, ms]) => (
        <div key={provider} className="mt-2">
          <div className="px-1.5 py-1 text-[11px] font-semibold uppercase tracking-wide text-zinc-400">
            {provider} <span className="font-normal text-zinc-600">{ms.length}</span>
          </div>
          {ms.map((m) => (
            <RowShell key={m.key} sel={{ kind: "machine", key: m.key }}>
              {provider === "local" ? (
                <Laptop size={12} className="text-zinc-400" />
              ) : (
                <Cloud size={12} className="text-sky-400" />
              )}
              <span className="min-w-0 flex-1">
                <span className="block truncate text-[12.5px]">{m.name}</span>
                <span className="block truncate text-[11px] text-zinc-500">
                  {m.state.state}
                  {m.size ? ` · ${m.size.vcpus} vCPU ${Math.round(m.size.mem_mib / 1024)} GB` : ""}
                  {m.tasks.length ? ` · ${m.tasks.length} tasks` : ""}
                </span>
              </span>
              {m.cost_usd != null && (
                <span className="text-[10.5px] text-zinc-500">${m.cost_usd.toFixed(2)}</span>
              )}
            </RowShell>
          ))}
        </div>
      ))}
    </>
  );
}
