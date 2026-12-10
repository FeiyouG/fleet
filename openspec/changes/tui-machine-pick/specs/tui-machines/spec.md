## ADDED Requirements

### Requirement: Choosing the machine when starting from the TUI
The start popup SHALL have a `machine` field listing every machine profile, preselecting the
preset's own machine (`defaults.machine` when the preset names none), cycled with ← →, and SHALL
start on the chosen profile. Its preview line SHALL name the profile and the worktree path on
the machine when the profile is not `local`. Starting a review (a preset key on a review, the
review-start key, or Enter on a review with no agent) SHALL first ask which machine when more
than one profile exists, the preset's own preselected; with one profile it SHALL behave as before.

#### Scenario: A plan on InstaBox
- **WHEN** the user opens `Space t s`, tabs to `machine`, presses → to `instabox` and `C-s`
- **THEN** the task starts on a machine of profile `instabox` and the status names it

#### Scenario: A review on InstaBox
- **WHEN** profiles `laptop` and `instabox` exist and the user presses `Space t r` on `#7`
- **THEN** a "start review #7 on" list shows both, and Enter on `instabox` starts the review there
