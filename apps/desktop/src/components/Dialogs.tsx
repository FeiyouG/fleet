// The TUI's popups as dialogs: the new-task box, add agent, close by address (the plan
// first, the CLI's refusal), the model picker, gc, rename, confirm.
import { useEffect, useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { actions } from "@/api/actions";
import type { AddrClosePreview, ClosePreview } from "@/api/types";
import { useApp } from "@/state";
import { Button, Kbd } from "./ui/button";
import { Dialog, DialogFoot, Field, inputClass } from "./ui/dialog";

export function Dialogs() {
  const { dialog, open } = useApp();
  const close = () => open(null);
  if (!dialog) return null;
  switch (dialog.kind) {
    case "start":
      return <StartDialog repo={dialog.repo} preset={dialog.preset} review={dialog.review} onClose={close} />;
    case "addAgent":
      return <AddAgentDialog task={dialog.task} onClose={close} />;
    case "closeAddr":
      return <CloseAddrDialog address={dialog.address} onClose={close} />;
    case "model":
      return <ModelDialog address={dialog.address} current={dialog.current} onClose={close} />;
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

/** The new-task box (⌘N): the prompt first; preset, project, machine, agent and model are
 *  choices preset to the defaults. Enter starts it and opens its Overview. */
function StartDialog({
  repo: initial,
  preset: initialPreset,
  review: initialReview,
  onClose,
}: {
  repo?: string;
  preset?: string;
  review?: string;
  onClose: () => void;
}) {
  const app = useApp();
  const cfg = app.config;
  const presets = cfg?.tasks ?? [];
  const [repo, setRepo] = useState(initial ?? cfg?.projects[0]?.name ?? "");
  const [preset, setPreset] = useState(initialPreset ?? cfg?.default_preset ?? presets[0]?.name ?? "start");
  const [agent, setAgent] = useState("");
  const [mode, setMode] = useState("");
  const [model, setModel] = useState("");
  const [machine, setMachine] = useState("");
  const [name, setName] = useState("");
  const [context, setContext] = useState("");
  const [prompt, setPrompt] = useState("");
  const [review, setReview] = useState(initialReview ?? "");
  const [modes, setModes] = useState<string[]>([]);
  const [models, setModels] = useState<string[]>([]);
  const onReview = presets.find((t) => t.name === preset)?.on === "review";
  useEffect(() => {
    const a = agent || cfg?.default_agent;
    if (!repo || !a) return;
    actions
      .choices(repo, a)
      .then((c) => {
        setModes(c.agents.map((x) => x.name));
        setModels(c.models);
      })
      .catch(() => {
        setModes([]);
        setModels([]);
      });
  }, [repo, agent, cfg?.default_agent]);
  const ready = !!repo && (onReview ? !!review.trim() : !!prompt.trim());
  const submit = async () => {
    if (!ready) return;
    onClose();
    const c = await app.run(`new task in ${repo}`, async () => {
      const r = await actions.newTask({
        project: repo,
        prompt,
        preset,
        name: name || undefined,
        agent: agent || undefined,
        mode: mode || undefined,
        model: model || undefined,
        machine: machine || undefined,
        context: context || undefined,
        review: onReview ? review.trim() : undefined,
      });
      return r;
    });
    if (c) app.openTask(c.task);
  };
  const dflt = (v: string | undefined) => (v ? `default (${v})` : "default");
  return (
    <Dialog open onOpenChange={(v) => !v && onClose()} title="New task" description="Its own branch and checkout, and an agent on your prompt.">
      {onReview ? (
        <input
          autoFocus
          className={inputClass}
          value={review}
          onChange={(e) => setReview(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && void submit()}
          placeholder="MR / PR number or URL"
        />
      ) : (
        <textarea
          autoFocus
          className={`${inputClass} min-h-[148px] resize-none text-[15px] leading-[1.55]`}
          value={prompt}
          onChange={(e) => setPrompt(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              void submit();
            }
          }}
          placeholder="What should the agent do?"
        />
      )}
      <div className="mt-4 grid grid-cols-4 gap-2.5">
        <Field label="Preset">
          <Choice value={preset} onChange={setPreset} options={presets.map((t) => [t.name, t.label])} />
        </Field>
        <Field label="Project">
          <Choice value={repo} onChange={setRepo} options={(cfg?.projects ?? []).map((p) => [p.name, p.name])} />
        </Field>
        <Field label="Machine">
          <Choice
            value={machine}
            onChange={setMachine}
            options={[["", dflt(cfg?.default_machine)], ...(cfg?.machines ?? []).map((m) => [m, m] as [string, string])]}
          />
        </Field>
        <Field label="Agent">
          <Choice
            value={agent}
            onChange={setAgent}
            options={[["", dflt(cfg?.default_agent)], ...(cfg?.agents ?? []).map((a) => [a, a] as [string, string])]}
          />
        </Field>
      </div>
      <details className="group mt-4">
        <summary className="flex list-none items-center gap-1.5 text-[13.5px] font-medium text-ink-2 hover:text-ink [&::-webkit-details-marker]:hidden">
          <ChevronRight size={13} className="transition-transform group-open:rotate-90" />
          Model, mode, name and context
        </summary>
        <div className="mt-3 grid grid-cols-3 gap-2.5">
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
          <Field label="Mode">
            <Choice
              value={mode}
              onChange={setMode}
              options={[["", dflt(cfg?.default_mode)], ...modes.map((m) => [m, m] as [string, string])]}
            />
          </Field>
          <Field label="Name">
            <input className={inputClass} value={name} onChange={(e) => setName(e.target.value)} placeholder="the agent picks one" />
          </Field>
        </div>
        <div className="mt-2.5">
          <Field label="Context">
            <textarea
              className={`${inputClass} min-h-[64px] resize-y`}
              value={context}
              onChange={(e) => setContext(e.target.value)}
              placeholder="Background every agent of this task gets in its brief"
            />
          </Field>
        </div>
      </details>
      <DialogFoot hint={onReview ? "One review task per MR: starting it again re-reviews." : "↵ launches · ⇧↵ adds a line"}>
        <Button variant="ghost" onClick={onClose}>Cancel</Button>
        <Button variant="default" size="md" disabled={!ready} onClick={submit}>
          Launch <Kbd className="border-on-primary/25 text-on-primary/70">↵</Kbd>
        </Button>
      </DialogFoot>
    </Dialog>
  );
}

/** Add an agent (⇧⌘A): a new workspace of the task, on its machine unless you pick another. */
function AddAgentDialog({ task, onClose }: { task: string; onClose: () => void }) {
  const app = useApp();
  const cfg = app.config;
  const [agent, setAgent] = useState("");
  const [model, setModel] = useState("");
  const [machine, setMachine] = useState("");
  const [name, setName] = useState("");
  const [prompt, setPrompt] = useState("");
  const submit = async () => {
    onClose();
    const addr = await app.run(`add agent to ${task}`, () =>
      actions.agentAdd({
        task,
        agent: agent || undefined,
        model: model || undefined,
        machine: machine || undefined,
        name: name || undefined,
        prompt: prompt || undefined,
      }),
    );
    if (addr) app.openTask(task, "agents");
  };
  return (
    <Dialog open onOpenChange={(v) => !v && onClose()} title={`Add an agent to ${task}`} description="Its own checkout of the task branch, with the task's brief.">
      <div className="grid grid-cols-2 gap-2.5">
        <Field label="Agent">
          <Choice
            value={agent}
            onChange={setAgent}
            options={[["", `default (${cfg?.default_agent ?? "?"})`], ...(cfg?.agents ?? []).map((a) => [a, a] as [string, string])]}
          />
        </Field>
        <Field label="Machine">
          <Choice
            value={machine}
            onChange={setMachine}
            options={[["", "the task's machine"], ...(cfg?.machines ?? []).map((m) => [m, m] as [string, string])]}
          />
        </Field>
        <Field label="Model">
          <input className={inputClass} value={model} onChange={(e) => setModel(e.target.value)} placeholder="default" />
        </Field>
        <Field label="Name">
          <input className={inputClass} value={name} onChange={(e) => setName(e.target.value)} placeholder="the agent's name" />
        </Field>
      </div>
      <div className="mt-2.5">
        <Field label="First message">
          <textarea
            className={`${inputClass} min-h-[80px] resize-y`}
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
            placeholder="Default: the task's prompt (e.g. “review what the builder pushed”)"
          />
        </Field>
      </div>
      <DialogFoot>
        <Button variant="ghost" onClick={onClose}>Cancel</Button>
        <Button variant="default" size="md" onClick={submit} autoFocus>
          Add agent
        </Button>
      </DialogFoot>
    </Dialog>
  );
}

/** `fleet close <address>`: the same plan and refusal as the CLI; force when blocked. */
function CloseAddrDialog({ address, onClose }: { address: string; onClose: () => void }) {
  const app = useApp();
  const [force, setForce] = useState(false);
  const [plan, setPlan] = useState<AddrClosePreview | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    setPlan(null);
    setErr(null);
    actions.taskClosePlan(address, force).then(setPlan, (e) => setErr(String(e)));
  }, [address, force]);
  return (
    <Dialog open onOpenChange={(v) => !v && onClose()} title={`Close ${address}`} description="Removes what is listed. The branch on the forge is never touched.">
      {err && <div className="selectable whitespace-pre-wrap text-[14px] text-bad">{err}</div>}
      {!plan && !err && <div className="beacon text-[14px] text-ink-3">Checking nothing would be lost…</div>}
      {plan && (
        <div className="space-y-3 text-[14px]">
          <pre className="selectable max-h-[360px] overflow-auto whitespace-pre-wrap rounded-[10px] border border-line bg-sunken px-3.5 py-3 font-mono text-[12.5px] leading-[1.6] text-ink">
            {plan.lines
              .filter((l) => !l.startsWith("refused"))
              .map((l, i) => (
                <div key={i} className={l.trimStart().startsWith("✗") ? "text-bad" : undefined}>
                  {l}
                </div>
              ))}
          </pre>
          {plan.blockers.length > 0 && (
            <div className="rounded-[10px] border border-bad/40 px-3.5 py-3 text-bad">
              <div className="font-medium">{force ? "These will be lost:" : "Refused: this would be lost"}</div>
              <label className="mt-2 flex items-center gap-2 text-[13.5px] text-ink">
                <input type="checkbox" checked={force} onChange={(e) => setForce(e.target.checked)} /> Close anyway (force)
              </label>
            </div>
          )}
          {plan.parks && <div className="text-[13.5px] text-ink-2">The task stays open with no workspace (parked).</div>}
        </div>
      )}
      <DialogFoot>
        <Button variant="ghost" onClick={onClose}>Cancel</Button>
        <Button
          variant="danger"
          disabled={!plan || plan.blocked}
          onClick={() => {
            onClose();
            void app.run(`close ${address}`, () => actions.taskCloseApply(plan!.token));
          }}
        >
          Close
        </Button>
      </DialogFoot>
    </Dialog>
  );
}

/** ⌘M: the harness's models; the agent resumes its conversation on the one picked. */
function ModelDialog({ address, current, onClose }: { address: string; current: string | null; onClose: () => void }) {
  const app = useApp();
  const [models, setModels] = useState<string[] | null>(null);
  const [v, setV] = useState(current ?? "");
  useEffect(() => {
    actions.taskModels(address).then(setModels, () => setModels([]));
  }, [address]);
  const submit = () => {
    if (!v.trim() || v === current) return onClose();
    onClose();
    void app.run(`model of ${address}`, () => actions.taskModel(address, v.trim()));
  };
  return (
    <Dialog open onOpenChange={(x) => !x && onClose()} title={`Model of ${address}`} description="It continues the same conversation on the new model.">
      <input
        autoFocus
        className={inputClass}
        list="task-models"
        value={v}
        onChange={(e) => setV(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && submit()}
        placeholder={models === null ? "Loading models…" : "provider/model"}
      />
      <datalist id="task-models">
        {(models ?? []).map((m) => <option key={m} value={m} />)}
      </datalist>
      <DialogFoot>
        <Button variant="ghost" onClick={onClose}>Cancel</Button>
        <Button variant="default" disabled={!v.trim() || v === current} onClick={submit}>
          Switch model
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
    void app.run(`rename ${old}`, async () => `renamed to ${await actions.rename(old, v)}`).then(
      (r) => r && app.openTask(v),
    );
  };
  return (
    <Dialog open onOpenChange={(x) => !x && onClose()} title={old} description="Every workspace's folder and host session follow; the branch too, until it is pushed.">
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
