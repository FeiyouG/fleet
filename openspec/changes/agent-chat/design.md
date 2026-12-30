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
ChatUpdate = upsert {item} | append {id, text} | remove {id} | status {status} | reset {conversation}
(`append` carries one streamed delta, so a long reply costs its length, not its length squared)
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

Agents on cloud machines: the harness's port and files are on the machine.
- **opencode** listens on the machine's loopback. The server reaches it through the
  provider's private link to the port (`MachineAdapter::port_url`, the same link the Plan tab
  uses for a cloud plan): `AgentRow::api` carries the link's base and token, and the opencode
  client sends the token as a bearer token, follows no redirects (a refused token redirects
  to a sign-in page) and allows 60 s per request (a long conversation is megabytes through
  the link). Making a link rotates its token, so the server keeps one per (machine, port),
  makes it under a per-(machine, port) lock (requests opening the chat at once wait for the
  first and reuse its link), and drops it when a request through it fails, unless a newer
  one replaced it meanwhile. `release` (sent when the Harness view opens) does nothing for a
  cloud run: nothing is held there, and reaching it would wake the machine. The published
  state has no session id, so the chat takes the newest session without a parent whose
  `directory` is the agent's folder (`GET /session` lists every session of the repo, other
  checkouts on the same machine included), and the watch looks again after 30 s without events and ends when it changed, so the hub
  follows `/new`. Checked live against an InstaBox agent (a 112-item, 5 MB conversation).
- **Claude Code and Codex**: their files and sockets are on the machine; their chat is not
  served there yet (the Harness view works).

### D4. Claude prompts: held for the chat, released to the TUI

`fleet agent-hook claude` handles `PermissionRequest` and `PreToolUse`
(`AskUserQuestion|ExitPlanMode`) synchronously: it records the request in
`<data>/agents/requests/<pid>/<id>.json` and waits for `<id>.answer`. The server writes the
answer when the chat answers.

A blocking hook stops Claude's dialog from showing, so the hook must know where the user
is; a timeout alone only shortens a wait that should not happen. It holds a prompt only
while (a) a chat is open for the agent: the chat hub touches `<pid>/watching` every 2 s while
it has subscribers and removes it when they leave (stale after 6 s, so a dead server never
holds), and (b) no tmux client shows the agent's window: the hook compares
`display -t $TMUX_PANE '#{window_id}'` with `list-clients -F '#{window_id}'`. Otherwise it
prints nothing at once and Claude asks in its own dialog; the request is still recorded as
released so a chat opened later shows "answer in the harness". While holding, it re-checks
both every second and stops (prints nothing) when either changes, when `<pid>/release`
exists (the desktop's Harness toggle), or after 5 minutes. So a prompt is answerable in
exactly one place at a time, and the place is where the user is.

Rejected: answering Claude's own dialog by pressing keys in its pane (no hold at all). The
dialog's key layout is internal and changes between Claude versions, and multi-choice
questions cannot be answered reliably by keys.

### D4b. Codex launch

Only a local agent: the socket is in this computer's data dir, which a cloud machine does
not have, so a cloud Codex agent gets the plain TUI. The launch line starts `codex app-server --listen unix://<sock>` in the background, waits
until the socket exists (up to 10 s, stopping early when the server exits), then runs the
TUI with `--remote` on it; if there is no socket (an older Codex without `app-server`, a
failure) it runs the plain TUI and the agent simply has no chat.

### D5. Server

A chat hub per address, started by the first subscriber and stopped 30 s after the last:
it holds the conversation, runs the adapter's `watch`, and fans out updates as SSE
(`event: chat`, data = ChatUpdate, a `reset` first). `GET …/chat` answers the current
conversation without subscribing. It starts over when the agent's process or session changes
(`/new`, `/clear`); when the watch keeps ending at once it backs off (1 s doubling to 30 s)
and shows why as a notice; a subscriber that lags behind the broadcast gets a `reset` with the
current conversation.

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
