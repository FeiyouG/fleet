-- Every key fleet reacts to. Vim motions keep their Vim meaning. `Space` is the leader: it
-- opens a menu for the selected row (a task or workspace, an agent, a review, a session, a
-- machine) showing only what applies. On a task row the verbs mean what the CLI's do: stop
-- keeps everything, close removes (after its plan). Values under "leader menu" are the key AFTER Space; tasks are under
-- Space + tasks (default `Space t`) and each task's own `key` (see tasks/). An agent row is
-- also a worktree row: when both define the same key, the agent action wins there.
return {
  -- global
  quit = "q", help = "?", refresh = "r", ["refresh.reviews"] = "R", command = ":",
  filter = "/", ["find.next"] = "f", ["find.prev"] = "F", ["filter.project"] = "*",
  inspect = "i", open = "o", yank = "y", primary = "Enter", sort = "S",
  -- motion
  up = "k", down = "j", top = "g g", bottom = "G", ["page.up"] = "C-u", ["page.down"] = "C-d",
  collapse = "h", expand = "l", ["fold.all"] = "z c", ["unfold.all"] = "z o",
  -- tabs and go-to
  -- 0.4: Tasks is first, so the numbers moved (Agents was 1).
  ["tab.tasks"] = "1", ["tab.agents"] = "2", ["tab.machines"] = "3", ["tab.reviews"] = "4",
  ["tab.next"] = "Tab", ["tab.prev"] = "S-Tab",
  ["goto.agents"] = "g a", ["goto.machines"] = "g m", ["goto.task"] = "g t", ["goto.review"] = "g v",
  ["project.prev"] = "[ p", ["project.next"] = "] p",
  ["machine.prev"] = "[ m", ["machine.next"] = "] m", ["filter.machine"] = "M",
  ["status.prev"] = "[ s", ["status.next"] = "] s",
  ["task_scope.prev"] = "[ t", ["task_scope.next"] = "] t",
  -- leader
  leader = "Space", tasks = "t", view = "v",
  -- leader menu (key after Space), by row type
  ["agent.attach"] = "a", ["agent.send"] = "m", ["agent.stop"] = "s", ["agent.rename"] = "n",
  ["agent.open_plan"] = "p", ["agent.copy_plan"] = "y",
  ["worktree.shell"] = "S", ["worktree.close"] = "x", ["worktree.push"] = "u", ["worktree.pull"] = "U",
  ["worktree.open_review"] = "o", ["worktree.gc"] = "g", ["worktree.columns"] = "c",
  ["review.start"] = "r", ["review.open"] = "o", ["review.copy"] = "y", ["review.worktrees"] = "w",
  ["review.agents"] = "a", ["review.filter"] = "f",
  ["agent.diff"] = "d",
  ["task.add_agent"] = "A", ["task.restart"] = "R", ["task.model"] = "M", ["task.edit"] = "e",
  ["tmux.kill"] = "x", ["tmux.rename"] = "n",
  ["machine.shell"] = "S", ["machine.pause"] = "z", ["machine.resume"] = "r", ["machine.keep"] = "k",
  ["machine.idle"] = "i", ["machine.stop"] = "s", ["machine.delete"] = "D", ["machine.creds"] = "P",
  -- server (leader menu, every row): leave the TUI and keep the fleet server running (tmux: prefix d).
  -- `q` quits; `Space q` quits and keeps the server.
  detach = "q",
  -- view menu (key after Space v): how the current tab is organised; this TUI's own (saved in
  -- <state dir>/tui.json, never shared). Pins and project order are fleet's and every client
  -- shows them. `S` (sort) cycles status → updated → created → name.
  ["view.group"] = "g", ["view.status_filter"] = "s", ["view.pin"] = "p",
  ["view.project_up"] = "K", ["view.project_down"] = "J", ["view.reset"] = "r",
  ["view.filter"] = "f",
}
