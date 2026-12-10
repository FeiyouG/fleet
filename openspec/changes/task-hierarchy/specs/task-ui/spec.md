## Purpose

How the TUI and the desktop app show and drive tasks: one list of tasks, one detail panel to
understand and steer a task, and the CLI's verbs, with the CLI's meaning, on every row.

## ADDED Requirements

### Requirement: Tasks first
The TUI's tabs and the desktop's views SHALL be Tasks, Agents, Machines and Reviews, in that
order, with Tasks shown at start; Tasks replaces the Worktrees view and the TUI's number keys
follow the new order (`1` Tasks, `2` Agents), which the release notes SHALL call out. A task row SHALL show its
state, name, title, review, number of agents and age; unfolded, one row per workspace with its
agent (or "your workspace"), machine, model, state and terminals. Parked and untracked tasks
SHALL be listed with their marks. Agents SHALL list every agent of every task, most urgent
first. The shared view settings (group, sort, status filter, project order, folds) SHALL apply
to Tasks as they applied to Worktrees.

#### Scenario: Open the TUI
- **WHEN** the TUI opens
- **THEN** the tab bar reads `Tasks │ Agents │ Machines │ Reviews` and Tasks is selected

#### Scenario: Unfold a task
- **WHEN** the user unfolds `fix-a` with agents on `instabox-fix-a` and the laptop and `fix-a/me` on the laptop
- **THEN** three rows show `opencode ☁ instabox-fix-a`, `claude ▣ laptop` and `· me ▣ laptop your workspace`, each with its terminals

### Requirement: Overview
The Overview SHALL show the task's title, its first prompt (expandable), its context
(editable), preset and mode, age, the branch with its base, commit count and push state, the
review with CI, open threads and approvals, and per workspace: its agent, machine and machine
state, model, agent state and for how long, the last line of the agent's screen, terminals,
changed files and ahead/behind, with pull and push when behind or ahead.

#### Scenario: What is going on
- **WHEN** `fix-a/claude` is idle after printing `All 41 e2e tests pass on the simulator.`
- **THEN** the Overview shows that line under `claude ▣ laptop sonnet-4-5 idle`

#### Scenario: Edit context
- **WHEN** the user edits the context in the Overview and saves
- **THEN** `fleet show fix-a` prints the new context

### Requirement: Plan, Agents, Terminals, Changes and Review tabs
Selecting a task SHALL offer, after Overview: Plan, showing one agent's live plan at a time,
the one waiting on a plan first; Agents, one sub-tab per agent showing the agent next to its
workspace's terminals, with controls for model, mode, restart, stop, diff and open in editor
(the local path, or a remote editor link for a sandbox workspace); Terminals, every terminal
of the task labelled `<workspace>/<terminal>`, and a way to add one in any workspace; Changes,
the selected workspace's diff against base with pull and push; and Review, the MR or PR view as
before. A view SHALL attach to a process only while shown, and leaving or closing it MUST NOT
end the process.

#### Scenario: Plan of the second agent
- **WHEN** `fix-a/claude` waits on a plan and `fix-a/opencode` is working
- **THEN** the Plan tab opens on claude's plan with opencode's selectable

#### Scenario: Verify next to the agent
- **WHEN** the user opens `fix-a/opencode` in Agents and presses new terminal
- **THEN** `term-2` opens beside the agent in the same workspace, and `ls` there shows the agent's edited files

#### Scenario: Leave the Terminals tab
- **WHEN** the user switches from `opencode/term-2` to the Overview
- **THEN** the shell in `term-2` keeps running and nothing new is attached

### Requirement: Create and steer from the UI
The desktop SHALL offer a new-task box (`⌘N`): one prompt field with the preset, machine,
agent profile and model as choices preset to the default preset, starting on Enter; add agent
(`⌘⇧A`); new terminal in the selected workspace (`⌘T`); close the view, leaving its process
running (`⌘W`); close the selected terminal, ending it after a confirm (`⌘⌫`); model picker
(`⌘M`); and jump to any task, agent or terminal by name (`⌘K`). The TUI's leader
menu SHALL keep its letters where the meaning is unchanged (`a` attach, `m` send, `s` stop,
`x` close, `n` rename, `d` diff, `u`/`U` push/pull, `p` plan, `S` new terminal, `t` new task)
and add `A` add agent, `R` restart and `M` model. Every row in both SHALL offer stop and close
with the CLI's meaning and confirmations.

#### Scenario: New task from the box
- **WHEN** the user presses `⌘N`, types "fix the limiter" and presses Enter
- **THEN** a task starts with the default preset and its Overview opens

#### Scenario: Close refused in the app
- **WHEN** the user closes `fix-a/claude` in the desktop and its workspace holds unpushed commits
- **THEN** the app shows the same plan and refusal as `fleet close fix-a/claude`

### Requirement: Notifications name the agent
A desktop notification for an agent waiting on the user SHALL name it by address and what it
waits for; clicking it SHALL open its task on the tab that answers it (Plan for a plan,
Agents for a question or a permission).

#### Scenario: Question
- **WHEN** `fix-a/claude` asks a question while the app is in the background
- **THEN** a notification reads `fix-a/claude: question` and clicking it opens `fix-a` on claude's Agents sub-tab
