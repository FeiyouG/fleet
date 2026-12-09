// An agent's conversation, the same whatever harness runs it (spec: agent-chat). The server
// streams ChatUpdates for an address (crates/fleet-core/src/server/chat.rs); this keeps the
// window's copy and offers the chat's actions.
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { addrPath, api } from "./actions";
import type { ChatItem, ChatUpdate, Conversation } from "./generated";
import { inTauri } from "./shell";

export type { ChatItem, ChatUpdate, Conversation };

/** Apply one update to a conversation (items by id; a new item goes last). */
export function apply(c: Conversation | null, u: ChatUpdate): Conversation | null {
  switch (u.type) {
    case "reset":
      return u.conversation;
    case "status":
      return c && { ...c, status: u.status };
    case "remove":
      return c && { ...c, items: c.items.filter((i) => i.id !== u.id) };
    case "append": {
      // Streamed text: a message's or reasoning's text, a tool's output.
      if (!c) return c;
      const items = c.items.map((x) => {
        if (x.id !== u.id) return x;
        if (x.kind === "tool") return { ...x, output: x.output + u.text };
        if (x.kind === "user" || x.kind === "assistant" || x.kind === "reasoning")
          return { ...x, text: x.text + u.text };
        return x;
      });
      return { ...c, items };
    }
    case "upsert": {
      if (!c) return c;
      const i = c.items.findIndex((x) => x.id === u.item.id);
      const items = i < 0 ? [...c.items, u.item] : c.items.map((x, j) => (j === i ? u.item : x));
      return { ...c, items };
    }
  }
}

let nextId = 0;

/** Subscribe to `address`'s chat; returns the unsubscribe. */
async function subscribe(
  address: string,
  on: (u: ChatUpdate) => void,
  onError: (e: string) => void,
): Promise<() => void> {
  if (inTauri()) {
    const id = `chat-${++nextId}`;
    const un = await listen<{ id: string; update?: ChatUpdate; error?: string }>("fleet://chat", (e) => {
      if (e.payload.id !== id) return;
      if (e.payload.update) on(e.payload.update);
      if (e.payload.error) onError(e.payload.error);
    });
    await invoke("chat_subscribe", { address, id });
    return () => {
      un();
      void invoke("chat_unsubscribe", { id });
    };
  }
  const es = new EventSource(`/v1/addresses/${addrPath(address)}/chat/events`);
  es.addEventListener("chat", (e) => on(JSON.parse((e as MessageEvent).data)));
  es.onerror = () => onError("chat stream interrupted; reconnecting");
  return () => es.close();
}

/** The live conversation of `address` (`null` until the first update). */
export function useChat(address: string | null): { chat: Conversation | null; error: string | null } {
  const [chat, setChat] = useState<Conversation | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setChat(null);
    setError(null);
    if (!address) return;
    let un: (() => void) | null = null;
    let gone = false;
    void subscribe(
      address,
      (u) => {
        setError(null);
        setChat((c) => apply(c, u));
      },
      setError,
    ).then((f) => (gone ? f() : (un = f)));
    return () => {
      gone = true;
      un?.();
    };
  }, [address]);
  return { chat, error };
}

const at = (address: string, rest: string) => `/v1/addresses/${addrPath(address)}/${rest}`;

export const chatActions = {
  interrupt: (address: string) => api<void>("POST", at(address, "interrupt")),
  answerPermission: (address: string, request: string, option: string) =>
    api<void>("POST", at(address, `permissions/${encodeURIComponent(request)}`), { option }),
  answerQuestion: (address: string, request: string, answers: string[][]) =>
    api<void>("POST", at(address, `questions/${encodeURIComponent(request)}`), { answers }),
  /** The user is about to look at the harness: prompts held for the chat go to its TUI. */
  release: (address: string) => api<void>("POST", at(address, "release")),
};
