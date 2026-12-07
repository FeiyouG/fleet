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

## 7. Follow-ups (not in this change)

- [ ] 7.1 Live check on an InstaBox machine (`/dev/shm` and the files API)
- [ ] 7.2 A shared team `CredentialStore` (fleet server) and periodic pushes from the server loop
- [ ] 7.3 Remove `files` + `fleet creds sync` once nothing uses them
