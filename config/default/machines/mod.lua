-- Machines: the computers agents run on. A machine profile is YOUR named recipe for one,
-- built on a provider (an adapter built into fleet): `local` (this computer) or `instabox`
-- (cloud machines, https://instabox.sh). `defaults.machine` and `tasks.<name>.machine` pick a
-- profile; `fleet task <name> --machine <profile>` overrides it.
--
--   machines = {
--     instabox = {
--       provider = "instabox",
--       api_key = "instabox",                      -- API key from credentials.instabox
--                                                  -- (unset: $INSTABOX_API_KEY, see api_key_env)
--       snapshot = "fleet-monid-services",         -- or template = "agent-browser"
--       size = { vcpus = 4, mem_mib = 8192 },
--       per_task = true,                           -- one machine per task (false: one shared by all)
--       idle_min = 30, max_run_min = -1,           -- pause after idle; -1 = no run cap
--       credentials = { "gitlab", "opencode" },    -- pushed by fleet (see credentials/mod.lua)
--       -- secrets = { "ANTHROPIC_API_KEY" },      -- optional: InstaBox proxy secrets (names); a name
--                                                  -- a credential also exports is refused
--       files = { [".local/share/opencode/auth.json"] = "OPENCODE_AUTH" },  -- optional: InstaBox file secrets
--       workdir = "/data/home/src",                -- where repos and worktrees live
--     },
--   },
return {
  laptop = { provider = "local" },
}
