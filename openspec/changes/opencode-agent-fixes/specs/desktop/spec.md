## ADDED Requirements

### Requirement: Agent mode shown
The desktop SHALL show an agent's mode (opencode's agent: `build`, `plan` or a custom one)
as a chip in the Workspaces tab, next to the chat's status and on the workspace's row: plan in
violet, build in green, any other mode neutral.

#### Scenario: Plan agent
- **WHEN** an opencode agent's last message used the plan agent
- **THEN** its Workspaces tab shows a violet "plan" chip
