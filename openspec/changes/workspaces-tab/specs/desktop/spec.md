## ADDED Requirements

### Requirement: One Workspaces tab, the agent first
The task screen SHALL show a task's agents and terminals in one Workspaces tab that lists
every workspace of the task, those with an agent and those of your own, one at a time. A
workspace with an agent SHALL show only the agent (its chat, or its harness) until the user
opens a terminal (Terminal or `⌘T`), which SHALL show the workspace's running terminal beside
the agent, or a new one when none runs. The terminal pane SHALL offer: enlarge the terminal
(the agent hides), show the agent beside it again, hide the terminal (the agent fills the
tab; the terminal keeps running), add another terminal, and close the terminal, which ends it
after a confirm (`⌘⌫`). A workspace of your own SHALL show its terminal at full width. A New
menu SHALL add an agent (the add-agent dialog, which picks the agent) or a terminal in a new
workspace of your own. Every workspace keeps its `term-1`; the app only hides it.

#### Scenario: Agent by default
- **WHEN** the user opens `fix-a/opencode` in the Workspaces tab
- **THEN** only opencode's chat shows, and nothing attaches to `fix-a/opencode/term-1`

#### Scenario: Open, enlarge and close the terminal
- **WHEN** the user presses Terminal on `fix-a/opencode`, enlarges the terminal, then closes it and confirms
- **THEN** `term-1` shows beside the chat, then alone, then ends and the chat fills the tab again

#### Scenario: Hide the terminal
- **WHEN** the terminal shows beside the agent and the user enlarges the agent
- **THEN** only the agent shows, and the shell in the terminal keeps running

#### Scenario: New terminal of your own
- **WHEN** the user picks New → Terminal
- **THEN** a workspace of your own is added to the task and its terminal opens at full width
