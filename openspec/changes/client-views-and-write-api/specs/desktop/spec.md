## MODIFIED Requirements

### Requirement: Actions run like the TUI's
The app SHALL offer the TUI's actions: new task, start or re-run a review agent, send a
message, stop, rename, close (showing what would be removed and refusing what would lose work
unless forced), gc, push, pull, bring a pane to the front in the terminal app, and the
machine verbs (pause, resume, keep awake, idle pause, stop or start, delete, and push
credentials on a running cloud machine). Every action
that changes fleet state SHALL be a request to the server's write routes, never fleet-core run
in the app's process; only the terminal, focusing a pane, opening an editor and screen previews
MAY run in the app. Destructive actions MUST ask for confirmation. Close and gc MUST apply the
plan the dialog showed by its id, refusing what changed since, and close SHALL name the
worktree by its path. The app's types for the server's lists and routes SHALL be generated from
the server's OpenAPI document.

#### Scenario: gc while a PR merges
- **WHEN** the gc dialog lists one worktree and another worktree's PR merges before the user confirms
- **THEN** only the listed worktree is closed

#### Scenario: Close a task with unpushed work
- **WHEN** the user closes a task whose branch has a commit in no merged review
- **THEN** the app shows the commit as what would be lost and closes nothing unless the user forces it

#### Scenario: Server error
- **WHEN** the server refuses a rename because the name is taken
- **THEN** the app shows the problem's title and detail and changes nothing

#### Scenario: Push credentials from the machine screen
- **WHEN** the user picks "Push credentials" on a running cloud machine whose profile lists credentials
- **THEN** the app asks the server (`POST /v1/machines/<machine>/credentials`), which pushes them as `fleet creds push <machine>` does, and shows `credentials on <machine>: pushed …` or `unchanged`
