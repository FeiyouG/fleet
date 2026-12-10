# Share live sessions natively, normalize everything else

Fleet should give every agent one chat interface by building a **hybrid, native-first adapter layer behind an ACP-shaped event vocabulary**. For opencode 1.18 and Codex, talk to their own servers (opencode's HTTP+SSE server, Codex's app-server on a unix socket): only these native paths let the desktop chat and the harness's own TUI in tmux share the same live session. For Claude Code, run a **two-mode driver**. In chat mode, the Rust server spawns `claude -p` and speaks its bidirectional stream-json protocol directly, which gives token streaming, permission/question/plan prompts, interrupt, and model/mode switching. In terminal mode, the session is resumed in the TUI inside tmux, with fleet's HTTP hooks and a transcript tail keeping the app informed. Fleet enforces a single writer when it hands a session between the two modes. ACP stays in the design for two jobs: it is the template for fleet's internal event vocabulary, and it is the generic adapter for every future harness. Most of the roughly 50 agents in the ACP directory can then be added without new protocol code. The main risks: Codex labels app-server experimental; opencode 2.x renames the whole HTTP API; Claude's session handover has no locking and does not carry launch flags across; and Anthropic's terms bar third-party products from offering claude.ai subscription login without approval. That last one applies equally to the ACP adapter route, so it does not favour any design over another.

## Only native servers let the chat and the TUI share one live session

The deciding constraint is the requirement that the raw harness stays viewable and that fleet's TUI client keeps "simply opening the harness". ACP adapters cannot meet it, because **each adapter runs its own private harness instance**. `opencode acp` "starts a private OpenCode server for its own use. It doesn't connect to the shared background service" ([opencode ACP](https://opencode.ai/docs/cli/acp/)). codex-acp "starts the Codex App Server" itself ([codex-acp](https://github.com/agentclientprotocol/codex-acp)). claude-agent-acp drives Claude Code through the Agent SDK ([claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp)). ACP's transport is still a stdio subprocess; remote HTTP/WebSocket transport is only an RFD ([ACP index](https://agentclientprotocol.com/llms.txt)). So the ACP session belongs to whichever process spawned the adapter, and a tmux TUI cannot attach to it. At best the two share on-disk storage.

The native paths are built for sharing. Codex documents exactly fleet's topology: `codex app-server --listen ws://127.0.0.1:4500`, then `codex --remote ws://…`, and `--remote` also accepts `unix://PATH` ([Codex app-server](https://developers.openai.com/codex/app-server)). opencode's TUI is itself a client of the HTTP server that fleet already uses. Both native APIs are also richer than their ACP shadows. Codex exposes `turn/steer`, `turn/interrupt`, per-item deltas, an aggregated `turn/diff/updated`, `turn/plan/updated`, typed approval requests (`item/commandExecution/requestApproval`, `item/fileChange/requestApproval`, `item/permissions/requestApproval`), `item/tool/requestUserInput` questions, and a `serverRequest/resolved` notification that fires when a request is answered elsewhere or cleared by a turn boundary ([Codex app-server](https://developers.openai.com/codex/app-server)). That last notification matters because the TUI may answer a prompt before the app does.

ACP is still the right protocol to build toward. **ACP v1 is stable** and already covers nearly the whole chat vocabulary: message and thought chunks, tool calls with diff and terminal content, plans, commands, modes and config options (including a model category), `session/request_permission`, `elicitation/create` questions, load-with-replay, resume, list, close and cancel ([ACP overview](https://agentclientprotocol.com/protocol/overview); [session setup](https://agentclientprotocol.com/protocol/v1/session-setup.md)). An official Rust crate, `agent-client-protocol`, is at 1.0, powers Zed, and has a `process` feature for clients that spawn agents ([ACP Rust](https://agentclientprotocol.com/libraries/rust.md)). The adapters' best features, however, sit in vendor extensions: `_session/steering`, `_session/read`, `_meta["opencode/child-session"]` ([codex-acp](https://github.com/agentclientprotocol/codex-acp); [opencode ACP](https://opencode.ai/docs/cli/acp/)). ACP v2 entered **Preview on Nov 20 2026, explicitly "not frozen"**. It adds non-blocking prompts, `replay_complete` and idempotency keys, but still leaves out steering/queueing and remote transports ([v2 Preview](https://agentclientprotocol.com/announcements/acp-v2-preview.md)). Fleet should therefore target v1 and treat v2 as opt-in.

There is precedent for this split. Vibe Kanban ships dedicated executors for `claude`, `codex`, `opencode` and others **alongside** a generic `acp` executor ([vibe-kanban executors](https://github.com/BloopAI/vibe-kanban/tree/main/crates/executors/src/executors)). Nuphos runs Claude Code and Codex behind ACP adapters ([nuphos](https://github.com/nuphos/nuphos)), yet its installed bundle spawns `codex app-server` and ships an opencode `acp-shim` next to an `opencode-session` module. Its "ACP" is partly a shim over native servers, and it gives up the live TUI entirely.

| Harness | Adapter | Live channel | How the TUI shares the session |
|---|---|---|---|
| opencode 1.18 | Native HTTP+SSE (1.x routes) | `/event` SSE | Same server, so it is natively shared |
| Codex | Native app-server, `--listen unix://` | JSON-RPC over the socket | `codex --remote unix://…` in tmux |
| Claude Code 2.1 | Native stream-json, two modes | stdout JSON lines | Handover: stop, then `--resume` in tmux |
| Anything new | Generic ACP v1 client (Rust crate) | `session/update` | Adapter-owned, so the TUI is a separate thread |

## Drive Claude headlessly for chat and hand the session to tmux for terminal

Claude Code has no shared server or `--remote` equivalent, so no single mode satisfies both "native and smooth" and "harness still visible". The research compared five approaches:

- (A) Rust speaks stream-json to `claude -p` directly.
- (B) A Node sidecar runs the Agent SDK or claude-agent-acp.
- (C) The TUI runs in tmux, with HTTP hooks and a transcript tail.
- (D) Background sessions (`--bg`).
- (E) Channels.

Only A and B give token-level streaming with every prompt type answerable from the app. Only C keeps the real TUI on the live session.

**Recommendation: A as the default "chat mode" and C as the "terminal mode" of the same session, with fleet-managed handover.**

Headless stream-json is a documented, bidirectional JSON-lines protocol. The CLI sends `system/init`, assistant/user messages, `stream_event` text deltas and `result`. The host sends user messages and `control_request`s. For every permission prompt, the CLI sends a `can_use_tool` control request to the host ([Headless](https://code.claude.com/docs/en/headless)). The Agent SDK is a thin wrapper over this same protocol; for languages other than Python and TypeScript, the docs say to "run the CLI as a subprocess with the `-p` flag" ([Agent SDK overview](https://code.claude.com/docs/en/agent-sdk/overview)).

It covers every requirement in the brief:

- **Interrupt** returns a receipt listing still-queued and cancelled messages (v2.1.205+), and accepts `cancel_queued: true` from v2.1.219 ([TS SDK reference](https://code.claude.com/docs/en/agent-sdk/typescript)).
- **Model and mode** changes use `set_model` and `set_permission_mode`. The local 2.1.287 binary also has `rewind_files`, `get_context_usage`, `stop_task` and `end_session` control subtypes (local `strings` check).
- **AskUserQuestion and ExitPlanMode** arrive as `can_use_tool` requests. The host answers them by allowing with an `updatedInput` that carries the `answers` map; ExitPlanMode's input carries `plan` and `planFilePath` ([Hooks](https://code.claude.com/docs/en/hooks); [TS SDK](https://code.claude.com/docs/en/agent-sdk/typescript)).
- **Prompts never time out**, and from v2.1.268 the `initialize` response redelivers `pending_permission_requests`, so a restarted fleet server can rebuild open cards ([TS SDK](https://code.claude.com/docs/en/agent-sdk/typescript)).
- **Feature detection** uses the `capabilities` array in `system/init` (v2.1.205+), so fleet can feature-detect instead of guessing from version strings ([Headless](https://code.claude.com/docs/en/headless)).

Why not B? A Rust implementation needs no Node runtime. More importantly, it keeps one `claude` binary, the user's installed one, on both sides of the handover. claude-agent-acp needs `CLAUDE_CODE_EXECUTABLE` ≥ **2.1.328**, which is newer than the installed 2.1.287; otherwise it bundles its own `claude` ([claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp)). Two Claude versions would then write the same transcripts. B's real advantage is that Anthropic maintains it and fleet does not. Fleet keeps that advantage in reserve: because the generic ACP adapter exists anyway, claude-agent-acp can be enabled later as a configuration option if the hand-rolled protocol becomes a maintenance burden.

Terminal mode (C) keeps the app useful while the user is in the TUI. `PreToolUse` and `PermissionRequest` hooks of `type: "http"` can block for up to **600 s by default** and return allow/deny plus `updatedInput`. That is enough to answer permissions, AskUserQuestion and ExitPlanMode from the app. A deny with `interrupt: true` stops Claude, and a `setMode` update switches the permission mode ([Hooks](https://code.claude.com/docs/en/hooks)). The transcript JSONL is saved "continuously as you work" ([Sessions](https://code.claude.com/docs/en/sessions)), so tailing it gives a block-level mirror. It is not token-level: records carry an `apiBlockIndex` (local check). In this mode, sending still goes through tmux keystrokes and model changes through a typed `/model`. The chat stays usable in this mode but less polished than in chat mode, so terminal mode should be the user's explicit choice.

**The handover has sharp edges that fleet must own.** Two concurrent writers corrupt history: "messages from one of them can be missing" ([Sessions](https://code.claude.com/docs/en/sessions)). `-p --resume` does not restore the stored permission mode, and `--mcp-config`, `--allowedTools` and `--settings` must be passed again ([Headless](https://code.claude.com/docs/en/headless)). SIGTERM leaves the turn unfinished with exit 143, so fleet must send `interrupt` or SIGINT first. Fleet therefore persists model, mode and launch flags per agent, and every switch is interrupt, wait for `result`, exit, then resume on the other side.

This also defines how fleet's own TUI client behaves. Opening a Claude agent in chat mode is the trigger for a handover to terminal mode, so the client still "simply opens the harness". When the user detaches or closes the pane, fleet can return the session to chat mode.

The rejected options fail for concrete reasons. Background sessions expose only a CLI surface (`attach`, `logs`, `agents --json`); there is no documented way to stream a session or answer its prompts without a TTY, and `~/.claude/jobs` files are "not a stable interface" ([Agent view](https://code.claude.com/docs/en/agent-view)). Channels are a research preview that needs allowlisted plugins or a dev flag, and they disable AskUserQuestion in `-p` ([Channels](https://code.claude.com/docs/en/channels)).

## One trait, one upsert-keyed event stream, and capability flags

The internal interface is a `Harness` factory plus an `AgentSession` handle. The design rule is capabilities, not lowest common denominator: the UI hides steer, questions, fork or token streaming where an adapter reports it lacks them. Events are id-keyed upserts rather than a flat log, because ACP (`tool_call` then `tool_call_update`) and Codex (`item/started`, deltas, then `item/completed`) both work that way. Vibe Kanban's flattened `NormalizedEntryType` log ([logs/mod.rs](https://raw.githubusercontent.com/BloopAI/vibe-kanban/main/crates/executors/src/logs/mod.rs)) is a useful checklist of entry kinds, but the wrong storage shape.

```rust
#[async_trait]
pub trait Harness: Send + Sync {
    fn kind(&self) -> HarnessKind;                       // Opencode | Codex | ClaudeCode | Acp(name)
    async fn list_sessions(&self, cwd: &Path) -> Result<Vec<SessionSummary>>;
    async fn open(&self, req: OpenSession) -> Result<Arc<dyn AgentSession>>; // New | Attach(id) | Load(id)
    fn terminal_command(&self, s: &SessionId) -> Option<Command>; // what fleet's TUI/tmux pane runs
}

#[async_trait]
pub trait AgentSession: Send + Sync {
    fn id(&self) -> &SessionId;
    fn capabilities(&self) -> Capabilities;   // token_stream, steer, queue, questions, plan_approval,
                                              // set_model, set_mode, fork, tui: Shared | Handover | Separate
    async fn history(&self, page: HistoryPage) -> Result<Vec<ChatEvent>>;
    fn events(&self) -> BoxStream<'static, ChatEvent>;  // seq-numbered, resumable after history
    async fn send(&self, input: UserInput, how: SendMode) -> Result<MessageId>; // NewTurn | Steer | Queue | StopAndSend
    async fn interrupt(&self) -> Result<()>;
    async fn respond(&self, req: RequestId, r: Response) -> Result<()>; // Permission | Answers | PlanVerdict | Decline
    async fn set_model(&self, m: ModelRef) -> Result<()>;            // provider, model, effort
    async fn set_mode(&self, m: ModeId) -> Result<()>;
    async fn options(&self) -> Result<SessionOptions>;               // models, efforts, modes, commands
    async fn handover(&self, to: Driver) -> Result<()>;              // Chat | Terminal; no-op when tui = Shared
    async fn close(&self) -> Result<()>;
}

pub enum ChatEvent {                    // all carry session_id, seq, ts; *_id fields are upsert keys
    TurnStarted { turn_id }, TurnEnded { turn_id, reason: StopReason },
    UserMessage { message_id, content }, AgentText { message_id, delta }, AgentThought { message_id, delta },
    ToolCall { call_id, name, kind, title, input, status, parent: Option<SessionId> },
    ToolCallUpdate { call_id, status, output_delta, content /* Text | Diff | Terminal | Location */ },
    Diff { turn_id, unified }, Plan { entries }, ModeChanged { mode }, ModelChanged { model },
    PermissionRequested { request_id, call_id, title, options, preview },
    QuestionAsked { request_id, call_id, questions /* key, prompt, header, options, multi, allow_custom */ },
    PlanProposed { request_id, markdown, path },
    RequestResolved { request_id, by: Here | Elsewhere | Cleared },
    CommandsAvailable { commands }, Usage { used, size, cost }, Notice { level, text },
    Compaction { summary }, SubSession { child_id, title }, SessionInfo { title },
    DriverChanged { driver }, Raw { harness, json },
}
```

Compared with the earlier sketch in the protocol notes, this version makes three additions. `PlanProposed` is separate from `Plan`, because a plan awaiting approval (Claude's ExitPlanMode) is a prompt, not a to-do list. `RequestResolved.by` lets a card say "answered in the terminal". `DriverChanged` plus `capabilities().tui` let the UI show which side currently owns a Claude session. `Raw` remains the escape hatch and the source for a "raw events" view.

The per-harness mappings are below. The Claude rows marked "inferred" come from the protocol's documented shape and have not been confirmed against SDK source.

| Fleet event | ACP v1 (generic) | Codex app-server | opencode 1.18 HTTP | Claude stream-json |
|---|---|---|---|---|
| AgentText / AgentThought | `agent_message_chunk` / `agent_thought_chunk` | `item/agentMessage/delta` / `item/reasoning/*Delta` | text / reasoning part updates on `/event` | `stream_event` `text_delta` / thinking delta (inferred) |
| ToolCall / Update | `tool_call` / `tool_call_update` | `item/started` / `outputDelta`, `item/completed` | tool part upserts by part id | `tool_use` block / `tool_result` in user message; `parent_tool_use_id` for subagents |
| PermissionRequested | `session/request_permission` | `item/*/requestApproval` | permission event → `/permission/:id/reply` | `can_use_tool` control_request |
| QuestionAsked | `elicitation/create` (form) | `item/tool/requestUserInput` (experimental) | question event → `/question/:id/reply` | `can_use_tool` for AskUserQuestion |
| Plan / PlanProposed | `plan` / – | `turn/plan/updated` / – | todo events / – | to-do tool (inferred) / `can_use_tool` for ExitPlanMode |
| RequestResolved | cancel response | `serverRequest/resolved` | reply/clear events | adapter-synthesized |
| TurnEnded | `session/prompt` stop reason | `turn/completed` | session idle | `result` message |
| send / interrupt | `session/prompt` / `session/cancel` | `turn/start`, `turn/steer` / `turn/interrupt` | `prompt_async` / `abort` | user message on stdin / `interrupt` control_request |
| set_model / set_mode | `session/set_config_option` / `set_mode` | per-turn overrides, `model/list` | model/agent on prompt | `set_model` / `set_permission_mode` |
| history | `session/load` replay | `thread/turns/list`, `thread/items/list` | `GET /session/:id/message` | `--resume`; transcript read (internal format) |

The opencode routes (`prompt_async`, `/permission/:id/reply`, `/question/:id/reply`) are the ones fleet already relies on. The research did not confirm them against 1.18 source, although the binary contains the `/event`, `/permission` and `/question` strings. Keep them in one module: current docs describe 2.x, which replaces them with `/api/session/{id}/prompt`, Form/Permission resources and `session.execution.*` events ([opencode server docs](https://opencode.ai/docs/server/)). The Codex adapter should run without `experimentalApi`, except for an explicit opt-in to `requestUserInput`. It should also regenerate its types per pinned version with `codex app-server generate-json-schema`, because schemas are "specific to the Codex version you ran" ([Codex app-server](https://developers.openai.com/codex/app-server)). Each adapter gets contract tests against recorded transcripts, using stub harness binaries the way fleet's e2e tests already stub `opencode`.

## Copy Nuphos's cards and inbox, and Zed's chat-and-terminal split

Nuphos (Electron/React, v0.156.0) is the closest model. Its English UI strings act as i18n keys, which makes the shipped bundle a readable feature inventory, and the README confirms the core flows: send and reply, queue then Stop, and answering a question from its card or from the Inbox ([nuphos](https://github.com/nuphos/nuphos)). The patterns worth adopting, all evidenced in the bundle strings:

- Tool calls collapse into a **"{n} steps"** group, with "Reasoning before this call" attached to each call instead of shown as a separate thinking block.
- Approval buttons **print their shortcut**: "Approve once ({shortcut})" and "Deny ({shortcut})".
- After a decision, each card shows an **outcome line** that explains why something ran or was auto-allowed, for example "Auto-authorized: you approved this earlier".
- A **per-session authorization-policy picker** replaces per-card "always allow" buttons.
- Sending a new message auto-resolves a stale approval: "Not run: a new message cancelled the pending approval".
- A **cross-session Inbox** collects questions and approvals, with answer, snooze and dismiss. Its "no longer open… answered elsewhere" state maps directly onto `RequestResolved { by: Elsewhere }`.
- There is a collapsible plan card and a **"Files changed (N)"** summary with added/changed/removed counts.
- The composer has model, effort and fast-mode pickers and a **three-way send menu while a turn is busy**: "Queue after this turn", "Send into the running turn", "Stop and send".

The raw harness is a secondary "Runtime terminal" built on xterm, and ⌘D/⌘⇧D split panes let the user watch several sessions at once.

For fleet, the terminal surface should be a **Chat | Terminal toggle per agent**, the same split as Zed's ACP "agent threads" versus "Terminal Threads" ([Zed terminal threads](https://zed.dev/docs/ai/terminal-threads)). The Terminal view is an xterm attached to the agent's tmux pane. For opencode and Codex both views are live at once. For Claude, opening the Terminal view triggers the handover, and the chat header shows who currently drives the session. Two details from the Claude Code VS Code extension are worth taking:

- **Status dots on tabs**: blue for a pending permission, orange for "finished while hidden".
- A **Focus view** that keeps the latest to-do list and any pending question visible while details are collapsed. Plans open as Markdown and accept inline comments ([Claude Code VS Code](https://code.claude.com/docs/en/vs-code)).

From Zed, take editable queued messages that can be toggled to Steer, and a "Review Changes" view with per-hunk accept and reject ([Zed agent panel](https://zed.dev/docs/ai/agent-panel)). Zed's caveat also applies to fleet: steering only works where the harness exposes turn boundaries. Here that means Codex's `turn/steer`; elsewhere the send menu falls back to Queue and Stop-and-send.

For rendering, use **Streamdown**, which is built for unterminated streaming Markdown, memoizes completed blocks and highlights with Shiki ([streamdown](https://github.com/vercel/streamdown)). Virtualize the transcript and treat every completed step group as an immutable row. No source confirmed which virtualization library suits this best.

## Five risks decide whether this survives harness upgrades

**Protocol stability** is uneven:

- Codex's app-server prints `[experimental]` in its own help, and WebSocket listening is "experimental and unsupported". Prefer `unix://`, and pin versions ([Codex app-server](https://developers.openai.com/codex/app-server)).
- opencode's 1.x routes have a known replacement in 2.x.
- Claude's stream-json is documented only through SDK type references, with no standalone wire spec. The exact flag that routes prompts to a stdio host (the SDK passes something like `--permission-prompt-tool stdio`) and the precise `control_response` shapes must be read from the Agent SDK source before implementing.
- Claude's transcript format "is internal to Claude Code and changes between versions" ([Sessions](https://code.claude.com/docs/en/sessions)), so terminal-mode mirroring is best-effort.
- ACP v2 is not frozen.

**Version floors** need care. Fleet should require Claude Code ≥ 2.1.268 for redelivery of pending prompts and ≥ 2.1.219 for queue-cancelling interrupts; otherwise it can only feature-detect from `system/init.capabilities`. Using claude-agent-acp would require ≥ 2.1.328.

**Auth and terms** are the risk the research can least resolve. Non-`--bare` headless runs use the subscription login, and Anthropic states that "unless previously approved, Anthropic does not allow third party developers to offer claude.ai login or rate limits for their products, including agents built on the Claude Agent SDK" ([Agent SDK overview](https://code.claude.com/docs/en/agent-sdk/overview)). The research found no clear line separating a personal tool that launches the user's own installed binary from a "product". This applies to every structured Claude path, ACP adapter included. Only pure TUI-plus-hooks avoids the question. Fleet should support an API-key mode, keep terminal mode as a full fallback, and get a definitive answer before distributing the app.

**Concurrency** is the remaining engineering risk. Claude sessions have no writer lock. The docs do not describe how a blocking `PermissionRequest` hook interacts with the TTY dialog, or which answer wins. And `opencode acp` concurrent with the TUI is undocumented, which is one more reason not to use it.

Open questions to settle with spikes:

- Can a non-TTY process inject a prompt into a `--bg` session? Piped I/O makes `claude --resume <id> "prompt"` exit 1.
- What latency does a JSONL tail give in terminal mode?
- How does the opencode 1.18 SSE stream represent questions and todos in detail?
- Does fleet want Codex `requestUserInput` despite its experimental flag?
- Should claude-agent-acp become a selectable Claude driver once the installed CLI reaches 2.1.328?

## Conclusion

The question that decides the architecture is not which protocol is richest. It is **who owns the live process**. Wherever a harness ships a shared server (opencode, Codex), fleet can offer a native chat and the untouched TUI at the same time with no extra machinery. Wherever it does not (Claude Code, and in effect every ACP adapter), "chat and terminal together" becomes a handover problem that fleet must solve with explicit single-writer state. Making the ownership visible through `capabilities().tui` and a `DriverChanged` event, rather than hiding it, is what keeps the experience feeling seamless.

ACP's best role in fleet is the shape of the internal vocabulary, not the wire to every harness. If fleet's events mirror ACP's update kinds, the generic ACP adapter becomes a near-identity mapping and each new harness costs a configuration entry instead of a new adapter. If Anthropic or OpenAI later ship a shared-server mode or ACP gains a remote transport, fleet can move a harness from a native adapter to ACP without touching the UI.
