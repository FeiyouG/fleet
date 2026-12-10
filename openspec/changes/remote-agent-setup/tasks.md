## 1. Change artifacts

- [x] 1.1 Proposal, spec delta, tasks

## 2. Code

- [x] 2.1 `remote::ship_skills` (tar with links resolved, unpack under the machine's home), called by `launch_line` on cloud machines
- [x] 2.2 `remote::opencode_models` + `missing_model`, checked by `launch_line` before a new opencode agent on a cloud machine
- [x] 2.3 Snapshot: `tar_folder` for `~/.config/opencode` and `~/.agents/skills`; `machine_opencode_config` drops laptop-path plugins and keeps the template's MCP servers
- [x] 2.4 Snapshot: credentials delivered before the clone, `credentials::remove_all` before saving (edits `portable-credentials`)
- [x] 2.5 InstaBox: snapshot `status` polled until ready; snapshot names resolved to ids on create
- [x] 2.6 `strip_refresh` keeps the key with an empty value (opencode ignores an OAuth login without it)
- [x] 2.7 Cloud agents start with `PLANNOTATOR_PORT=0`; publisher started by pid file; `prepare` installs lsof; model checked before the worktree
- [x] 2.8 Unit tests for the model message, the config merge, home-relative folders and resolved links

## 3. Docs and checks

- [x] 3.1 README (Machines)
- [ ] 3.2 Reviews of monid-services !1040, !1041, !1043 run end to end on InstaBox from a snapshot built with this change
