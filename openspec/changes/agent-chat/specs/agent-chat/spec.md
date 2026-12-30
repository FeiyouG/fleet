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
the whole conversation first, then `upsert`, `append` (streamed text added to an item), `remove` and `status` updates), and accept
`POST /v1/addresses/{addr}/interrupt`, `POST /v1/addresses/{addr}/permissions/{id}` with
`{option}`, `POST /v1/addresses/{addr}/questions/{id}` with `{answers}` and
`POST /v1/addresses/{addr}/release`. Messages use the existing `…/messages`. An action the
harness does not offer MUST answer `422` naming the harness.

#### Scenario: Answer a permission from the app
- **WHEN** an opencode agent asks to run `rm -rf build` and the user picks "Allow once" in the chat
- **THEN** opencode runs it, the permission item reads answered, and the TUI shows no prompt

#### Scenario: Unsupported action
- **WHEN** a client interrupts a Claude Code agent on a cloud machine
- **THEN** the server answers 422 saying its chat is not available there yet

### Requirement: Chat with opencode on a cloud machine
For an opencode agent on a cloud machine, the server SHALL reach the agent's `--port` through
the provider's private link to that port (InstaBox: a private port URL, its token sent as a
bearer token), made once per machine and port and kept until a request through it fails,
when the next attempt makes a new one. Only one request at a time SHALL make the link of a
machine and port; requests arriving meanwhile SHALL wait and use it. A failed request SHALL
drop only the link it used. Making the link SHALL wake a paused machine, as attaching does;
opening the agent's Harness view SHALL NOT. The conversation SHALL be the newest session
without a parent whose folder is the agent's (the published state carries no session id;
sessions of other checkouts of the repo on that machine are not it), and the watch SHALL
follow a new session (`/new`) within about 30 s. It SHALL offer the same capabilities as a
local opencode agent. Other harnesses on cloud machines keep showing their harness.

#### Scenario: Chat with an opencode agent on InstaBox
- **WHEN** the user opens the Chat of an opencode agent on an InstaBox machine
- **THEN** the app shows its conversation, live, and the user can stop it and answer its permission prompts there

#### Scenario: Link rotated elsewhere
- **WHEN** someone runs `fleet machine url` for the agent's port, which rotates the link's token
- **THEN** the chat's next request fails, the link is dropped, and the following attempt makes a new one

#### Scenario: Two agents of one repo on a machine
- **WHEN** two opencode agents of the same repo run in two folders on one cloud machine
- **THEN** each agent's chat shows the session started in its own folder

#### Scenario: Chat opened twice at once
- **WHEN** two requests open the chat of an agent whose machine has no kept link
- **THEN** one link is made and both use it; the token is not rotated twice

#### Scenario: Harness view
- **WHEN** the user switches a cloud opencode agent to its Harness view
- **THEN** the server does not wake the machine or make a link for it

### Requirement: Claude prompts answerable in one place at a time
For Claude Code, a permission prompt or a question (`AskUserQuestion`; plan approval stays
with the plan review tool) SHALL be held by fleet's hook for the chat only while a chat is
open for the agent and no terminal shows the agent's tmux window. The chat stays open, for
this rule, while the server's chat hub restarts its watch of a running agent (a session
change, a watch that ended). A held prompt's files SHALL be removed when Claude's session
ends, and the files of agent processes that no longer run when another session starts. Otherwise Claude's own dialog SHALL show at once. A held
prompt SHALL be released to Claude's dialog within about a second of the chat closing or a
terminal showing the agent (the Harness view, `fleet attach`, switching to its window), and
after at most 5 minutes. A released prompt MUST show as "answer in the harness" in the chat.

#### Scenario: Working in the terminal
- **WHEN** no chat is open for a Claude agent and Claude asks for permission
- **THEN** Claude's own permission dialog shows immediately, with no wait

#### Scenario: The chat hub restarts while a prompt waits
- **WHEN** the chat shows a held Claude permission card and the agent's session changes in the same process
- **THEN** the prompt stays held for the chat instead of moving to Claude's dialog

#### Scenario: Open the harness while a prompt waits
- **WHEN** Claude asks for permission, the chat shows the card, and the user opens the Harness view
- **THEN** Claude's own permission dialog appears in the TUI and the chat card reads "answer in the harness"

#### Scenario: Attach in a terminal while a prompt waits
- **WHEN** the chat shows a Claude permission card and the user runs `fleet attach` for that agent
- **THEN** Claude's own permission dialog appears within about a second

### Requirement: Codex starts with or without its app-server
A fleet Codex agent on this computer SHALL run its TUI on its own app-server; an agent on a
cloud machine SHALL run the plain TUI (the socket lives in this computer's data dir). The
TUI SHALL connect to its app-server only once the server listens. When
the server cannot start (a Codex without `app-server`) or does not listen within 10 seconds,
the TUI SHALL start on its own, without the chat.

#### Scenario: Codex without app-server
- **WHEN** the installed `codex` has no `app-server` command and the user starts a Codex agent
- **THEN** Codex's TUI starts as before and the chat says to open its harness
