## Why

Two launch failures seen on 2026-12-31, four starts refused in one day:

- **`unknown mode plan (available: build)`.** Before it starts an opencode agent, fleet asks
  `opencode agent list` which modes exist. That command prints about 160 KB (a permission list
  under every agent), and opencode 1.18.35 exits before it has written all of it into a pipe:
  reads stopped at 64 KiB multiples or mid-list, before `plan`. fleet parsed the short list,
  cached it for five minutes, and refused every start in plan mode, the configured default.
  Written to a file, the output is whole every time. With the shipped 0.4.0 binary, 1 of 10
  fresh lookups in monid-services listed only `build`.
- **`review-349 is already an open task`.** A review task is named `review-<number>`, and the
  number is unique only within one project. A parked review of monid-services MR !349 blocked a
  review of monid PR #349, a different review in another project.

## What Changes

- opencode discovery reads each command's output from a temporary file, not a pipe.
- `opencode agent list` output that carries permission lists but does not end with the
  closing `]` is cut off: discovery fails instead of returning a shorter list. A failed
  discovery is not cached and the start goes ahead unchecked, as before.
- A new review task takes `review-<id>`, or `review-<project>-<id>` when an open task already
  has that name (then `-2`, `-3`, …). A review that already has a task still re-reviews it.

## Capabilities

### Modified Capabilities
- `agents`: mode and model discovery for opencode.
- `tasks`: names of review tasks.

## Impact

`crates/fleet-core/src/agents/adapters/opencode/choices.rs` (`run`, `parse_agent_list`),
`crates/fleet-core/src/cmd/review.rs` (`review_task_name`), `tempfile` becomes a dependency of
`fleet-core`; README. No API or config change.
