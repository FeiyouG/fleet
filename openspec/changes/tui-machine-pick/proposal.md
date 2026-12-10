## Why

The TUI could only start on a preset's own machine, so a plan or a review on a cloud machine
(InstaBox) needed the CLI (`fleet new … --machine instabox`).

## What Changes

- The start popup (`Space t s` and project presets) gets a `machine` field next to `model`,
  listing every machine profile, the preset's own preselected, ← → to change. The preview line
  names the profile and the path on the machine for a cloud profile.
- Starting a review in the TUI (a preset key on a review, the review-start key, Enter on a
  review row) first asks which machine when more than one profile is configured. With only
  `laptop` nothing changes.

## Capabilities

### New Capabilities
- none

### Modified Capabilities
- `tui-machines`: choosing the machine when starting from the TUI.

## Impact

- `crates/fleet/src/tui/popups.rs` (start form field, review machine picker),
  `crates/fleet/src/tui/app.rs` (passes the machine to `fleet new` / review start).
- README (start popup). No server, API or config change.
