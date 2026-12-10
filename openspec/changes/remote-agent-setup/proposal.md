## Why

The first review started on an InstaBox machine failed with `402 Payment Required … not enough
GitLab Credits`. The machine was a bare template: opencode there had no Anthropic login
plugin, so `--model anthropic/claude-opus-5-5` was quietly replaced by GitLab Duo (opencode
found the pushed `GITLAB_TOKEN`), and the agent asked GitLab for credits. The review skills
named in the prompt did not exist on the machine either: fleet links skills into the
harness's folder on the laptop only, and a snapshot copied the links, not the files they
point at.

A cloud agent should start like a laptop one or not at all, with a reason that says what to fix.

## What Changes

- **Pushed opencode logins work.** `strip_refresh` emptied nothing, it deleted the `refresh`
  key, and opencode drops an OAuth login without that key. Every Anthropic and OpenAI login
  fleet pushed was therefore ignored on the machine: the actual cause of the Duo fallback.
  The key now stays with an empty value (edits the open `portable-credentials` change).

- **Skills reach the machine.** Starting a workspace on a cloud machine copies each of the
  task's skill folders (symlinks resolved, `.git`/`node_modules` left out) into the harness's
  first skill folder under the machine's home (`~/.config/opencode/skills/<name>`), every
  start, so an edited skill is current. A skill that fails to copy is logged and not named,
  as on the laptop.
- **The model is checked on the machine.** Before an opencode agent starts on a cloud
  machine with a model set, fleet lists `opencode models` there; a model it does not offer
  stops the start with the providers it does offer and how to give it the login and plugin.
  A listing that fails is logged and not checked, as on the laptop.
- **Snapshots carry a working agent config.** `fleet machine snapshot` copies
  `~/.config/opencode` and `~/.agents/skills` with symlinks resolved; plugins given as a
  path on the laptop are left out of the machine's `opencode.json` (logged), and MCP servers
  the template defines are kept unless yours names the same server.

- **Snapshots can clone private repos.** The build machine gets the profile's credentials
  before the clone and loses them (values, symlinks; a kept `*.fleet-bak` comes back) before
  the snapshot is saved. This edits the open `portable-credentials` change, whose
  requirement said a snapshot never pushes.

- **InstaBox snapshots are waited for and found by name.** A snapshot's `status` is read
  (fleet read a `state` field InstaBox does not send and took the snapshot as ready at once, so
  the build machine was deleted mid-save and the snapshot failed); a profile's
  `snapshot = "<name>"` resolves to the newest ready snapshot of that name (the create API
  takes ids), and a failed one is named in the error.

- **Each cloud agent gets its own plan port.** A machine's exec comes in over ssh, so
  Plannotator sees `SSH_CONNECTION`, runs in its remote mode and serves every plan on port
  19432: the second agent's plan could not start. Cloud agents start with
  `PLANNOTATOR_PORT=0` (any free port); the publisher already finds a plan's port per process.
- **The state publisher really starts.** `configure_fleet` checked `pgrep -f` from a script that
  itself names the command, so it always matched and never started the publisher; it uses a pid
  file now. `prepare` installs `lsof`, which the publisher needs to see a waiting plan.
- **A refused model leaves nothing behind.** The check runs before the worktree and host are made.

## Impact

- `crates/fleet-core/src/machines/remote.rs`: `tar_folder`, `unpack_folder`, `ship_skills`,
  `home_relative`, `opencode_models`, `missing_model`, `machine_opencode_config`.
- `crates/fleet-core/src/credentials/layout.rs`: `remove_script` (values, links, git helpers); `delivery.rs`: `remove_all`.
- `crates/fleet-core/src/cmd/task.rs` (`launch_line`), `cmd/machine.rs` (`build_snapshot`).
- README (Machines), spec `machines`.
