# views Specification

## Purpose
How a list of tasks, agents or reviews is grouped, sorted, filtered and folded, with one set
of settings shared by the TUI and the desktop app.

## Requirements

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
the desktop app alike. A write MUST re-read the file and change only what the user changed,
so one frontend never writes back its old copy of another's changes, and MUST replace the
file atomically. A frontend SHALL pick up the other's writes (the TUI within one snapshot,
the app when its window comes to the front). A missing file SHALL give the defaults (group by
project, sort by status, no filter, config order). A file that does not parse SHALL be
reported and MUST NOT be written over. Unknown fields MUST be ignored, and an unknown value
SHALL reset only its own field.

#### Scenario: Pin in the app, see it in the TUI
- **WHEN** the user pins a project in the desktop app and opens the TUI
- **THEN** the TUI shows that project first, marked ★

#### Scenario: Both open
- **WHEN** the TUI and the app are both open, the user pins a project in the app, then presses `S` in the TUI
- **THEN** the project stays pinned and the TUI's sort changes

#### Scenario: Broken file
- **WHEN** `views.json` holds invalid JSON and the user changes the sort
- **THEN** the change applies on screen, the error is shown, and the file is left as it was

### Requirement: TUI keys
In the TUI, `S` SHALL cycle the sort, and the leader submenu `view` (shipped `Space v`) SHALL
offer group (`g`), status filter (`s`), pin (`p`), move project up and down (`K`, `J`) and
reset (`r`). After any of them the cursor SHALL stay on the row it was on, or on the last row
when that row is filtered out. A cross-tab jump (`g a`, `g w`, `g v`) SHALL show the target's
section for the session without changing the saved folds. The header SHALL show the group,
the sort and the status filter.

#### Scenario: Jump to another tab
- **WHEN** project `monid` is folded in Worktrees and the user presses `g w` on a monid agent
- **THEN** the monid section shows with the cursor on the worktree, the other sections stay folded, and `views.json` is unchanged

#### Scenario: The cursor follows its row
- **WHEN** projects read a, b, c, the cursor is on b, and the user presses `Space v J` twice
- **THEN** the order is a, c, b and the cursor stays on b

#### Scenario: Cycle grouping
- **WHEN** the user presses `Space v g` on the Worktrees tab
- **THEN** the sections change from projects to statuses and the header reads `group: status`
