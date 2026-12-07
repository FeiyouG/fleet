// The TUI's popups as dialogs: Start, Close (shows the plan first), gc, Rename, confirm.
import { useEffect, useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { actions } from "@/api/actions";
import type { ClosePreview } from "@/api/types";
import { useApp } from "@/state";
import { Button, Kbd } from "./ui/button";
import { Dialog, DialogFoot, Field, inputClass } from "./ui/dialog";

export function Dialogs() {
  const { dialog, open } = useApp();
  const close = () => open(null);
  if (!dialog) return null;
  switch (dialog.kind) {
    case "start":
      return <StartDialog repo={dialog.repo} onClose={close} />;
    case "close":
      return <CloseDialog target={dialog.target} name={dialog.name} onClose={close} />;
    case "gc":
      return <GcDialog onClose={close} />;
    case "rename":
      return <RenameDialog old={dialog.old} onClose={close} />;
    case "confirm":
      return (
        <Dialog open onOpenChange={(v) => !v && close()} title={dialog.title} description={dialog.body}>
          <DialogFoot>
            <Button variant="ghost" onClick={close}>Cancel</Button>
            <Button
              variant="danger"
              autoFocus
              onClick={() => {
                close();
                void dialog.run();
              }}
            >
              Confirm
            </Button>
          </DialogFoot>
        </Dialog>
      );
  }
}

function StartDialog({ repo: initial, onClose }: { repo?: string; onClose: () => void }) {
  const app = useApp();
  const cfg = app.config;
  const startTasks = (cfg?.tasks ?? []).filter((t) => t.on !== "review");
  const [repo, setRepo] = useState(initial ?? cfg?.projects[0]?.name ?? "");
  const [task, setTask] = useState(startTasks[0]?.name ?? "start");
  const [agent, setAgent] = useState(cfg?.default_agent ?? "");
  const [mode, setMode] = useState("");
  const [model, setModel] = useState("");
  const [machine, setMachine] = useState(cfg?.default_machine ?? "");
  const [name, setName] = useState("");
  const [prompt, setPrompt] = useState("");
  const [modes, setModes] = useState<string[]>([]);
  const [models, setModels] = useState<string[]>([]);
  useEffect(() => {
    if (!repo || !agent) return;
    actions
      .choices(repo, agent)
      .then((c) => {
        setModes(c.agents.map((a) => a.name));
        setModels(c.models);
      })
      .catch(() => {
        setModes([]);
        setModels([]);
      });
  }, [repo, agent]);
  const submit = async () => {
    onClose();
    await app.run(`start in ${repo}`, async () => {
      const s = await actions.start({
        repo,
        prompt,
        name: name || undefined,
        task,
        agent: agent || undefined,
        mode: mode || undefined,
        model: model || undefined,
        machine: machine || undefined,
      });
      return `started ${s.slug}`;
    });
  };
  return (
    <Dialog open onOpenChange={(v) => !v && onClose()} title="New task" description="A fresh worktree and branch, and an agent working on your prompt.">
      <textarea
        autoFocus
        className={`${inputClass} min-h-[148px] resize-none text-[15px] leading-[1.55]`}
        value={prompt}
        onChange={(e) => setPrompt(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && e.metaKey) void submit();
        }}
        placeholder="What should the agent do?"
      />
      <div className="mt-4 grid grid-cols-4 gap-2.5">
        <Field label="Project">
          <Choice value={repo} onChange={setRepo} options={(cfg?.projects ?? []).map((p) => [p.name, p.name])} />
        </Field>
        <Field label="Task">
          <Choice value={task} onChange={setTask} options={startTasks.map((t) => [t.name, t.label])} />
        </Field>
        <Field label="Agent">
          <Choice value={agent} onChange={setAgent} options={(cfg?.agents ?? []).map((a) => [a, a])} />
        </Field>
        <Field label="Machine">
          <Choice value={machine} onChange={setMachine} options={(cfg?.machines ?? []).map((m) => [m, m])} />
        </Field>
      </div>
      <details className="group mt-4">
        <summary className="flex list-none items-center gap-1.5 text-[13.5px] font-medium text-ink-2 hover:text-ink [&::-webkit-details-marker]:hidden">
          <ChevronRight size={13} className="transition-transform group-open:rotate-90" />
          Name, mode and model
        </summary>
        <div className="mt-3 grid grid-cols-3 gap-2.5">
          <Field label="Name">
            <input className={inputClass} value={name} onChange={(e) => setName(e.target.value)} placeholder="the agent picks one" />
          </Field>
          <Field label="Mode">
            <Choice
              value={mode}
              onChange={setMode}
              options={[["", `default${cfg?.default_mode ? ` (${cfg.default_mode})` : ""}`], ...modes.map((m) => [m, m] as [string, string])]}
            />
          </Field>
          <Field label="Model">
            <input
              className={inputClass}
              list="models"
              value={model}
              placeholder="default"
              onChange={(e) => setModel(e.target.value)}
            />
            <datalist id="models">
              {models.map((m) => <option key={m} value={m} />)}
            </datalist>
          </Field>
        </div>
      </details>
      <DialogFoot hint="The agent plans first and waits for your review.">
        <Button variant="ghost" onClick={onClose}>Cancel</Button>
        <Button variant="default" size="md" disabled={!repo || !prompt.trim()} onClick={submit}>
          Launch <Kbd className="border-on-primary/25 text-on-primary/70">⌘↵</Kbd>
        </Button>
      </DialogFoot>
    </Dialog>
  );
}

function CloseDialog({ target, name, onClose }: { target: string; name: string; onClose: () => void }) {
  const app = useApp();
  const [force, setForce] = useState(false);
  const [plan, setPlan] = useState<ClosePreview | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    setPlan(null);
    actions.closePlan(target, force).then(setPlan, (e) => setErr(String(e)));
  }, [target, force]);
  return (
    <Dialog open onOpenChange={(v) => !v && onClose()} title={`Close ${name}`} description="Everything below happens in one go. Each step says how to undo it.">
      {err && <div className="text-[14px] text-bad">{err}</div>}
      {!plan && !err && <div className="beacon text-[14px] text-ink-3">Checking the branch is safe to delete…</div>}
      {plan && (
        <div className="space-y-3 text-[14px]">
          <div className="text-ink">{plan.title}</div>
          <ol className="overflow-hidden rounded-[10px] border border-line">
            {plan.steps.map(([d, u], i) => (
              <li key={i} className="flex gap-3 border-line px-3.5 py-2.5 [&:not(:first-child)]:border-t">
                <span className="num w-5 text-[13px] text-ink-3">{String(i + 1).padStart(2, "0")}</span>
                <span className="selectable flex-1 text-ink">{d}</span>
                <span className="text-[13px] text-ink-3">{u}</span>
              </li>
            ))}
          </ol>
          {plan.notes.map((n, i) => (
            <div key={i} className="text-[13.5px] text-ink-2">
              {n}
            </div>
          ))}
          {plan.blockers.length > 0 && (
            <div className="rounded-[10px] border border-bad/40 px-3.5 py-3 text-bad">
              <div className="font-medium">{force ? "These will be lost:" : "Refused: this would be lost"}</div>
              {plan.blockers.map((b, i) => (
                <div key={i} className="selectable mt-1 font-mono text-[12.5px]">
                  {b}
                </div>
              ))}
              <label className="mt-2 flex items-center gap-2 text-[13.5px] text-ink">
                <input type="checkbox" checked={force} onChange={(e) => setForce(e.target.checked)} /> Close anyway
                (force)
              </label>
            </div>
          )}
        </div>
      )}
      <DialogFoot>
        <Button variant="ghost" onClick={onClose}>Cancel</Button>
        <Button
          variant="danger"
          disabled={!plan || plan.blocked}
          onClick={() => {
            onClose();
            void app.run(`close ${name}`, () => actions.closeApply(plan!.token));
          }}
        >
          Close task
        </Button>
      </DialogFoot>
    </Dialog>
  );
}

function GcDialog({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const [p, setP] = useState<{ token: number; items: string[]; blocked: [string, string][] } | null>(
    null,
  );
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    actions.gcPlan().then(setP, (e) => setErr(String(e)));
  }, []);
  return (
    <Dialog open onOpenChange={(v) => !v && onClose()} title="Finished work" description="Merged and stale worktrees, closed the way Close does.">
      {err && <div className="text-[14px] text-bad">{err}</div>}
      {!p && !err && <div className="beacon text-[14px] text-ink-3">Looking for finished worktrees…</div>}
      {p && (
        <div className="space-y-1.5 text-[14px]">
          {p.items.length === 0 && <div className="text-ink-3">Nothing to clean. Everything is still in use.</div>}
          {p.items.map((t, i) => (
            <div key={i} className="selectable whitespace-pre-wrap rounded-[8px] border border-line px-3 py-2 font-mono text-[12.5px] text-ink">
              {t}
            </div>
          ))}
          {p.blocked.map(([n, r]) => (
            <div key={n} className="text-[13.5px] text-ink-3">
              blocked: {n} ({r})
            </div>
          ))}
        </div>
      )}
      <DialogFoot>
        <Button variant="ghost" onClick={onClose}>Cancel</Button>
        <Button
          variant="danger"
          disabled={!p || p.items.length === 0}
          onClick={() => {
            onClose();
            void app.run("gc", async () => {
              const failed = await actions.gcApply(p!.token);
              if (failed.length) throw new Error(failed.join("\n"));
              return `cleaned ${p!.items.length}`;
            });
          }}
        >
          Clean {p?.items.length ?? ""}
        </Button>
      </DialogFoot>
    </Dialog>
  );
}

function RenameDialog({ old, onClose }: { old: string; onClose: () => void }) {
  const app = useApp();
  const [v, setV] = useState(old);
  const submit = () => {
    onClose();
    void app.run(`rename ${old}`, async () => `renamed to ${await actions.rename(old, v)}`);
  };
  return (
    <Dialog open onOpenChange={(x) => !x && onClose()} title={old} description="The branch, worktree folder and tmux session follow.">
      <input
        autoFocus
        className={inputClass}
        value={v}
        onChange={(e) => setV(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && submit()}
      />
      <DialogFoot>
        <Button variant="ghost" onClick={onClose}>Cancel</Button>
        <Button variant="default" disabled={!v.trim() || v === old} onClick={submit}>
          Rename
        </Button>
      </DialogFoot>
    </Dialog>
  );
}

/** A select that looks like the app's inputs, with the app's own chevron. */
function Choice({
  value,
  onChange,
  options,
}: {
  value: string;
  onChange: (v: string) => void;
  options: [string, string][];
}) {
  return (
    <span className="relative block">
      <select
        className={`${inputClass} appearance-none truncate pr-8`}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      >
        {options.length === 0 && <option value="">—</option>}
        {options.map(([v, l]) => (
          <option key={v} value={v}>
            {l}
          </option>
        ))}
      </select>
      <ChevronDown size={14} className="pointer-events-none absolute right-2.5 top-1/2 -translate-y-1/2 text-ink-3" />
    </span>
  );
}
