## 1. Change artifacts

- [x] 1.1 Proposal, design (decision Q1: local store now, team server store later), spec, tasks

## 2. Credentials module (`crates/fleet-core/src/credentials`)

- [x] 2.1 `interfaces`: `Secret`, `Credential`, `Target`, `CredentialSource`, `CredentialStore`
- [x] 2.2 `adapters`: `cmd`, `file`, `env` sources; `local` store from the config
- [x] 2.3 `strip_refresh` moved here (re-exported from `cmd::machine`)
- [x] 2.4 `delivery`: digest, value files, `env.sh`, symlinks, profile lines

## 3. Config

- [x] 3.1 `Config.credentials`, `MachineDef.credentials`, `MachineConfig.credentials`
- [x] 3.2 Validation: one source, a target, names, unknown references, local warning; known keys
- [x] 3.3 `config/default/credentials/mod.lua`

## 4. Wiring

- [x] 4.1 Push in `start_remote` and the remote review start before `prepare`
- [x] 4.2 Push on remote attach (warning on failure)
- [x] 4.3 `prepare`: git helpers source `env.sh`

## 5. CLI

- [x] 5.1 `fleet creds ls [--json]`, `fleet creds push [MACHINE]`

## 6. Tests and docs

- [x] 6.1 Unit tests: sources, validation, env.sh text, digest; delivery against the InstaBox mock
- [x] 6.2 README "Credentials"; `openspec validate --all --strict`; fmt, clippy, test

## 7. Review round (2026-12-07)

- [x] 7.1 Refuse a credential path that is also a `files` target
- [x] 7.2 `api_key = "<credential>"` (design Q5), targets optional unless pushed
- [x] 7.3 Profile examples renamed `ibx` to `instabox`
- [x] 7.4 `scripts/e2e-close.sh`: stub `gh` answers GraphQL (stale since f25da6d); case 9f uses a merged PR (rule since 7819543)

## 8. Follow-ups (not in this change)

- [x] 8.1 Live check on an InstaBox machine (`/dev/shm` and the files API)
- [ ] 8.2 A shared team `CredentialStore` (cloud broker, design Q7); periodic pushes from the local server loop are done (9.6)
- [ ] 8.3 Remove `files` + `fleet creds sync` once nothing uses them

## 9. Second review round (2026-12-07, design Q6)

- [x] 9.1 Process-wide provider key cache (`credentials::keys`); test with several adapters
- [x] 9.2 Refuse a credential `env` that is also a proxy secret; refuse two credentials on one path, variable or git host; warn when the `api_key` credential is pushed
- [x] 9.3 `layout` (pure scripts) split from `delivery`; `.state` drift check; `.fleet-bak` kept once
- [x] 9.4 `git` / `git_user` targets: one helper per host reading the value file; `prepare` leaves those hosts alone
- [x] 9.5 `Lease` with the login's expiry; `fleet creds ls` shows it; 30 s limit on `cmd`
- [x] 9.6 Fleet server refresh loop (`server.credentials_secs`), failures in the snapshot warnings
- [x] 9.7 TUI `Space P` (`machine.creds`) on a machine row
- [x] 9.8 README, shipped config docs, spec
- [x] 9.9 Concurrent pushes use their own upload names; machines spec delta (credentials are the default path); the loop's fit with "never wake a machine"
