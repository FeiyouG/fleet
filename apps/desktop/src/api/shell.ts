// The bridge to the app shell (src-tauri). Everything that leaves the window goes through
// here, so a browser build only has to swap this file (HTTP to the server instead).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { ListName } from "./types";

export interface ConnectInfo {
  url: string;
  server_version: string;
  app_version: string;
  started: boolean;
  config_path: string | null;
  config_error: string | null;
}

export interface ListBody {
  status: number;
  etag: string;
  body: string;
}

/** A server answer: its status and body text (a problem document when it failed). */
export interface Answer {
  status: number;
  body: string;
}

export function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

const tauri = {
  connect: () => invoke<ConnectInfo>("connect"),
  restartServer: () => invoke<ConnectInfo>("server_restart"),
  fetchList: (name: ListName, etag?: string) =>
    invoke<ListBody>("fetch_list", { name, etag: etag ?? null }),
  fetchReview: (key: string) => invoke<string>("fetch_review", { key }),
  refresh: (reviews = false, machines = false) => invoke<void>("refresh", { reviews, machines }),
  request: (method: string, path: string, body?: unknown, idempotencyKey?: string) =>
    invoke<Answer>("request", { method, path, body: body ?? null, idempotencyKey: idempotencyKey ?? null }),
  onChanged: (f: (names: ListName[]) => void): Promise<UnlistenFn> =>
    listen<ListName[]>("fleet://changed", (e) => f(e.payload)),
  onLink: (f: (state: string) => void): Promise<UnlistenFn> =>
    listen<string>("fleet://link", (e) => f(e.payload)),
};

// In a plain browser (`pnpm dev`, read-only preview): the same reads over HTTP. The dev server
// proxies /v1 to the fleet server and adds the token (vite.config.ts), so nothing here holds it.
const browser: typeof tauri = {
  connect: async () => {
    const h = await (await fetch("/v1/health")).json();
    return {
      url: h.url,
      server_version: h.version,
      app_version: h.version,
      started: false,
      config_path: h.config_path,
      config_error: h.config_error,
    };
  },
  restartServer: () => browser.connect(),
  fetchList: async (name, etag) => {
    const r = await fetch(`/v1/${name}`, { headers: etag ? { "If-None-Match": etag } : {} });
    if (r.status !== 200 && r.status !== 304) throw new Error(`GET /v1/${name}: ${r.status}`);
    return { status: r.status, etag: r.headers.get("etag") ?? "", body: r.status === 304 ? "" : await r.text() };
  },
  fetchReview: async (key) => {
    const r = await fetch(`/v1/reviews/${encodeURIComponent(key).replace(/%3A/g, ":").replace(/%21/g, "!")}`);
    const body = await r.text();
    if (!r.ok) throw new Error(JSON.parse(body).error ?? body);
    return body;
  },
  refresh: async (reviews = false, machines = false) => {
    await fetch("/v1/refresh", { method: "POST", body: JSON.stringify({ reviews, machines }) });
  },
  request: async (method, path, body, idempotencyKey) => {
    const headers: Record<string, string> = {};
    if (body !== undefined) headers["content-type"] = "application/json";
    if (idempotencyKey) headers["idempotency-key"] = idempotencyKey;
    const r = await fetch(path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
    return { status: r.status, body: await r.text() };
  },
  onChanged: async (f) => {
    const es = new EventSource("/v1/events");
    es.addEventListener("changed", (e) => f(JSON.parse((e as MessageEvent).data).resources));
    return () => es.close();
  },
  onLink: async () => () => {},
};

export const shell = inTauri() ? tauri : browser;
