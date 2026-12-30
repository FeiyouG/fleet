## Why

Opening an agent's plan page or chat on an InstaBox machine publishes the agent's port as a
private link (`POST /v1/machines/{id}/ports`). A box holds at most 16 published ports, and a
publication stays until it is unpublished, but each agent run and each plan page listens on
a new random port. Fleet never unpublished anything, so after a few days of agents the box
was full and every new plan page failed with 429 `The sandbox already has 16 published
ports`. On instabox-1 (Dec 15 2026) 11 of the 16 published ports had no process behind them.

## What Changes

- When publishing a port gets the port-limit 429, fleet lists the box's published ports, asks
  the box which ports listen (`ss -ltnH`), unpublishes every published port nothing listens on
  (never the one being opened, nor the machine app's ports), and publishes once more. The
  limit's code, `quota_exceeded`, is shared with other limits and 429 is also plain rate
  limiting, so the limit is told apart by its message (`… published ports`); any other 429 is
  returned as is.
- A port that cannot be unpublished is skipped; one already gone (404) counts as freed.
- When none is stale, the error says every published port is still in use.
- When the box cannot say what listens, or the port list has an unknown shape, nothing is
  unpublished and the error keeps the original 429 text.
- The port list's shape (`{"enabled": …, "ports": [{"port": …, "access": …}]}`) was checked
  read-only against the live API on Dec 29 2026.
- Links the user published (`fleet machine url`) whose port has nothing listening are freed
  too; the README says so.

## Capabilities

### New Capabilities
- none

### Modified Capabilities
- `machines`: published ports of a cloud machine are freed when the box is full.

## Impact

- `crates/fleet-core/src/machines/adapters/instabox/{mod.rs,api.rs,tests.rs}`.
- No config, registry or API change. The normal path (box not full) makes no extra call.
