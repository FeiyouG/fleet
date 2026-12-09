// The window's copy of the server's lists. A `changed` event names the lists that moved; only
// those are fetched, each with the ETag of the copy we hold (304 = nothing to download). Only
// the newest copy of each list is kept.
import { useSyncExternalStore } from "react";
import { shell } from "./shell";
import { LIST_NAMES, type ListName, type Lists } from "./types";

export type LinkState = "connecting" | "attached" | "reconnecting" | "error";

interface State {
  lists: Lists;
  link: LinkState;
  error: string | null;
  loaded: boolean;
}

const empty: Lists = {
  meta: { taken_at: null, reviews_fetched_at: null, warnings: [] },
  agents: [],
  panes: [],
  worktrees: [],
  reviews: [],
  machines: [],
  tasks: [],
  workspaces: [],
  terminals: [],
  projects: [],
};

let state: State = { lists: empty, link: "connecting", error: null, loaded: false };
const etags = new Map<ListName, string>();
const subscribers = new Set<() => void>();

function set(patch: Partial<State>) {
  state = { ...state, ...patch };
  subscribers.forEach((f) => f());
}

let inflight: Promise<void> | null = null;
let retry: ReturnType<typeof setTimeout> | null = null;

export const RETRY_MS = 2000;

function scheduleRetry() {
  if (retry) return;
  retry = setTimeout(() => {
    retry = null;
    void pull([]);
  }, RETRY_MS);
}
const pending = new Set<ListName>();

/** Fetch `names` (and anything never fetched). Calls arriving while a fetch runs are merged. */
export async function pull(names: ListName[] = LIST_NAMES): Promise<void> {
  names.forEach((n) => pending.add(n));
  LIST_NAMES.filter((n) => !etags.has(n)).forEach((n) => pending.add(n));
  if (inflight) return inflight;
  inflight = (async () => {
    while (pending.size) {
      const batch = [...pending];
      pending.clear();
      let got;
      try {
        got = await Promise.all(
          batch.map(async (n) => [n, await shell.fetchList(n, etags.get(n))] as const),
        );
      } catch (e) {
        // `changed` only names lists that move: a lost batch would stay stale. Put it back
        // and try again shortly (an unchanged list then costs a 304).
        batch.forEach((n) => pending.add(n));
        scheduleRetry();
        throw e;
      }
      const lists = { ...state.lists };
      for (const [n, r] of got) {
        if (r.status === 304) continue;
        etags.set(n, r.etag);
        const v = JSON.parse(r.body);
        (lists as Record<string, unknown>)[n] = n === "meta" ? v : v.items;
      }
      set({ lists, loaded: true, error: null });
    }
  })()
    .catch((e) => set({ error: String(e) }))
    .finally(() => {
      inflight = null;
    });
  return inflight;
}

let started = false;

/** Connect once, then follow the server's events for the life of the window. */
export async function start(): Promise<void> {
  if (started) return;
  started = true;
  await shell.onChanged((names) => void pull(names));
  await shell.onLink((s) => {
    if (s === "attached") set({ link: "attached" });
    else if (s === "reconnecting") set({ link: "reconnecting" });
    else if (s.startsWith("mismatch:"))
      set({ link: "error", error: `The fleet server runs another version (${s.slice(9)}).` });
  });
  await connect();
}

export async function connect(restart = false): Promise<void> {
  try {
    set({ link: "connecting", error: null });
    const info = restart ? await shell.restartServer() : await shell.connect();
    set({ link: "attached", error: info.config_error });
    await pull();
  } catch (e) {
    set({ link: "error", error: String(e) });
  }
}

export function useFleet(): State {
  return useSyncExternalStore(
    (f) => {
      subscribers.add(f);
      return () => subscribers.delete(f);
    },
    () => state,
  );
}

/** For tests and the dev preview: put lists in without a server. */
export function seed(lists: Partial<Lists>) {
  set({ lists: { ...empty, ...lists }, loaded: true, link: "attached" });
}
