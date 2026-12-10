## ADDED Requirements

### Requirement: Rename keeps a running agent's folder
A rename SHALL NOT move a workspace folder while an agent runs in it (a program other than a
shell in the workspace's agent window). The new name SHALL instead be a symlink to the
folder, and the branch, host session and record SHALL be renamed as usual. The next start of
the agent in that workspace SHALL first move the folder to the new name and leave a symlink
at the old one. Closing the workspace SHALL remove the folder and every symlink of it,
whether or not the folder moved.

#### Scenario: The agent renames its own task
- **WHEN** an opencode agent runs `fleet task rename wip-b3x8 fix-a` in its workspace
- **THEN** `wip-b3x8` stays the folder, `fix-a` is a symlink to it, and the agent's next permission prompt can be answered in its TUI

#### Scenario: Restart after the rename
- **WHEN** the agent of `fix-a` is restarted
- **THEN** `fix-a` is the folder, `wip-b3x8` is a symlink to it, and the agent runs in `fix-a`

#### Scenario: Close before a restart
- **WHEN** `fix-a` is closed while `wip-b3x8` is still the folder
- **THEN** the folder, both names and the branch are gone
