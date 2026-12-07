## Why

Agents should run anywhere: the laptop, an InstaBox machine, or any other cloud computer,
without the setup being tied to one vendor. Today a cloud machine only works after you
re-create every token by hand as an InstaBox secret (`machines.<p>.secrets` / `files`), and
moving to another provider means doing it all again. Credentials are the one piece of state
that still lives only on the laptop and only in vendor-specific shapes.

The goal is "configure once, run anywhere": credentials are defined once, in fleet's own
terms, and any machine of any provider receives them the same way. The same definitions must
later be able to come from a shared team store, so a new teammate can start without copying
tokens around.

## What Changes

- New **credentials** concept, defined once at the top level of the config:
  `credentials.<name> = { <source>, <targets>, strip_refresh }`.
  - Source (exactly one): `cmd` (a command's stdout), `file` (a file on this computer),
    `from_env` (a variable in fleet's environment).
  - Targets (one or more): `env = "VAR"` (a variable in every shell on the machine),
    `path = "home/relative/path"` (a file in the machine's home) and `git = "host"` (git over
    HTTPS to that host uses the token, `git_user` sets the user name). A `file` source under
    `~` defaults `path` to the same place.
  - `strip_refresh = true` removes OAuth refresh tokens from a JSON value, so only the
    laptop ever refreshes a login.
- Machine profiles list the credentials they get by name:
  `machines.<p>.credentials = { "gitlab", "opencode" }`.
- New `credentials` module with two interfaces: `CredentialSource` (where one value is read;
  adapters `cmd`, `file`, `env`) and `CredentialStore` (a set of named credentials; adapter
  `local`, built from the config). A shared team store is a later adapter of the same
  interface.
- Provider-neutral delivery through the machine interface (`exec` + `write_file`): values go
  to memory-only files under `/dev/shm/fleet/creds/` (directory 0700, files 0600), login
  files are symlinked to their usual path, variables are exported by an `env.sh` that every
  shell sources, and git's credential helper re-reads it on each call (a rotated token reaches
  running agents without a restart). A digest on the machine makes repeated pushes free.
- Pushed automatically when a task or review starts on a cloud machine (before the clone),
  when you attach, and every `server.credentials_secs` by the fleet server (only what changed,
  only to running machines); `fleet creds push [MACHINE]` pushes by hand, `fleet creds ls` lists
  each credential, its source and whether it resolves (never the value).
- Unchanged: `secrets`, `files`, `publish_key` and `fleet creds sync` (the InstaBox secret
  store) keep working; the new path does not need them.

## Capabilities

### New Capabilities
- `credentials`: credential definitions, sources, stores, delivery to machines, and the
  `fleet creds ls|push` commands.

### Modified Capabilities
- `tui-machines`: a machine row also offers "push credentials" (`Space P`).
- `desktop`: the machine screen also offers "Push credentials" on a running cloud machine.
- `machines` gains the `credentials` and `api_key` profile keys, specified in `credentials`.

## Impact

- `crates/fleet-core`: new `credentials/` module (interfaces, adapters, delivery); `config`
  gains `credentials` and `MachineDef.credentials`; `machines::remote::prepare` git helpers
  read `env.sh`; `cmd/start.rs`, `cmd/review.rs`, `cmd/remote_task.rs` push before use.
- `crates/fleet`: `fleet creds ls`, `fleet creds push`.
- `config/default/credentials/mod.lua` (new, empty with docs).
- README: "Credentials" section replaces the manual-secrets instructions as the default.
- No new dependencies. Local tasks are unaffected (the laptop already has its credentials).
