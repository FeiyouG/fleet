## REMOVED Requirements

### Requirement: Shared view settings
**Reason**: One client's filter changed every client's view. View settings are client state.
**Migration**: Each client seeds its own store from `views.json` once; project pins and order
are imported into the registry ("Project order is fleet state").

## ADDED Requirements

### Requirement: Client-owned view settings
Group, sort, status filter, folded sections, the project, machine and task scopes, the text
filter, the selection and the current tab SHALL belong to the client that shows them. A change
to any of them MUST NOT be sent to the server or written to fleet's data, and MUST NOT change
what another client shows. A client MAY remember them across restarts in its own store: the
TUI in `<state dir>/tui.json` (written atomically, read at start), the desktop app in its web
storage. When a client's store is missing and `<data dir>/views.json` exists, the client SHALL
seed its settings from it once; fleet MUST NOT write `views.json`. A store that does not parse
SHALL be reported, the defaults used (group by project, sort by status, no filter), and the
store MUST NOT be written over until the user changes a setting.

#### Scenario: Filter in the app, the TUI is unchanged
- **WHEN** the TUI and the app are both open and the user filters Agents to "working" in the app
- **THEN** the TUI keeps showing every agent and its header shows no status filter

#### Scenario: The TUI remembers its own view
- **WHEN** the user groups Tasks by status in the TUI, quits and starts it again
- **THEN** Tasks are grouped by status, and the desktop app still groups by project

#### Scenario: Upgrading
- **WHEN** `views.json` groups Agents by machine and neither client has its own store yet
- **THEN** both clients open with Agents grouped by machine, and `views.json` is never modified

### Requirement: Project order is fleet state
Project pins and the user's project order SHALL be stored in the registry and served by the
server as the `projects` list. They SHALL change only through an explicit pin or move by the
user (`PATCH /v1/projects/{name}`), and every client SHALL show the result after its next
fetch of `projects`. When the registry has no project order and `views.json` has a `projects`
block, it SHALL be imported once.

#### Scenario: Pin in the app, see it in the TUI
- **WHEN** the user pins `monid` in the desktop app while the TUI is open
- **THEN** within one tick the TUI shows `monid` first, marked ★

#### Scenario: Pin from 0.4
- **WHEN** `views.json` pins `monid` and the registry has no project order
- **THEN** after the upgrade `GET /v1/projects` lists `monid` as pinned

## MODIFIED Requirements

### Requirement: TUI keys
In the TUI, `S` SHALL cycle the sort, `]s` and `[s` SHALL cycle the status filter forward and
back (all, needs you, working, idle, ready, failed, merged), `]t` and `[t` SHALL cycle the task
scope through the open tasks in the current project scope and back to all, and the leader
submenu `view` (shipped `Space v`) SHALL offer group (`g`), status filter (`s`), pin (`p`),
move project up and down (`K`, `J`), reset (`r`) and a filter picker (`f`) listing projects,
tasks, machines and statuses, narrowed as the user types; choosing an entry sets that scope,
and choosing "all" under a kind clears it. A project or machine scope that excludes the scoped
task SHALL clear the task scope.
After any of them the cursor SHALL stay on the row it was on, or on the last row when that row
is filtered out. A cross-tab jump (`g a`, `g w`, `g v`) SHALL show the target's section for the
session without changing the saved folds. The header SHALL show the group, the sort, and every
active filter and scope (status, project, task, machine) with the key that changes it.

#### Scenario: Jump to another tab
- **WHEN** project `monid` is folded in Tasks and the user presses `g w` on a monid agent
- **THEN** the monid section shows with the cursor on the task, the other sections stay folded, and the saved folds are unchanged

#### Scenario: The cursor follows its row
- **WHEN** projects read a, b, c, the cursor is on b, and the user presses `Space v J` twice
- **THEN** the order is a, c, b and the cursor stays on b

#### Scenario: Cycle grouping
- **WHEN** the user presses `Space v g` on the Tasks tab
- **THEN** the sections change from projects to statuses and the header reads `group: status`

#### Scenario: Cycle the status filter
- **WHEN** the user presses `]s` twice on the Agents tab
- **THEN** only working agents show and the header reads `status: working ]s`

#### Scenario: Scope to one task
- **WHEN** the project scope is `fleet` and the user presses `]t`
- **THEN** only the first open task of `fleet` and its agents and terminals show, and the header reads `task: <name> ]t`

#### Scenario: Filter picker
- **WHEN** the user presses `Space v f` on the Agents tab, types `lap` and picks machine `laptop`
- **THEN** only agents on `laptop` show and the header reads `machine: laptop`
