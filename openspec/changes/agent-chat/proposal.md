# Proposal: one chat for every agent

## Why

In the desktop app an agent is a terminal: the harness's own TUI (opencode, Claude Code,
Codex) attached through tmux. Each looks and behaves differently, fleet cannot show what the
agent did as a readable conversation, and it cannot answer a permission prompt or a question
(it only detects them). The user wants one native chat for every agent, the same whatever
harness runs underneath, with the harness's own TUI still one click away.

## What Changes

- **One conversation model** in fleet-core (`agents::chat`): items (your messages, the
  agent's text, reasoning, tool calls with input and output, plans, todos, permission
  prompts, questions) updated by id, a status, and the capabilities the harness offers.
- **One small interface per harness** (`ChatAdapter`): load the conversation, watch it, send,
  interrupt, answer a permission, answer a question. Adding a harness means implementing it.
  - opencode: its HTTP API and event stream, the same server its TUI uses.
  - Claude Code: its TUI keeps running; the conversation is read from its session log;
    permission prompts and questions are held by fleet's hook so the chat can answer them,
    and released to the TUI when the user opens the harness; send and interrupt are typed
    into the TUI.
  - Codex: its app-server, with its TUI attached to the same server (`codex --remote`).
- **Server routes:** `GET /v1/addresses/{addr}/chat`, `GET …/chat/events` (SSE),
  `POST …/interrupt`, `POST …/permissions/{id}`, `POST …/questions/{id}`, `POST …/release`.
- **Desktop:** an agent's view becomes a chat (transcript with tool steps, plan, permission
  and question cards; a composer with stop), with a Chat | Harness toggle showing the real
  TUI.
- The TUI client is unchanged: it opens the harness.

## Capabilities

- Added: `agent-chat`.
- Modified: `desktop` (agent view).

## Impact

`crates/fleet-core/src/agents/chat/*`, the three adapters, `cmd/agent_hook.rs` (blocking
Claude hooks), `server/ops.rs` and a chat hub in the server, the desktop `TaskDetail` Agents
tab and new chat components. Research and alternatives: `research.md` (ACP considered and
kept for later: its adapters run a private copy of the harness, so the real TUI could not be
shown beside the chat).
