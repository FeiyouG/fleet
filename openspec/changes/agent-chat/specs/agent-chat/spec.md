## ADDED Requirements

### Requirement: One conversation for every harness
fleet SHALL present every running agent fleet started on this machine as one conversation
of the same shape whatever its harness: your messages, the agent's text, its reasoning, its
tool calls with input, status and output, todos, permission prompts and questions, each with
a stable id, plus a status (idle, working, waiting, stopped) and the capabilities the harness
offers (send, interrupt, answer permissions, answer questions, live text). A harness SHALL be
added by implementing one adapter interface (load, watch, send, interrupt, answer permission,
answer question). The harness's own TUI MUST keep running and stay viewable for the same
session.

#### Scenario: Same chat, different harnesses
- **WHEN** one task has an opencode agent and a Claude Code agent that each ran a shell command
- **THEN** both conversations show the command as a tool item with its output, in the same form

#### Scenario: Harness still there
- **WHEN** the user answers a question in the chat and then opens the Harness view
- **THEN** the harness's TUI shows the same session with the answer applied

### Requirement: Chat over the API
The server SHALL serve an agent's conversation at `GET /v1/addresses/{addr}/chat`, a
`text/event-stream` of its changes at `GET /v1/addresses/{addr}/chat/events` (a `reset` with
the whole conversation first, then `upsert`, `remove` and `status` updates), and accept
`POST /v1/addresses/{addr}/interrupt`, `POST /v1/addresses/{addr}/permissions/{id}` with
`{option}`, `POST /v1/addresses/{addr}/questions/{id}` with `{answers}` and
`POST /v1/addresses/{addr}/release`. Messages use the existing `…/messages`. An action the
harness does not offer MUST answer `422` naming the harness.

#### Scenario: Answer a permission from the app
- **WHEN** an opencode agent asks to run `rm -rf build` and the user picks "Allow once" in the chat
- **THEN** opencode runs it, the permission item reads answered, and the TUI shows no prompt

#### Scenario: Unsupported action
- **WHEN** a client interrupts an agent on a cloud machine
- **THEN** the server answers 422 saying its chat is not available there yet

### Requirement: Claude prompts answerable in one place at a time
For Claude Code, a permission prompt or a question (`AskUserQuestion`, plan approval) SHALL be
held by fleet's hook so the chat can answer it, and released to Claude's own dialog when the
user opens the Harness view or attaches to the agent, or after `defaults.chat_hold_secs`
(shipped 300). A released prompt MUST show as "answer in the harness" in the chat.

#### Scenario: Open the harness while a prompt waits
- **WHEN** Claude asks for permission, the chat shows the card, and the user opens the Harness view
- **THEN** Claude's own permission dialog appears in the TUI and the chat card reads "answer in the harness"
