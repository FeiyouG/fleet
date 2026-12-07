## MODIFIED Requirements

### Requirement: Actions run like the TUI's
The app SHALL offer the TUI's actions: new task, start or re-run a review agent, send a
message, stop, rename, close (showing what would be removed and refusing what would lose work
unless forced), gc, push, pull, bring a pane to the front in the terminal app, and the
machine verbs (pause, resume, keep awake, idle pause, stop or start, delete, and push credentials on a running
cloud machine). Each SHALL act on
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

#### Scenario: Push credentials from the machine screen
- **WHEN** the user picks "Push credentials" on a running cloud machine whose profile lists credentials
- **THEN** the app pushes them as `fleet creds push <machine>` does and shows `credentials on <machine>: pushed …` or `unchanged`
