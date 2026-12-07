return {
  agent = nil,                      -- the agent (agents.<name>) new tasks use; unset = the first of opencode, claude, codex on PATH
  preset = "start",                 -- the preset `fleet new "…"` uses when none is named
  machine = "laptop",               -- the machine profile (machines.<name>) new tasks run on
  mode = "plan",                    -- plan (read-only) | build (edits; the harness asks before risky steps) | yolo (no prompts)
  terminal = nil,                   -- command typed into term-1 of every new workspace; nil = bare shell (was left_pane)
  notify = true,                    -- macOS banner when an agent starts waiting for you / fails / is ready
  refresh_secs = 5,                 -- snapshot interval while a client (the TUI) is attached; see server.unattached_refresh_secs
  review_ttl_secs = 60,             -- how long the MR/PR list is cached before asking gh/glab again
  system = read("system.md"),       -- fleet's system text, sent first to every agent (placeholders: see README)
  brief = read("brief.md"),         -- the task brief every agent of a project task gets after it (lines with an empty placeholder are dropped)
  brief_review = read("brief_review.md"), -- the same for a review task
}
