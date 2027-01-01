## ADDED Requirements

### Requirement: opencode modes are discovered from whole output
fleet SHALL read the output of every opencode discovery command (`models`, `agent list`,
`debug …`) in full, whatever its length, and SHALL NOT read it through a pipe. When the output
of `opencode agent list` lists permissions under its agents but does not end with a closing
`]`, the output SHALL be treated as cut off: discovery SHALL fail, SHALL NOT be cached, and a
start SHALL go ahead without the mode and model check, reporting that it could not check.
A discovery that lists a shorter set of modes than opencode offers SHALL never be used to
refuse a start.

#### Scenario: Long agent list
- **WHEN** `opencode agent list` prints 160 KB ending with `plan (primary)` and its permission list
- **THEN** discovery lists `build` and `plan`, and a start in plan mode goes ahead

#### Scenario: Cut-off output
- **WHEN** the output of `opencode agent list` stops inside the permission list of `explore`, before `plan`
- **THEN** discovery fails, nothing is cached, and the start in plan mode goes ahead unchecked instead of failing with `unknown mode plan`

#### Scenario: Agent list without permission lists
- **WHEN** `opencode agent list` prints only `build (primary)` and `plan (primary)`
- **THEN** discovery lists `build` and `plan`
