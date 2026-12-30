## ADDED Requirements

### Requirement: Free stale published ports on a full machine
When publishing a port of a cloud machine fails because the machine holds the most published
ports its provider allows, fleet SHALL unpublish every published port that no process on the
machine listens on, except the port being opened and the ports of the machine's own app, and
publish once more. Any other refusal, such as a rate limit, SHALL unpublish nothing. It SHALL
unpublish nothing when it cannot read the published ports or which ports listen, and then
report the original refusal together with the reason. A port that cannot be unpublished SHALL
NOT stop the others, and a port already unpublished counts as freed. It SHALL report that every
published port is in use when none is stale.

#### Scenario: Plan page on a full box
- **WHEN** `instabox-1` has 16 published ports, 11 of them for agents that are gone, and the
  user opens a plan page on it
- **THEN** fleet unpublishes the 11 stale ports, publishes the plan page's port and opens it

#### Scenario: One unpublish fails
- **WHEN** a box is full, one stale port was already unpublished by another client and another
  cannot be unpublished
- **THEN** fleet unpublishes the other stale ports and publishes the plan page's port

#### Scenario: Rate limited
- **WHEN** publishing a port is refused with 429 for any reason other than the port limit
- **THEN** fleet unpublishes nothing and reports the refusal

#### Scenario: The port list cannot be read
- **WHEN** a box is full and its port list is missing or in an unknown shape
- **THEN** fleet unpublishes nothing and reports the port-limit refusal and the reason

#### Scenario: Every published port is in use
- **WHEN** all 16 published ports of a box still listen and the user opens another plan page
- **THEN** fleet unpublishes nothing and says every published port on the box is in use
