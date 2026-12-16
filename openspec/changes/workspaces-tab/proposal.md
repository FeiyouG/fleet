## Why

A task's agents and terminals were split over two tabs. The Agents tab showed every agent
with its workspace's terminal pinned beside it, so a terminal nobody asked for took 44% of the
screen; the Terminals tab listed the same terminals again. The user wants one place per
workspace: the agent by default, a terminal only when they open one, and control over which
pane is large.

## What Changes

- The task screen's Agents and Terminals tabs become one **Workspaces** tab. It lists every
  workspace of the task: agents and workspaces of your own (terminal only).
- An agent's workspace shows only the agent (chat or harness). **Terminal** (`⌘T`) opens the
  workspace's terminal beside it (its running one, else a new one).
- The terminal pane can be enlarged (the agent hides), restored, hidden (the agent is
  enlarged; the terminal keeps running), given another terminal, or closed (it ends after a
  confirm, `⌘⌫`).
- A **New** menu adds an agent (the add-agent dialog, where the agent kind is picked) or a
  terminal in a new workspace of your own.
- Notifications and the palette open the Workspaces tab.
- Fleet core is unchanged: every workspace still starts with its `term-1`, which the app hides
  until asked.

This replaces the Agents and Terminals parts of the task-ui requirement "Plan, Agents,
Terminals, Changes and Review tabs" in the open `task-hierarchy` change.

## Capabilities

### New Capabilities
- none

### Modified Capabilities
- `desktop`: one Workspaces tab with the agent by default and the terminal on request.

## Impact

- `apps/desktop/src/components/TaskDetail.tsx` (WorkspacesTab), `state.tsx` (focus pane),
  `App.tsx` (`⌘T`, `⌘⌫`), `CommandPalette.tsx`, `Dialogs.tsx`, `lib/notify.ts`.
- No server, CLI or TUI change.
