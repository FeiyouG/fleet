## MODIFIED Requirements

### Requirement: Views like the TUI
The app SHALL show the TUI's four views (Tasks, Agents, Machines, Reviews) and organise
Tasks, Agents and Reviews with the shared view settings (see the `views` capability). A row
SHALL show the state glyph and colour the TUI uses for the same state. The list SHALL be
filterable by text. It SHALL update after every `changed` event, fetching only the lists the
event names; a list whose fetch failed SHALL be fetched again until it succeeds.

#### Scenario: An agent starts waiting on a plan
- **WHEN** one of a task's agents turns to waiting on a plan
- **THEN** within one server tick the task's row shows `◆` and counts under "needs you"

### Requirement: Task detail with plan, MR and terminal
Selecting a task SHALL show its detail as the `task-ui` capability describes (Overview, Plan,
Agents, Terminals, Changes and Review). The MR tab SHALL show the review's description, CI
jobs, threads with comments and changed files with diffs from `GET /v1/reviews/{key}`, without
asking the user to log in to the forge, and links in it SHALL open in the browser. A terminal
view SHALL attach by address through its own viewer only while the user has it open; selecting
another task MUST NOT attach to it, and closing the view MUST NOT stop the agent or terminal.

#### Scenario: Read an MR without a forge login
- **WHEN** the user opens the Review tab of a task whose branch has an open PR
- **THEN** the PR's description, checks, threads and diffs show, fetched through the `gh` or `glab` login fleet uses

#### Scenario: Close the terminal tab
- **WHEN** the user presses ⌘W on a view attached to an agent
- **THEN** the view closes and the agent keeps running

#### Scenario: Select another task after using the terminal
- **WHEN** the user opened a terminal view on one task, then selects another task
- **THEN** nothing attaches to the other task until one of its views is opened
