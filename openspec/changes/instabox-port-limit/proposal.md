## Why

Opening an agent's plan page or chat on an InstaBox machine publishes the agent's port as a
private link (`POST /v1/machines/{id}/ports`). A box holds at most 16 published ports, and a
publication stays until it is unpublished, but each agent run and each plan page listens on
a new random port. Fleet never unpublished anything, so after a few days of agents the box
was full and every new plan page failed with 429 `The sandbox already has 16 published
ports`. On instabox-1 (Dec 15 2026) 11 of the 16 published ports had no process behind them.

## What Changes

- When publishing a port gets 429, fleet lists the box's published ports, asks the box which
  ports listen (`ss -ltnH`), unpublishes every published port nothing listens on (never the
  one being opened), and publishes once more.
- When none is stale, the error says every published port is still in use.
- When the box cannot say what listens, nothing is unpublished.

## Capabilities

### New Capabilities
- none

### Modified Capabilities
- `machines`: published ports of a cloud machine are freed when the box is full.

## Impact

- `crates/fleet-core/src/machines/adapters/instabox/{mod.rs,api.rs,tests.rs}`.
- No config, registry or API change. The normal path (box not full) makes no extra call.
