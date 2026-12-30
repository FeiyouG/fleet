## 1. Attach to a stopped agent's workspace

- [x] 1.1 `hosts::local_target`, used by `attach_command`
- [x] 1.2 TUI task and workspace rows fall back to the workspace's host session
- [x] 1.3 TUI says the session is gone, with the restart command, when it no longer exists
- [x] 1.4 Test: stopped agent rows in both layouts, no agent, and a cloud workspace
- [x] 1.5 `attach_command` checks the local session, so `Enter` on task and workspace rows
  (`attach_address`) and `fleet attach` name the restart too
- [x] 1.6 A row on another machine is never called gone nor offered a restart
- [x] 1.7 Tests: the restart address and the status line; e2e-close attaches, kills the
  session, attaches (refused, naming the restart), restarts, attaches again

## 2. Restart in a new two-pane session

- [x] 2.1 `spawn` adds pane `1.1` when it makes a new two-pane session for the agent
- [x] 2.2 Test: new session, then the split, then the command in `1.1`; windows layout unchanged
