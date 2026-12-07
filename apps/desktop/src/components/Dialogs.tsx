// The TUI's popups as dialogs: Start, Close (shows the plan first), gc, Rename, confirm.
import { useEffect, useState } from "react";
import { actions } from "@/api/actions";
import type { ClosePreview } from "@/api/types";
import { useApp } from "@/state";
import { Button } from "./ui/button";
import { Dialog, Field, inputClass } from "./ui/dialog";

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
          <div className="flex justify-end gap-2">
            <Button onClick={close}>Cancel</Button>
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
          </div>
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
    <Dialog open onOpenChange={(v) => !v && onClose()} title="New task" description="A new worktree and an agent working on your prompt.">
      <div className="grid grid-cols-2 gap-3">
        <Field label="Project">
          <select className={inputClass} value={repo} onChange={(e) => setRepo(e.target.value)}>
            {cfg?.projects.map((p) => <option key={p.name}>{p.name}</option>)}
          </select>
        </Field>
        <Field label="Task">
          <select className={inputClass} value={task} onChange={(e) => setTask(e.target.value)}>
            {startTasks.map((t) => (
              <option key={t.name} value={t.name}>
                {t.label}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Agent">
          <select className={inputClass} value={agent} onChange={(e) => setAgent(e.target.value)}>
            {cfg?.agents.map((a) => <option key={a}>{a}</option>)}
          </select>
        </Field>
        <Field label="Machine">
          <select className={inputClass} value={machine} onChange={(e) => setMachine(e.target.value)}>
            {cfg?.machines.map((m) => <option key={m}>{m}</option>)}
          </select>
        </Field>
        <Field label="Mode">
          <select className={inputClass} value={mode} onChange={(e) => setMode(e.target.value)}>
            <option value="">default ({cfg?.default_mode})</option>
            {modes.map((m) => <option key={m}>{m}</option>)}
          </select>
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
        <div className="col-span-2">
          <Field label="Name (optional: the agent picks one)">
            <input className={inputClass} value={name} onChange={(e) => setName(e.target.value)} placeholder="fix-login-redirect" />
          </Field>
        </div>
        <div className="col-span-2">
          <Field label="Prompt">
            <textarea
              autoFocus
              className={`${inputClass} min-h-[120px] resize-y`}
              value={prompt}
              onChange={(e) => setPrompt(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && e.metaKey) void submit();
              }}
              placeholder="What should the agent do?"
            />
          </Field>
        </div>
      </div>
      <div className="mt-3 flex items-center justify-end gap-2">
        <span className="mr-auto text-[11px] text-zinc-500">⌘Enter starts</span>
        <Button onClick={onClose}>Cancel</Button>
        <Button variant="default" disabled={!repo || !prompt.trim()} onClick={submit}>
          Start
        </Button>
      </div>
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
    <Dialog open onOpenChange={(v) => !v && onClose()} title={`Close ${name}`} description="Everything below happens in one go; each step says how to undo it.">
      {err && <div className="text-[12px] text-red-400">{err}</div>}
      {!plan && !err && <div className="text-[12px] text-zinc-500">Planning (checks the branch is safe to delete)…</div>}
      {plan && (
        <div className="space-y-2 text-[12px]">
          <div className="text-zinc-300">{plan.title}</div>
          <ol className="space-y-0.5">
            {plan.steps.map(([d, u], i) => (
              <li key={i} className="flex gap-2">
                <span className="w-4 text-zinc-600">{i + 1}</span>
                <span className="selectable flex-1">{d}</span>
                <span className="text-zinc-500">{u}</span>
              </li>
            ))}
          </ol>
          {plan.notes.map((n, i) => (
            <div key={i} className="text-zinc-500">
              note: {n}
            </div>
          ))}
          {plan.blockers.length > 0 && (
            <div className="rounded-md border border-red-500/30 bg-red-500/10 p-2 text-red-300">
              <div className="font-medium">{force ? "These will be lost:" : "Refused: this would be lost"}</div>
              {plan.blockers.map((b, i) => (
                <div key={i} className="selectable font-mono text-[11px]">
                  {b}
                </div>
              ))}
              <label className="mt-1 flex items-center gap-1.5 text-[11.5px]">
                <input type="checkbox" checked={force} onChange={(e) => setForce(e.target.checked)} /> Close anyway
                (force)
              </label>
            </div>
          )}
        </div>
      )}
      <div className="mt-3 flex justify-end gap-2">
        <Button onClick={onClose}>Cancel</Button>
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
      </div>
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
    <Dialog open onOpenChange={(v) => !v && onClose()} title="Clean up finished work (gc)" description="Merged and stale worktrees, closed the way Close does.">
      {err && <div className="text-[12px] text-red-400">{err}</div>}
      {!p && !err && <div className="text-[12px] text-zinc-500">Looking for finished worktrees…</div>}
      {p && (
        <div className="space-y-1 text-[12px]">
          {p.items.length === 0 && <div className="text-zinc-500">Nothing to clean.</div>}
          {p.items.map((t, i) => (
            <div key={i} className="selectable whitespace-pre-wrap font-mono text-[11.5px]">
              {t}
            </div>
          ))}
          {p.blocked.map(([n, r]) => (
            <div key={n} className="text-zinc-500">
              blocked: {n} ({r})
            </div>
          ))}
        </div>
      )}
      <div className="mt-3 flex justify-end gap-2">
        <Button onClick={onClose}>Cancel</Button>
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
      </div>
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
    <Dialog open onOpenChange={(x) => !x && onClose()} title={`Rename ${old}`} description="The branch, worktree folder and tmux session follow.">
      <input
        autoFocus
        className={inputClass}
        value={v}
        onChange={(e) => setV(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && submit()}
      />
      <div className="mt-3 flex justify-end gap-2">
        <Button onClick={onClose}>Cancel</Button>
        <Button variant="default" disabled={!v.trim() || v === old} onClick={submit}>
          Rename
        </Button>
      </div>
    </Dialog>
  );
}
