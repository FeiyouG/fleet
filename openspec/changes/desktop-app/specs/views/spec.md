## ADDED Requirements

### Requirement: Organise a view
Every view that lists tasks or reviews SHALL be groupable by project, status, machine or not
at all; sortable by status (needs-you first), updated, created (newest first) or name; and
filterable to one status (needs you, working, idle, ready, failed, merged). Grouped by
project, sections SHALL follow the project order: pinned projects first, then the order the
user set, then config order; rows of no configured project go to a last section, "outside
projects". A project scope SHALL drop the project level. Folded sections SHALL stay folded.

#### Scenario: Group by status, sort by created
- **WHEN** the user groups Agents by status and sorts by created
- **THEN** sections read NEEDS YOU, WORKING, IDLE, READY, FAILED, MERGED (empty ones hidden) and each lists its newest task first

#### Scenario: Pin a project
- **WHEN** the user pins project `monid`, configured after `fleet`
- **THEN** `monid` is the first section in every view

### Requirement: Shared view settings
The settings SHALL be stored in `<data dir>/views.json` and read and written by the TUI and
the desktop app alike. Writes MUST replace the file atomically. A missing or unreadable file
SHALL give the defaults (group by project, sort by status, no filter, config order) and an
unreadable one SHALL be reported. Unknown fields MUST be ignored.

#### Scenario: Pin in the app, see it in the TUI
- **WHEN** the user pins a project in the desktop app and opens the TUI
- **THEN** the TUI shows that project first, marked ★

### Requirement: TUI keys
In the TUI, `S` SHALL cycle the sort, and the leader submenu `view` (shipped `Space v`) SHALL
offer group (`g`), status filter (`s`), pin (`p`), move project up and down (`K`, `J`) and
reset (`r`). The header SHALL show the group, the sort and the status filter.

#### Scenario: Cycle grouping
- **WHEN** the user presses `Space v g` on the Worktrees tab
- **THEN** the sections change from projects to statuses and the header reads `group: status`
