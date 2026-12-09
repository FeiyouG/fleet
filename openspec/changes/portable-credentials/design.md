# Design: portable credentials

Source: the request of 2026-12-06 ("run everything on the cloud … configure things once and
it just works … cloud agnostic … interfaces and adapters matter a lot"), and the deferred
design in `openspec/changes/add-remote-machines/design.md` Q7. The decisions below were made
by the implementing agent on the requester's instruction to use its best judgment; each one
names what would change it.

## Background (terms used below)

- **Credential.** One named secret fleet manages, e.g. `gitlab` (a GitLab token) or
  `opencode` (opencode's `auth.json`).
- **Source.** Where fleet reads a credential's value: a command, a file, or an environment
  variable. Adapter per kind.
- **Store.** A set of named credentials (definitions plus a way to read each value). Today one
  store: `local`, built from the config and read on the computer fleet runs on.
- **Target.** Where the value appears on a machine: an environment variable, a file, or both.
- **Delivery.** Putting values onto one machine through the machine interface, so every
  provider gets them the same way.

## Q1. Where do credentials live: a central fleet server, or the computer that starts the work?

The requester proposed two shapes and leaned towards the first:

1. **Central server.** A hosted fleet server; users log in, store their (and their team's)
   credentials there; every fleet, local or cloud, gets credentials from it.
2. **Local push.** Credentials stay on the computer you run fleet from; fleet pushes them to
   each cloud machine it starts.

A third shape is common in the industry:

3. **Proxy.** Machines never hold tokens; every outbound API call goes through a proxy that
   adds them (InstaBox's secret proxy, Daytona, a corporate egress gateway).

| | 1. Central server | 2. Local push | 3. Proxy |
|---|---|---|---|
| New teammate | logs in, works at once | sets up their own tokens | depends on who runs the proxy |
| Works with only a laptop | no (needs the server up and reachable) | yes | no |
| New infra | a hosted service, accounts, encryption at rest, sharing rules, audit | none | a proxy per machine or a hosted one |
| Vendor lock | none if self-hosted | none | provider-specific today |
| Covers every tool | yes | yes | no: opencode/Claude logins, git over HTTPS, MCP OAuth files must be real files on the machine |
| Effort | large | small | large, partial |

**Decided: both 1 and 2, behind one interface, shipping 2 now.**

- What a machine needs (named credentials with targets) is the same whichever way they are
  stored. So the profile names credentials (`credentials = { "gitlab" }`) and never says
  where they come from.
- Where the values come from is a `CredentialStore`. This change ships the `local` store
  (shape 2). The central server (shape 1) is a later `CredentialStore` adapter that lists
  the team's definitions and reads values over HTTPS; profiles, delivery and the commands do
  not change when it lands.
- Shape 3 is kept where a provider offers it (`secrets` on InstaBox), but it is not the
  portable path: it cannot deliver login files.
- Why 2 first: it works today with no account, no hosting and no new security surface, and
  it is what the requester runs every day. Shape 1 is mostly product work (accounts,
  sharing, encryption at rest) that does not change the interfaces built here.

Would change it: a team that must start without any laptop setup before a server exists. The
answer then is to build the server store first; nothing here is thrown away.

## Q2. The interfaces

```mermaid
classDiagram
    class CredentialSource {
        <<interface>>
        kind() str
        describe() String
        read() Secret
    }
    class CmdSource
    class FileSource
    class EnvSource
    CredentialSource <|.. CmdSource
    CredentialSource <|.. FileSource
    CredentialSource <|.. EnvSource

    class CredentialStore {
        <<interface>>
        name() str
        list() Vec~Credential~
        read(name) Secret
    }
    class LocalStore
    class TeamServerStore["TeamServerStore (later)"]
    CredentialStore <|.. LocalStore
    CredentialStore <|.. TeamServerStore
    LocalStore --> CredentialSource : one per credential

    class Credential {
        name
        targets: env, path
        strip_refresh
    }
    class Delivery {
        push(machine, values) Pushed
    }
    Delivery --> MachineAdapter : exec, write_file
```

- `Secret` wraps the bytes; its `Debug` prints `Secret(<n> bytes)`, never the value, and it is
  never serialised.
- `Credential` (definition) and the value are separate: listing never reads a value.
- Delivery depends only on `MachineAdapter::exec` and `write_file`, which every cloud adapter
  already implements. A new provider gets credentials for free.
- No new trait for delivery: it is one function over the existing machine interface. A second
  delivery mechanism (e.g. a provider secret API) would justify one; there is none.

## Q3. How values reach a machine

Worked example. Config:

```lua
credentials = {
  gitlab   = { cmd = "glab config get token --host gitlab.com", env = "GITLAB_TOKEN" },
  opencode = { file = "~/.local/share/opencode/auth.json", strip_refresh = true },
},
machines = { instabox = { provider = "instabox", credentials = { "gitlab", "opencode" } } },
```

`fleet agent start fix-a --machine instabox` then:

1. reads `gitlab` by running the command on the laptop (`glpat-…`), reads `opencode` from the
   file and removes every `refresh`/`refreshToken`. A failure here stops the start before a
   machine exists, so a broken login never leaves a paid machine behind;
2. creates machine `instabox-fix-a`;
3. computes a digest over the names and values and compares it with
   `/dev/shm/fleet/creds/.digest` on the machine (one `exec`); different, so it writes:
   - `/dev/shm/fleet/creds/gitlab` and `/dev/shm/fleet/creds/opencode` (0600, `write_file`);
   - `/dev/shm/fleet/creds/env.sh`: `export GITLAB_TOKEN="$(cat /dev/shm/fleet/creds/gitlab)"`
     (the value itself is never in the script);
   - a symlink `~/.local/share/opencode/auth.json` → `/dev/shm/fleet/creds/opencode` (an
     existing regular file there is kept once as `auth.json.fleet-bak`);
   - one guarded line in `~/.profile` and `~/.bashrc` that sources `env.sh`;
   - the digest;
4. prepares the machine (tmux, git helpers, clone). The git helper sources `env.sh` on each
   call, so the clone already uses the token.

```mermaid
sequenceDiagram
    participant CLI as fleet (laptop)
    participant Store as CredentialStore (local)
    participant Src as CredentialSource (cmd, file, env)
    participant M as MachineAdapter (instabox)
    CLI->>Store: read(gitlab), read(opencode)
    Store->>Src: read()
    Src-->>Store: Secret
    Store-->>CLI: values (refresh tokens stripped)
    CLI->>M: acquire machine instabox-fix-a
    CLI->>M: exec cat /dev/shm/fleet/creds/.digest
    alt digest differs
        CLI->>M: write_file each value (0600)
        CLI->>M: exec install script (env.sh, symlinks, profile lines, digest)
    end
    CLI->>M: prepare (tmux, git helper sources env.sh, clone)
```

Why `/dev/shm`: memory only, so values never reach disk or a snapshot; it survives a pause
(memory is kept) and disappears when the machine stops, after which the next attach or start
pushes again. `fleet machine snapshot` pushes them for the build (the clone of a private repo) and removes
them, links included, before the snapshot is saved.

When it pushes: on every cloud start and review (before the clone) and on attach. Push is
cheap when nothing changed (one `exec`). A failed push on attach is a warning, not an error,
so you can still reach a machine whose credentials broke.

Not done: a background loop pushing every N minutes. Short-lived OAuth access tokens still
expire on the machine (< 8 h for Anthropic); `fleet creds push MACHINE` or the next attach
renews them. A server loop is the natural home for periodic pushes and belongs with the
team store.

## Q4. What stays

- `secrets` (InstaBox proxy secrets) stay: the agent never sees those values, which this
  path cannot offer.
- `files` + `fleet creds sync` (InstaBox file secrets) stay for now so nothing breaks; the
  README presents `credentials` as the default. Removing them is a follow-up once nobody uses
  them.
- `publish_key` stays an InstaBox secret.

## Verification (2026-12-06)

- [LOCAL] Unit tests: sources, validation, `strip_refresh`, `env.sh` text, digest, and the
  install script run against a scratch home (permissions 0600, symlink, `.fleet-bak`, one
  startup line after two runs, a dropped credential removes its file and symlink).
- [LOCAL] Delivery through the real InstaBox adapter against its HTTP mock: two file uploads,
  no value in any `exec` body, a second push makes exactly one `exec`.
- [LOCAL] `fleet creds ls`, `ls --json`, `push laptop`, `push` with no API key, on a scratch
  config.
- [LIVE] InstaBox free plan, one machine from the default template, fake credential values,
  machine deleted afterwards (2026-12-07 UTC):

  | Check | Result |
  |---|---|
  | First push (`fleet creds push M`) | pushed gitlab, opencode, 12.4 s |
  | `/dev/shm` | tmpfs 3.9 GiB; dir 0700, every file 0600 |
  | Login shell | `$GITLAB_TOKEN` set |
  | Login file | symlink to `/dev/shm/fleet/creds/opencode`; refresh token absent |
  | Startup lines | one each in `~/.profile`, `~/.bashrc` (still one after 4 pushes) |
  | Repeat push | `unchanged`, 2.2 s |
  | Token changed on the laptop, `fleet creds push` (no machine named) | pushed; login shell sees the new value |
  | Pause then resume | files kept; next push `unchanged` |
  | `fleet agent start --machine instabox` (stub agent, public repo) | credentials step before `prepare`, start completes |
  | git credential helper, caller with a stale `GITLAB_TOKEN` in its env | returns the current token, before and after a change |
  | `fleet machine rm --yes` | machine deleted, task closed |

- [LOCAL] `api_key` through the InstaBox adapter's HTTP mock: the key is read once across
  calls, a 401 re-reads once and the retry uses the new key, a provider refusing every key
  gets one re-read and then the 401 is reported.

## Q5. The provider's own API key (decided 2026-12-07)

> Where do we store instabox's credentials? can we store it in the same way

It was a shell variable (`$INSTABOX_API_KEY`) read on each API call: exported in every terminal
or kept in a shell rc file, and missing from fleet processes not started by that shell (the
server forked by the TUI). On a machine it came from an InstaBox secret (`publish_key`).

| | A. `api_key = "<credential>"` | B. Variable filled from the keychain in a shell rc | C. Inline `api_key = { cmd = … }` |
|---|---|---|---|
| Pros | one place for every secret; checked by `fleet creds ls`; works for processes outside your shell; the machine gets it by listing the credential (replaces `publish_key`) | no code | no extra name |
| Cons | one more key | read in every new shell; absent from processes started elsewhere | a second place for sources |

**Decided: A.** The adapter reads the source once per process and keeps it in memory (an API
call happens on every TUI refresh, so reading on each call would run the command constantly),
then re-reads once after a 401 so a rotated key needs no restart. A credential used only as an
`api_key` needs no target; one listed in `credentials` (pushed) does.

## Risks

- **The agent can read its tokens.** Same as any token on a developer's laptop. Use narrow
  tokens (a project access token, an API key) for cloud profiles.
- **A refresh on the machine signs out the laptop.** Prevented by `strip_refresh`.
- **Secrets in transit.** `write_file` goes over the provider's TLS API; the value is never in
  an `exec` argv, so it does not show up in the machine's process list.

## Q6. Second review round (decided 2026-12-07)

A review of the first version found three problems, and the design work after it added four
improvements. All of them ship in this change, because each one changes a contract (a trait,
the machine layout or validation) that is cheaper to settle before the first release.

| Problem or gap | What it did | Now |
|---|---|---|
| The `api_key` cache lived in each adapter, and `adapter_for` builds a new one on every machine list (the TUI lists every 10 s) | the key command ran every 10 s, not once per process | `credentials::keys`: one process-wide cache keyed by credential name and source, forgotten on a 401 |
| A credential `env` equal to a proxy `secrets` name | `env.sh` replaced the proxy's placeholder with the real token in every shell, silently; the shipped example did exactly that | refused at load, the example changed |
| `unchanged` trusted only `.digest` | a login file a tool rewrote, or a symlink replaced by a regular file, was never restored | the check compares a `.state` (cksum of every value file, link targets, helper count) recorded at install, in the same single `exec` |
| Git helpers were hard-coded for gitlab.com and github.com | self-hosted forges and other hosts could not authenticate | a `git = "host"` target installs a helper per host that reads the value file on each call |
| Pushed OAuth access tokens expired unless you attached | a 10 h run lost its model or git after a few hours | reads return a lease with the login's expiry; the fleet server re-reads every `credentials_secs` and pushes what changed |
| Pushing the `api_key` credential gave every agent the key to every machine | an agent (or a prompt injection) could create or delete all machines | a warning, and docs for a separate restricted key |
| Two pushes to one machine at once (the refresh loop and an attach) shared the upload names `<name>.new` | the first install moved or deleted the second's uploads, so the second failed until the next push | each push uploads as `<name>.new-<tag>`; an install leaves other pending uploads alone (removing only ones older than 10 min) |
| One file for "what to install" and "how to send it" | a later in-machine agent could not reuse the install | `layout` (pure scripts) and `delivery` (exec + write_file) |

The refresh loop does not break "the laptop never runs a command inside a machine during a
refresh" (task hierarchy): it is not the snapshot refresh, it finds running machines through the
provider's list, and it runs a command only to deliver a changed value, never on a paused one.

Checked and kept: a store never caches (a value with no expiry would otherwise be pushed stale
forever); only provider keys are cached. The refresh loop relays what the laptop's own tools
already renewed; it never runs an OAuth refresh itself, because Anthropic rotates refresh tokens
on use and a second refresher would sign the laptop out. The loop pushes only on a change and
only to running machines, because any `exec` keeps an InstaBox machine busy
(https://instabox.sh/docs/machines/auto-pause.md, "What counts as idle"). The state check uses
`cksum`, which every Linux and macOS has, instead of adding a hashing crate.

## Q7. Later: a cloud broker (not in this change)

How a machine gets a credential, compared:

| | Push from the laptop (this change) | Provider proxy (InstaBox Org Secrets) | Pull from the laptop over a tunnel | Pull from a cloud broker | Broker that also mints short tokens |
|---|---|---|---|---|---|
| Laptop asleep for hours | values stay; OAuth access tokens expire | works | fails | works | works |
| Login files (opencode, Claude, MCP) | yes | no, headers only | yes | yes | yes |
| Agent sees the value | yes | no | yes | yes | yes, 1 h and one repo |
| New infra | none | none | a tunnel per machine | a hosted service | the service and an App per forge |
| Vendor lock | none | InstaBox only | none | none | per forge, behind adapters |

Decided: push now; later a broker that mints, with the same config names and the same machine
layout; the proxy as an optional per-credential mode. Design of the broker, for its own change:

- The same `fleet server`, deployed with TLS. `fleet login <url>` (OAuth device flow). Setting
  `credentials_store = { url = … }` makes `credentials::store` return a `ServerStore`; profiles,
  names and the machine layout do not change.
- Values uploaded once (`fleet creds set NAME`), per person or per team, encrypted per value with
  a data key wrapped by a master key (a cloud KMS, or an `age` key when self-hosted).
- The broker refreshes only what it owns: it mints GitHub App installation tokens (1 h, chosen
  repos) and GitLab tokens per machine. It never refreshes a copy of a person's subscription
  login (refresh-token rotation would sign the laptop out); those stay relayed from the laptop,
  and unattended runs use API keys.
- At create, the broker writes a grant to `/dev/shm/fleet/grant`, bound to the machine id and
  its life. `fleet creds agent` on the machine pulls leases, installs them with `layout`, and
  renews before expiry. Deleting the machine revokes the grant. Every read is audited.
- A machine without fleet installed is pushed to by the broker itself (this change's path).
