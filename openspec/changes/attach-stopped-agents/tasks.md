## 1. Attach to a stopped agent's workspace

- [x] 1.1 `hosts::local_target`, used by `attach_command`
- [x] 1.2 TUI task and workspace rows fall back to the workspace's host session
- [x] 1.3 TUI says the session is gone, with the restart command, when it no longer exists
- [x] 1.4 Test: stopped agent rows in both layouts, no agent, and a cloud workspace

## 2. Restart in a new two-pane session

- [x] 2.1 `spawn` adds pane `1.1` when it makes a new two-pane session for the agent
- [x] 2.2 Test: new session, then the split, then the command in `1.1`; windows layout unchanged
