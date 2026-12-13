## ADDED Requirements

### Requirement: Prompts of subagents
For opencode, the chat SHALL show every open permission prompt and question of the agent's
process, including those raised by its subagents, and answering one in the chat SHALL answer
it in opencode. A prompt asked or answered in any session of the process SHALL update the
open chat.

#### Scenario: A subagent asks
- **WHEN** an opencode agent's explore subagent asks to read a folder outside the workspace
- **THEN** the agent's chat shows the permission card, and "Allow once" lets the subagent go on
