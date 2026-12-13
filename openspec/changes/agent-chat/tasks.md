## 1. Core

- [x] 1.1 `agents::chat`: Conversation, ChatItem, ChatUpdate, Capabilities, ChatAdapter, diffing helper
- [x] 1.2 opencode adapter: load (messages, permissions, questions, todos), watch (SSE), send, interrupt, answers
- [x] 1.3 Claude adapter: session log parser, request files, blocking hook with release/timeout, keys for send/interrupt
- [x] 1.4 Codex adapter: app-server launch with TUI `--remote`, load (`thread/read`), watch, turn/start/steer/interrupt, approval and user-input answers
- [x] 1.5 Claude hook holds only while a chat is open and no terminal shows the agent; re-checks every second
- [x] 1.6 Codex launch waits for the app-server socket and falls back to the plain TUI

## 2. Server

- [x] 2.1 Chat hub per address; routes chat, chat/events, interrupt, permissions, questions, release
- [x] 2.5 `append` updates for streamed text; Claude's log read incrementally
- [x] 2.4 Chat hub restarts on a new session, backs off a failing watch, resends on lag
- [x] 2.3 Chat hub marks the agent watched while it has subscribers (Claude's `watching` file)
- [x] 2.2 OpenAPI and generated TypeScript

## 3. Desktop

- [x] 3.1 Chat view: transcript, steps, cards, composer, Stop
- [x] 3.2 Chat | Harness toggle; opening Harness releases held prompts

## 4. Verify and docs

- [x] 4.1 Unit tests per adapter on captured fixtures; server test for the routes
- [ ] 4.2 Live check against this machine's running agents (read-only) and a scratch agent
- [x] 4.3 README
- [x] 4.4 opencode on a cloud machine: chat through the provider's private link to its port (kept per machine and port, dropped on failure), newest root session, live check on InstaBox

## 5. Follow-ups after merge

- [x] 5.1 A hub restart with the chat open keeps a held prompt held (the watch mark is not dropped)
- [x] 5.2 Held prompt files: removed at SessionEnd; folders of gone processes swept at SessionStart
- [x] 5.3 Spec: plan approval is not held (it stays with the plan review tool)
