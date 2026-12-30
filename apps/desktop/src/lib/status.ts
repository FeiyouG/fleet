// The TUI's state vocabulary: one glyph and one colour per meaning, in every view
// (crates/fleet-core/src/model.rs `Activity::glyph`, README "TUI").
import type { Activity, Ci, Overall, ReviewStatus, StatusFilter } from "@/api/types";

export const activityGlyph: Record<Activity, string> = {
  wait_plan: "◆",
  wait_question: "?",
  wait_permission: "!",
  working: "●",
  idle: "○",
  none: "■",
};

export const activityLabel: Record<Activity, string> = {
  wait_plan: "waiting on plan",
  wait_question: "asked a question",
  wait_permission: "needs permission",
  working: "working",
  idle: "idle",
  none: "stopped",
};

export const activityTone = (a: Activity): Tone =>
  a.startsWith("wait") ? "warn" : a === "working" ? "info" : a === "idle" ? "muted" : "dim";

/** An agent's mode (opencode's agent: `build`, `plan`, or a custom one) as a coloured chip:
 * plan reads violet, build green, anything else neutral. */
export const modeChip = (mode: string): string =>
  mode === "plan"
    ? "text-merged bg-[color-mix(in_srgb,var(--merged)_12%,transparent)] shadow-[0_0_0_1px_color-mix(in_srgb,var(--merged)_35%,transparent)]"
    : mode === "build"
      ? "text-ok bg-[color-mix(in_srgb,var(--ok)_12%,transparent)] shadow-[0_0_0_1px_color-mix(in_srgb,var(--ok)_35%,transparent)]"
      : "text-ink-2 bg-raised shadow-[0_0_0_1px_var(--line)]";

export type Tone = "warn" | "info" | "muted" | "dim" | "bad" | "good" | "merged" | "paused";

// "warn" is the signal colour: it means "this needs you", the one thing the app shouts about.
export const toneClass: Record<Tone, string> = {
  warn: "text-signal",
  info: "text-scan",
  muted: "text-ink-2",
  dim: "text-ink-3",
  bad: "text-bad",
  good: "text-ok",
  merged: "text-merged",
  paused: "text-ink-2",
};

/** The same tones as a background tint, for status lights and chips. */
export const toneBg: Record<Tone, string> = {
  warn: "bg-signal",
  info: "bg-scan",
  muted: "bg-ink-2",
  dim: "bg-ink-3",
  bad: "bg-bad",
  good: "bg-ok",
  merged: "bg-merged",
  paused: "bg-ink-2",
};

export const overallInfo: Record<Overall, { glyph: string; label: string; tone: Tone }> = {
  needs_you: { glyph: "◆", label: "needs you", tone: "warn" },
  failed: { glyph: "✕", label: "failed", tone: "bad" },
  ready: { glyph: "✓", label: "ready", tone: "good" },
  merged: { glyph: "⌁", label: "merged", tone: "merged" },
  working: { glyph: "●", label: "working", tone: "info" },
  idle: { glyph: "○", label: "idle", tone: "muted" },
  dead: { glyph: "■", label: "no agent", tone: "dim" },
};

export const statusInfo: Record<StatusFilter, { glyph: string; label: string; tone: Tone }> = {
  needs_you: { glyph: "◆", label: "Needs you", tone: "warn" },
  working: { glyph: "●", label: "Working", tone: "info" },
  idle: { glyph: "○", label: "Idle", tone: "muted" },
  ready: { glyph: "✓", label: "Ready", tone: "good" },
  failed: { glyph: "✕", label: "Failed", tone: "bad" },
  merged: { glyph: "⌁", label: "Merged", tone: "merged" },
};

export const reviewInfo: Record<ReviewStatus, { label: string; tone: Tone }> = {
  draft: { label: "Draft", tone: "dim" },
  open: { label: "Open", tone: "info" },
  approved: { label: "Approved", tone: "good" },
  mergeable: { label: "Mergeable", tone: "good" },
  conflicts: { label: "Conflicts", tone: "bad" },
  ci_failed: { label: "CI failed", tone: "bad" },
  merged: { label: "Merged", tone: "merged" },
  closed: { label: "Closed", tone: "dim" },
};

export const ciInfo: Record<Ci, { glyph: string; tone: Tone; label: string }> = {
  passed: { glyph: "✓", tone: "good", label: "CI passed" },
  failed: { glyph: "✕", tone: "bad", label: "CI failed" },
  running: { glyph: "●", tone: "info", label: "CI running" },
  none: { glyph: "·", tone: "dim", label: "no CI" },
};

export const jobTone = (s: string): Tone =>
  s === "success"
    ? "good"
    : s === "failed"
      ? "bad"
      : s === "running"
        ? "info"
        : s === "pending" || s === "manual"
          ? "warn"
          : "dim";

/** `4m`, `2h`, `3d`, like the TUI's AGE column. */
export function ago(iso: string | null | undefined, now = Date.now()): string {
  if (!iso) return "—";
  const s = Math.max(0, Math.round((now - Date.parse(iso)) / 1000));
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  return `${Math.floor(s / 86400)}d`;
}

/** A task's rolled-up state (crates/fleet-core/src/model.rs `TaskState`). */
export const taskStateInfo: Record<
  import("@/api/types").TaskState,
  { glyph: string; label: string; tone: Tone }
> = {
  needs_you: { glyph: "◆", label: "Needs you", tone: "warn" },
  failed: { glyph: "✕", label: "Failed", tone: "bad" },
  ready: { glyph: "✓", label: "Ready", tone: "good" },
  merged: { glyph: "⌁", label: "Merged", tone: "merged" },
  working: { glyph: "●", label: "Working", tone: "info" },
  idle: { glyph: "○", label: "Idle", tone: "muted" },
  parked: { glyph: "▫", label: "Parked", tone: "dim" },
  stopped: { glyph: "■", label: "Stopped", tone: "dim" },
};

/** An agent record's state in words: its stop reason, else its activity. */
export function agentStateLabel(a: { stopped: string | null; activity: Activity; paused?: boolean }): string {
  if (a.stopped) return a.stopped;
  if (a.paused) return `paused (${activityLabel[a.activity]})`;
  return activityLabel[a.activity];
}
