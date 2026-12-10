# desktop Specification

## Purpose
A native macOS app that shows the fleet server's lists like the TUI does and runs the same
actions, with a task's plan, MR and terminals inside the window.

## Requirements

### Requirement: Connect to the fleet server
The desktop app SHALL find the server the way the CLI does (`server.json` and `server.token`
in the data directory) and use it when its version equals the app's. When no server runs it
SHALL start one with `fleet server start`. On another version it MUST say so and offer to
restart the server. It SHALL follow `/v1/events` while it runs and show whether it is
attached, reconnecting, or has no server.

#### Scenario: No server running
- **WHEN** the app starts and no fleet server answers
- **THEN** it starts a persistent server, connects, and shows the tasks

#### Scenario: Server of another version
- **WHEN** the server reports version 0.2.0 and the app is 0.3.0
- **THEN** the app shows both versions and a restart action, and reads nothing from it

### Requirement: Views like the TUI
The app SHALL show the TUI's four views (Agents, Machines, Worktrees, Reviews) and organise
Agents, Worktrees and Reviews with the shared view settings (see the `views` capability). A
row SHALL show the state glyph and colour the TUI uses for the same state. The list SHALL be
filterable by text. It SHALL update after every `changed` event, fetching only the lists the
event names; a list whose fetch failed SHALL be fetched again until it succeeds.

#### Scenario: An agent starts waiting on a plan
- **WHEN** an agent's state turns to waiting on a plan
- **THEN** within one server tick its row shows `◆` and its task counts under "needs you"

### Requirement: Task detail with plan, MR and terminal
Selecting a task SHALL show its agents, worktree, task and review, with tabs for the agent's
plan, the MR/PR and a terminal. The plan tab SHALL show the agent's live plan page inside the
app. The MR tab SHALL show the review's description, CI jobs, threads with comments and
changed files with diffs from `GET /v1/reviews/{key}`, without asking the user to log in to
the forge, and links in it SHALL open in the browser. The terminal tab SHALL attach to the
agent's tmux pane (or a cloud task through fleet) only while the user has it open for that
task; selecting another task MUST NOT attach to it, and closing the tab MUST NOT stop the
agent.

#### Scenario: Read an MR without a forge login
- **WHEN** the user opens the MR tab of a task whose branch has an open PR
- **THEN** the PR's description, checks, threads and diffs show, fetched through the `gh` or `glab` login fleet uses

#### Scenario: Close the terminal tab
- **WHEN** the user closes the terminal tab attached to an agent
- **THEN** the tmux session and the agent keep running

#### Scenario: Select another task after using the terminal
- **WHEN** the user opened the terminal on one task, then selects another task
- **THEN** nothing attaches to the other task until its terminal tab is opened

### Requirement: Actions run like the TUI's
The app SHALL offer the TUI's actions: new task, start or re-run a review agent, send a
message, stop, rename, close (showing what would be removed and refusing what would lose work
unless forced), gc, push, pull, bring a pane to the front in the terminal app, and the
machine verbs (pause, resume, keep awake, idle pause, stop or start, delete). Each SHALL act on
a fresh snapshot taken by the app, with the same rules as the TUI, and ask the server to
refresh afterwards. Destructive actions MUST ask for confirmation. Close and gc MUST apply the
plan the dialog showed, refusing what changed since, and close SHALL name the worktree by its
path.

#### Scenario: gc while a PR merges
- **WHEN** the gc dialog lists one worktree and another worktree's PR merges before the user confirms
- **THEN** only the listed worktree is closed

#### Scenario: Close a task with unpushed work
- **WHEN** the user closes a task whose branch has a commit in no merged review
- **THEN** the app shows the commit as what would be lost and closes nothing unless the user forces it

### Requirement: Notifications
The app SHALL show a system notification when a task newly needs the user (an agent starts
waiting) or turns failed or ready, at most once per task every 5 minutes.

#### Scenario: Plan waiting
- **WHEN** an agent of task `fix-x` starts waiting on a plan
- **THEN** one notification titled `fleet: fix-x · waiting on plan` appears

### Requirement: Forge text rendered safely
The app SHALL render MR/PR descriptions and comments as the forge does, HTML included, through
an allow-list. It MUST remove anything that can run code (script and iframe elements, event
handler attributes, `javascript:` URLs, inline styles), and links SHALL open in the browser.
The window SHALL enforce a content security policy that allows images from https and the
local plan page in a frame.

#### Scenario: A review-bot comment
- **WHEN** a thread's comment is CodeRabbit HTML with a hidden `<!-- -->` note, an icon `<img>` and a `<details>` section
- **THEN** the note is not shown, the icon shows, and the section is folded with its summary

#### Scenario: A comment with a script
- **WHEN** a comment contains `<script>`, `<img onerror=…>` or a `javascript:` link
- **THEN** none of them is in the rendered page

### Requirement: Window chrome and readability
The header SHALL drag the window, and a double-click on it SHALL zoom the window, while its
buttons and fields keep working. ⌘+, ⌘− and ⌘0 SHALL scale the whole window, and the level
SHALL be kept across restarts. The app SHALL follow the system's light or dark appearance.
Body text SHALL be at least 14 px and no text smaller than 12 px.

#### Scenario: Drag by the header
- **WHEN** the user presses on an empty part of the header and moves the pointer
- **THEN** the window moves, and a click on a view tab still switches the view

#### Scenario: Zoom is remembered
- **WHEN** the user presses ⌘+ twice and restarts the app
- **THEN** the window opens at the same scale
