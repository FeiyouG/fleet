## ADDED Requirements

### Requirement: Agent chat with the harness one click away
The desktop app SHALL show each agent as a chat by default: the transcript (your messages,
the agent's text as Markdown, consecutive tool calls folded into "N steps" that expand to
each call's input and output, todos, permission cards with the harness's options, question
cards with their options and a free answer) and a composer that sends on Enter and offers
Stop while the agent works. A Chat | Harness toggle SHALL show the harness's own TUI for the
same session. Controls the harness does not offer MUST be hidden.

#### Scenario: Default view
- **WHEN** the user opens a task's Agents tab
- **THEN** the selected agent's conversation shows, scrolled to the newest item, with the composer below

#### Scenario: Toggle to the harness
- **WHEN** the user picks Harness
- **THEN** the agent's TUI is shown attached to the same session, and picking Chat returns to the transcript
