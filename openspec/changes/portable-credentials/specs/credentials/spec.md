## Purpose

Define credentials once, in fleet's own terms, and deliver them to any machine of any
provider the same way, so agents run on the laptop or any cloud machine without per-vendor
secret setup.

## ADDED Requirements

### Requirement: Credential definitions
The config SHALL accept a top-level table `credentials` mapping a name to a definition. A
name MUST match `[A-Za-z0-9_.-]+`. A definition MUST have exactly one source: `cmd` (a shell
command whose stdout, without its trailing newline, is the value), `file` (a path on the
computer fleet runs on, `~` expanded) or `from_env` (a variable in fleet's environment). A
definition MUST have at least one target: `env` (a valid shell variable name) or `path` (a
path relative to the machine's home). A `file` source under the home directory and without
`env` or `path` SHALL default `path` to the same home-relative path. `strip_refresh = true`
SHALL remove every object key named `refresh`, `refresh_token`, `refreshToken` or
`refresh-token` (case-insensitive) from a JSON value; a value that is not JSON is delivered
unchanged. Violations MUST be fatal config errors naming the credential.

#### Scenario: Two sources
- **WHEN** `credentials.gitlab = { cmd = "x", from_env = "Y", env = "T" }`
- **THEN** loading the config fails with `credentials.gitlab: exactly one of cmd, file, from_env`

#### Scenario: Default path for a login file
- **WHEN** `credentials.opencode = { file = "~/.local/share/opencode/auth.json" }`
- **THEN** its target is the file `.local/share/opencode/auth.json` in the machine's home

### Requirement: Machine profiles list credentials by name
A machine profile SHALL accept `credentials = { "<name>", … }`. Each name MUST be defined
under `credentials`, else loading fails naming the profile and the missing credential. A
profile with provider `local` that lists credentials SHALL get a warning that they are not
pushed (the computer already has them).

#### Scenario: Unknown credential
- **WHEN** `machines.ibx.credentials = { "gitlub" }` and no `credentials.gitlub` exists
- **THEN** loading fails with `machines.ibx.credentials: "gitlub" is not defined`

### Requirement: Stores and sources are interfaces
Fleet SHALL read credential values only through a `CredentialStore` (list definitions, read
one value by name) whose `local` adapter uses one `CredentialSource` (adapters `cmd`, `file`,
`env`) per credential. Listing MUST NOT read any value. A value MUST NOT appear in logs,
errors, `Debug` output or JSON.

#### Scenario: A failing source
- **WHEN** the `cmd` of `gitlab` exits 1
- **THEN** reading fails with `credentials.gitlab: command failed (1): <its stderr>` and no value is printed

### Requirement: Provider-neutral delivery
Delivery SHALL use only the machine interface (`exec`, `write_file`). It SHALL write each
value to `/dev/shm/fleet/creds/<name>` (directory 0700, files 0600), write
`/dev/shm/fleet/creds/env.sh` exporting each `env` target by reading its file (never
containing a value), make each `path` target a symlink to the value file (keeping an
existing regular file once as `<path>.fleet-bak`), add one guarded line sourcing `env.sh` to
`~/.profile` and `~/.bashrc`, and store a digest of the names and values in
`/dev/shm/fleet/creds/.digest`. When the digest on the machine equals the new one, delivery
MUST NOT write anything. A value MUST NOT be passed in an `exec` argv. Git credential helpers
set up by `prepare` SHALL source `env.sh` on every call.

#### Scenario: Unchanged values
- **WHEN** a machine already holds the current digest
- **THEN** a push makes exactly one `exec` call and reports `unchanged`

#### Scenario: Rotated token
- **WHEN** the GitLab token changes on the laptop and fleet pushes again
- **THEN** the next `git fetch` in a running agent's worktree uses the new token without restarting the agent

### Requirement: When credentials are pushed
Starting a task or a review on a cloud machine SHALL read the profile's credentials before the
machine is acquired and deliver them after it is acquired and before the project is cloned;
a failure MUST stop the start with the credential's error, and a read failure MUST stop it
before any machine is created. Attaching to a remote task SHALL push them first; a failure there MUST be
a warning and the attach MUST continue. `fleet machine snapshot` MUST NOT push credentials.

#### Scenario: Start
- **WHEN** `fleet agent start fix-a --machine ibx` runs with `credentials = { "gitlab" }`
- **THEN** the progress shows `credentials: pushed gitlab to ibx-fix-a` before `prepare ibx-fix-a`

#### Scenario: Broken credential
- **WHEN** the `cmd` of a listed credential fails
- **THEN** the start fails with `credentials.<name>: command failed …` and no machine is created

### Requirement: Credential commands
`fleet creds ls [--json]` SHALL list every credential with its source kind and description
(the command, file path or variable name), its targets, the profiles that use it and whether
it resolves now, without printing any value. `fleet creds push [MACHINE]` SHALL push to the
named machine, or to every running machine fleet started, and print per machine `pushed`
(with the names), `unchanged`, or the error. `fleet creds sync` keeps its current behaviour.

#### Scenario: List
- **WHEN** the user runs `fleet creds ls` and `glab` is not logged in
- **THEN** the `gitlab` line shows `cmd: glab config get token --host gitlab.com → $GITLAB_TOKEN` and `✕ command failed (1)`
