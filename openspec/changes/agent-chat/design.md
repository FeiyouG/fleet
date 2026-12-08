# Design: one chat for every agent

## Decisions

### D1. The harness keeps running; the chat is a view and a remote control

Every agent still runs its own TUI in tmux, exactly as today. The chat reads the same live
session and acts on it. So the TUI client, `fleet attach`, and the desktop's Harness view
always show the real thing, and nothing switches modes. (ACP was considered: each ACP adapter
starts a private copy of the harness, so the chat and the real TUI could not be the same live
session. See `research.md`.)

### D2. Conversation model

```text
Conversation { address, harness, session_id, status: idle|working|waiting|stopped,
               capabilities: {send, interrupt, permissions, questions, live_text},
               items: [ChatItem] }
ChatItem { id, at, kind }
kind = user {text}
     | assistant {text}
     | reasoning {text}
     | tool {name, title, status: pending|running|done|error, input, output}
     | permission {request, title, detail, options[{id,label}], state: open|answered|elsewhere}
     | question {request, questions[{header, question, options[{label, description}],
                 multiple}], state}
     | todo {items[{text, status}]}
     | notice {text}
ChatUpdate = upsert {item} | remove {id} | status {status} | reset {conversation}
```

Items are keyed by a stable id and replaced whole on change, so every harness, whether it
streams deltas or is polled, produces the same updates.

### D3. ChatAdapter

```rust
trait ChatAdapter {
    fn capabilities(&self, run: &AgentRow) -> Capabilities;
    async fn load(&self, run: &AgentRow) -> Result<Conversation>;
    async fn watch(&self, run: &AgentRow, tx: mpsc::Sender<ChatUpdate>) -> Result<()>;
    async fn send(&self, run: &AgentRow, text: &str) -> Result<()>;
    async fn interrupt(&self, run: &AgentRow) -> Result<()>;
    async fn answer_permission(&self, run: &AgentRow, request: &str, option: &str) -> Result<()>;
    async fn answer_question(&self, run: &AgentRow, request: &str, answers: Vec<Vec<String>>)
        -> Result<()>;
}
```

`watch` runs until the run ends; a default implementation polls `load` and diffs items.

| | opencode 1.18 | Claude Code | Codex |
|---|---|---|---|
| load | `GET /session/:id/message`, `GET /permission`, `GET /question` | session log JSONL + pending hook requests | `thread/read` (app-server) |
| watch | `GET /event` (SSE: `message.part.updated`, `message.part.delta`, `permission.*`, `question.*`, `session.status`, `todo.updated`) | poll the log and the request files | app-server notifications |
| send | plugin control `/send` (else `POST /session/:id/prompt_async`) | typed into the TUI | `turn/start` / `turn/steer` |
| interrupt | `POST /session/:id/abort` | `Escape` typed into the TUI | `turn/interrupt` |
| permission | `POST /permission/:id/reply` once/always/reject | blocking hook answered by fleet | JSON-RPC response to the approval request |
| question | `POST /question/:id/reply` | `PreToolUse` hook for `AskUserQuestion` answered with `updatedInput.answers` | response to `item/tool/requestUserInput` |

Agents on cloud machines: the harness's port and files are on the machine; their chat is
not served yet (capabilities all off, the Harness view works).

### D4. Claude prompts: held for the chat, released to the TUI

`fleet agent-hook claude` handles `PermissionRequest` and `PreToolUse`
(`AskUserQuestion|ExitPlanMode`) synchronously: it records the request in
`<data>/agents/requests/<pid>/<id>.json` and waits for `<id>.answer`. The server writes the
answer when the chat answers. It stops waiting and prints nothing (Claude then shows its own
dialog) when `<pid>/release` exists, which the server writes when the user opens the
Harness view or attaches, or after `defaults.chat_hold_secs` (300 shipped). So a prompt is
answerable in exactly one place at a time.

### D5. Server

A chat hub per address, started by the first subscriber and stopped 30 s after the last:
it holds the conversation, runs the adapter's `watch`, and fans out updates as SSE
(`event: chat`, data = ChatUpdate, a `reset` first). `GET …/chat` answers the current
conversation without subscribing.

### D6. Desktop

The Agents tab shows, per agent, a **Chat | Harness** toggle (Chat by default):
- transcript: your messages right-aligned; the agent's text as Markdown; consecutive tool
  calls folded into "N steps" (expand for each call's input and output); todos as a list
  card; permission cards with the harness's options; question cards with options and
  "Other…"; an "answered in the harness" line when answered elsewhere;
- composer: Enter sends, Shift+Enter newline, Stop while working;
- Harness: the existing terminal view; opening it releases held Claude prompts.

## Risks

- opencode's event names are from its 1.18.35 OpenAPI document; 2.x renames routes, so the
  adapter refuses a version it does not know.
- Claude's session log format is internal; parsing is lenient (unknown records skipped).
- Codex's app-server is experimental; the adapter generates nothing at runtime and treats
  unknown notifications as no-ops.
