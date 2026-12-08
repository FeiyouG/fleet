## ADDED Requirements

### Requirement: Agent port
A harness that serves on a port (opencode's `--port`) SHALL be started on a port no other
process listens on. On every start and restart fleet SHALL check the agent's recorded port: a
free port is used; a port held by a process of this agent (its working directory is the
workspace and its command is the agent's harness) SHALL have that process stopped (TERM, then
KILL after 5 seconds) before the launch; a port held by anything else SHALL be replaced by a
fresh free port, which is recorded on the agent. Restart MUST wait for the previous run to
exit before launching the new one, and MUST fail with a message naming the process when it
has not exited 5 seconds after being stopped.

#### Scenario: Stale opencode on the port
- **WHEN** a leftover opencode of `fix-a/opencode` still listens on the agent's port 64380 and the user restarts the agent
- **THEN** fleet stops the leftover, the new opencode starts on 64380 and draws its TUI

#### Scenario: Port taken by something else
- **WHEN** another program listens on the agent's recorded port and the user restarts the agent
- **THEN** the agent starts on a fresh port, and `fleet show fix-a/opencode` shows the new port
