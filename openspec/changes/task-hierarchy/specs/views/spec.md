## MODIFIED Requirements

### Requirement: Organise a view
Every view that lists tasks, agents or reviews SHALL be groupable by project, status, machine
or not at all; sortable by status (needs-you first), updated, created (newest first) or name;
and filterable to one status (needs you, working, idle, ready, failed, merged). Grouped by
project, sections SHALL follow the project order: pinned projects first, then the order the
user set, then config order; rows of no configured project go to a last section, "outside
projects". A project scope SHALL drop the project level. Folded sections SHALL stay folded.
The Tasks view takes the settings saved for the Worktrees view when it has none of its own.

#### Scenario: Group by status, sort by created
- **WHEN** the user groups Tasks by status and sorts by created
- **THEN** sections read NEEDS YOU, WORKING, IDLE, READY, FAILED, MERGED (empty ones hidden) and each lists its newest task first

#### Scenario: Pin a project
- **WHEN** the user pins project `monid`, configured after `fleet`
- **THEN** `monid` is the first section in every view

#### Scenario: Settings from 0.3
- **WHEN** `views.json` has `worktrees` settings and no `tasks` settings
- **THEN** the Tasks view opens with the Worktrees settings
