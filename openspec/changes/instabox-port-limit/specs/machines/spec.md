## ADDED Requirements

### Requirement: Free stale published ports on a full machine
When publishing a port of a cloud machine fails because the machine holds the most published
ports its provider allows, fleet SHALL unpublish every published port that no process on the
machine listens on, except the port being opened, and publish once more. It SHALL unpublish
nothing when it cannot read which ports listen, and SHALL report that every published port is
in use when none is stale.

#### Scenario: Plan page on a full box
- **WHEN** `instabox-1` has 16 published ports, 11 of them for agents that are gone, and the
  user opens a plan page on it
- **THEN** fleet unpublishes the 11 stale ports, publishes the plan page's port and opens it

#### Scenario: Every published port is in use
- **WHEN** all 16 published ports of a box still listen and the user opens another plan page
- **THEN** fleet unpublishes nothing and says every published port on the box is in use
