## ADDED Requirements

### Requirement: Review task names across projects
A new review task SHALL be named `review-<id>`. When an open task already has that name, it
SHALL be named `review-<project>-<id>` (the project name lowercased, characters not allowed in
a task name replaced by `-`), then `review-<project>-<id>-2`, `-3`, …, the first name no open
task has. A review that already has an open task, parked or not, SHALL keep using that task.

#### Scenario: Same number in two projects
- **WHEN** `review-349` is a parked review of monid-services MR !349 and the user runs `fleet review start 349` in the monid project, whose PR #349 has no task
- **THEN** a new task `review-monid-349` reviews PR #349, and `review-349` is unchanged

#### Scenario: Same review again
- **WHEN** `review-349` is a parked review of monid-services MR !349 and the user runs `fleet review start 349` in monid-services
- **THEN** `review-349` gets a new review workspace and no second task is created
