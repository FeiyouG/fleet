// macOS banners on transitions into a state that needs you: an agent starts waiting (plan,
// question, permission), or a worktree turns failed or ready. At most one banner per task
// every 5 minutes. Same rules as the TUI (crates/fleet/src/tui/notify.rs).
import type { Lists, Overall } from "@/api/types";

export const COOLDOWN_MS = 5 * 60_000;

export interface Banner {
  key: string;
  title: string;
  body: string;
}

type Seen = Map<string, { overall: Overall; waiting: boolean }>;

export class Notifier {
  private prev: Seen | null = null;
  private last = new Map<string, number>();

  /** The banners to show for this snapshot (none for the first one). */
  observe(l: Lists, now = Date.now()): Banner[] {
    const agents = new Map(l.agents.map((a) => [a.key, a]));
    const next: Seen = new Map();
    const out: Banner[] = [];
    for (const w of l.worktrees) {
      const ags = w.agent_keys.map((k) => agents.get(k)).filter((a) => !!a);
      const waiting = ags.find((a) => a!.activity.startsWith("wait"));
      const before = this.prev?.get(w.key);
      if (before) {
        const newlyWaiting = !!waiting && !before.waiting;
        const flipped = w.overall !== before.overall && (w.overall === "failed" || w.overall === "ready");
        const sent = this.last.get(w.key) ?? -Infinity;
        if ((newlyWaiting || flipped) && now - sent >= COOLDOWN_MS) {
          this.last.set(w.key, now);
          const what = waiting
            ? waiting.activity.replace("wait_", "waiting on ")
            : w.overall;
          out.push({
            key: w.key,
            title: `fleet: ${w.name} · ${what}`,
            body: ags[0]?.plan_title ?? ags[0]?.title ?? "",
          });
        }
      }
      next.set(w.key, { overall: w.overall, waiting: !!waiting });
    }
    this.prev = next;
    return out;
  }
}
