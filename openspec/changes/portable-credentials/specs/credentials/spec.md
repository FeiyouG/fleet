## Purpose

Define credentials once, in fleet's own terms, and deliver them to any machine of any
provider the same way, so agents run on the laptop or any cloud machine without per-vendor
secret setup.

## ADDED Requirements

### Requirement: Credential definitions
The config SHALL accept a top-level table `credentials` mapping a name to a definition. A
name MUST start with a letter or digit, continue with `[A-Za-z0-9_.-]`, not contain `.new-` and
not be `env.sh` (it becomes a file name next to fleet's own files). A definition MUST have
exactly one source: `cmd` (a shell command whose stdout, without its trailing newline, is the
value; it MUST finish within 30 s), `file` (a path on the computer fleet runs on, `~` expanded)
or `from_env` (a variable in fleet's environment). A definition MAY have targets: `env` (a
valid shell variable name), `path` (a path relative to the machine's home) and `git` (a host
or a list of hosts, without scheme or path), and the option `git_user` (only with `git`). A
`file` source under the home directory and without any target SHALL default `path` to the same
home-relative path. `strip_refresh = true` SHALL empty every string value under an object key named `refresh`,
`refresh_token`, `refreshToken` or `refresh-token` (case-insensitive) in a JSON value, keeping
the key (opencode ignores an OAuth login without `refresh`), and SHALL remove such a key whose
value is not a string; a value that is not JSON is delivered unchanged. Violations MUST be fatal config errors naming
the credential.

#### Scenario: An opencode login on a machine
- **WHEN** `credentials.opencode = { file = "~/.local/share/opencode/auth.json", strip_refresh = true }` holds `{"anthropic":{"type":"oauth","access":"a","refresh":"r","expires":1}}`
- **THEN** the machine gets `{"anthropic":{"type":"oauth","access":"a","refresh":"","expires":1}}` and opencode there offers the `anthropic` models

#### Scenario: Two sources
- **WHEN** `credentials.gitlab = { cmd = "x", from_env = "Y", env = "T" }`
- **THEN** loading the config fails with `credentials.gitlab: exactly one of cmd, file, from_env`

#### Scenario: Default path for a login file
- **WHEN** `credentials.opencode = { file = "~/.local/share/opencode/auth.json" }`
- **THEN** its target is the file `.local/share/opencode/auth.json` in the machine's home

#### Scenario: A git host
- **WHEN** `credentials.gitlab = { cmd = "x", git = "https://GitLab.example.com/" }`
- **THEN** its git target is `gitlab.example.com`

### Requirement: Machine profiles list credentials by name
A machine profile SHALL accept `credentials = { "<name>", … }`. Each name MUST be defined
under `credentials` and MUST have at least one target, else loading fails naming the profile
and the credential. Loading MUST fail when, within one profile: a listed credential's `path` is
also a key of the profile's `files`; a listed credential's `env` is also in the profile's
`secrets` (the pushed value would replace the proxy's placeholder, so the agent would see the
token); or two listed credentials write the same `path`, export the same `env` or answer git
for the same host. A profile with provider `local` that lists credentials SHALL get a warning
that they are not pushed (the computer already has them).

#### Scenario: Same file from a credential and an InstaBox file secret
- **WHEN** `machines.instabox` lists `opencode` (path `.local/share/opencode/auth.json`) and has `files = { [".local/share/opencode/auth.json"] = "OPENCODE_AUTH" }`
- **THEN** loading fails with `machines.instabox: credential "opencode" and files both write ~/.local/share/opencode/auth.json; remove one (credentials replaces files)`

#### Scenario: A credential and a proxy secret on one variable
- **WHEN** `machines.instabox` lists `gitlab` (`env = "GITLAB_TOKEN"`) and has `secrets = { "GITLAB_TOKEN" }`
- **THEN** loading fails with `machines.instabox: credential "gitlab" exports $GITLAB_TOKEN, which is also a proxy secret in secrets; …`

#### Scenario: Unknown credential
- **WHEN** `machines.instabox.credentials = { "gitlub" }` and no `credentials.gitlub` exists
- **THEN** loading fails with `machines.instabox.credentials: "gitlub" is not defined`

### Requirement: The provider API key can be a credential
A machine profile SHALL accept `api_key = "<name>"` naming a defined credential (fatal when
undefined; a warning on a `local` profile). When set, the provider adapter SHALL read the key
from that credential's source on the first API call of the process and keep it in memory for
the whole process, shared by every adapter built for that credential; on an HTTP 401 it SHALL
forget it, read it once more and retry the call once. When unset, the key SHALL come from the
variable named by `api_key_env` as before. A profile that also lists its `api_key` credential
in `credentials` SHALL get a warning: every agent would hold the key to every machine of the
account.

#### Scenario: No export needed
- **WHEN** `machines.instabox.api_key = "instabox"`, `credentials.instabox = { cmd = "security find-generic-password -s fleet-instabox -w" }` and `INSTABOX_API_KEY` is unset
- **THEN** `fleet machine ls` lists the machines, running the command once

#### Scenario: Many adapters, one read
- **WHEN** the TUI lists machines every few seconds, building a new adapter each time
- **THEN** the `api_key` command runs once for the process

#### Scenario: Rotated key
- **WHEN** a running fleet process holds an old key and the provider answers 401
- **THEN** it reads the credential again and the retried call succeeds with the new key

### Requirement: Stores and sources are interfaces
Fleet SHALL read credential values only through a `CredentialStore` (list definitions, read
one value by name) whose `local` adapter uses one `CredentialSource` (adapters `cmd`, `file`,
`env`) per credential. A read SHALL return a lease: the value and, when the value is a JSON
login naming one (`expires`, `expires_at`, `expiresAt`, `expiry`; seconds or milliseconds),
when it stops working. A store MUST NOT cache values. Listing MUST NOT read any value. A value
MUST NOT appear in logs, errors, `Debug` output or JSON.

#### Scenario: A failing source
- **WHEN** the `cmd` of `gitlab` exits 1
- **THEN** reading fails with `credentials.gitlab: command failed (1): <its stderr>` and no value is printed

#### Scenario: A command that waits for a prompt
- **WHEN** the `cmd` of a credential has not finished after 30 s
- **THEN** reading fails with `command timed out after 30 s (does it wait for a prompt?)`

### Requirement: Provider-neutral delivery
Delivery SHALL use only the machine interface (`exec`, `write_file`). It SHALL write each
value to `/dev/shm/fleet/creds/<name>` (directory 0700, files 0600), write
`/dev/shm/fleet/creds/env.sh` exporting each `env` target by reading its file (never
containing a value), make each `path` target a symlink to the value file (keeping an
existing regular file once as `<path>.fleet-bak`; a later regular file there is removed), add
for each `git` host a git credential helper that answers with the value file read on every
call, add one guarded line sourcing `env.sh` to `~/.profile` and `~/.bashrc`, and record a
digest of the names, targets and values plus the state of the installed files, links and
helpers. When the machine holds the same digest and its files, links and helpers are still as
installed, delivery MUST NOT write anything; otherwise it MUST install again. A value MUST NOT
be passed in an `exec` argv. A credential dropped from the profile SHALL lose its value file,
symlink and git helper. Variable-based git helpers set up by `prepare` SHALL source `env.sh` on
every call and SHALL NOT be added for a host a credential's `git` target already serves.

#### Scenario: Unchanged values
- **WHEN** a machine already holds the current digest and nothing on it changed
- **THEN** a push makes exactly one `exec` call and reports `unchanged`

#### Scenario: A tool rewrote a pushed file
- **WHEN** a program on the machine edits a pushed login file or replaces its symlink with a regular file
- **THEN** the next push installs again instead of reporting `unchanged`

#### Scenario: Rotated token
- **WHEN** the GitLab token changes on the laptop and fleet pushes again
- **THEN** the next `git fetch` in a running agent's worktree uses the new token without restarting the agent

### Requirement: When credentials are pushed
Starting a task, a review or a new workspace on a cloud machine SHALL read the profile's credentials before the
machine is acquired and deliver them after it is acquired and before the project is cloned;
a failure MUST stop the start with the credential's error, and a read failure MUST stop it
before any machine is created. Attaching to a workspace on a cloud machine SHALL wake the machine and push them first; a failure
there MUST be a warning and the attach MUST continue. While a fleet server runs it SHALL, every
`server.credentials_secs` (default 300; 0 = never), read the credentials of each running cloud
machine whose profile lists some (once per profile per pass), check each such machine with
one command, and deliver where the machine does not hold these values intact, including when
another fleet process (an older build of the app or TUI) overwrote them; it MUST NOT wake a paused
machine, and each failure SHALL appear in the snapshot's warnings until the next pass. This
loop is separate from the snapshot refresh: it learns which machines run from the provider's
machine list only, and runs commands on a machine only to check and deliver credentials, so the
snapshot refresh still never runs a command inside a machine (machines, "Remote agent state
without waking"). Two pushes to one machine at the same time (the loop and an attach) MUST
NOT break each other: each uploads under its own names, an install never removes another
push's pending uploads younger than 10 minutes, and the later install is what stays. `fleet
machine snapshot` SHALL read them before the build machine is created and deliver them
before the clone (a private repo needs the forge token), and SHALL remove every delivered
value, symlink and git helper before the snapshot is saved, so a snapshot never holds
credentials.

#### Scenario: Start
- **WHEN** `fleet new "fix a" --name fix-a --machine instabox` runs with `credentials = { "gitlab" }`
- **THEN** the progress shows `credentials on instabox-fix-a: pushed gitlab` before `prepare instabox-fix-a`

#### Scenario: Broken credential
- **WHEN** the `cmd` of a listed credential fails
- **THEN** the start fails with `credentials.<name>: command failed …` and no machine is created

#### Scenario: An older build overwrites the login
- **WHEN** an app built before this rule pushes a login in another form to a running machine
- **THEN** the server's next pass finds the machine no longer holds its values and pushes them again

#### Scenario: Two pushes at once
- **WHEN** the loop pushes a renewed `opencode` login to a machine while the user attaches to it
- **THEN** both pushes succeed and the machine holds the later one

#### Scenario: A login renewed on the laptop
- **WHEN** opencode on the laptop renews `auth.json` while the TUI is open
- **THEN** within `server.credentials_secs` the running machines listing `opencode` get the new file, and a paused one gets it on its next attach

#### Scenario: Snapshot of a private repo
- **WHEN** `fleet machine snapshot instabox --project monid-services` runs with `credentials = { "gitlab" }`
- **THEN** the clone succeeds with the pushed token, and `/dev/shm/fleet/creds` and its symlinks and git helpers are gone before the snapshot is taken

### Requirement: Credential commands
`fleet creds ls [--json]` SHALL list every credential with its source kind and description
(the command, file path or variable name), its targets, the profiles that use it, whether it
resolves now and, for a login with an expiry, `expires in …` (marked `⚠` within 30 min) or
`expired … ago`, without printing any value. `fleet creds push [MACHINE]` SHALL push to the
named machine, or to every running machine fleet started, and print per machine `pushed`
(with the names), `unchanged`, or the error. In the TUI, the machine-row action `machine.creds`
(default `Space P`) SHALL do the same for the selected machine. `fleet creds sync` keeps its
current behaviour.

#### Scenario: List
- **WHEN** the user runs `fleet creds ls` and `glab` is not logged in
- **THEN** the `gitlab` line shows `cmd: glab config get token --host gitlab.com → $GITLAB_TOKEN` and `✕ command failed (1)`
