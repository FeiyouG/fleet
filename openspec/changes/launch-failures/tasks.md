## 1. Long launch lines

- [x] 1.1 `On::write_file`, `On::data_dir`; the local adapter writes files
- [x] 1.2 `Tmux::spawn` saves the line to `<data>/launch/<group>.sh` and types `eval "$(command cat -- …)"`
- [x] 1.3 Launch files removed on close (local and remote)
- [x] 1.4 Unit test: a 20 KB line is written and only the short command is typed

## 2. Failed launches

- [x] 2.1 `cmd/launch.rs`: `Made`, `Cleanup`, `LaunchFailed` (message, log record), `report`
- [x] 2.2 `spawn_workspace` tracks each step and undoes on failure; warnings kept
- [x] 2.3 Every launch command reports through `launch::report` with a working retry
- [x] 2.4 TUI popup that stays until Esc
- [x] 2.5 Unit test: only a branch the launch made is deleted

## 3. Reopen

- [x] 3.1 A start task's branch that is nowhere starts again from the base
- [x] 3.2 A failed reopen closes the task again

## 4. TUI shell

- [x] 4.1 `Registry::host_for_path`; the shell action uses it before the folder name

## 5. Review fixes (PR #23)

- [x] 5.1 `Tmux::run_saved` for launch, agent restart and terminal restart; test with a >16 KB restart line
- [x] 5.2 A session owned by another open workspace stops the launch; a leftover is ended first; only a session the launch made is undone
- [x] 5.3 Branch presence asked with `git ls-remote --exit-code`; other failures are errors
- [x] 5.4 Attach after the report in `agent add`; review retry `fleet review start <id> --repo <p>`; retries keep `--agent`/`--machine`
- [x] 5.5 Launch files 0600 in a 0700 folder; `command cat --`; sanitized names; renamed with the task
- [x] 5.6 A registry error during undo does not replace the report; a kept cloud machine is named
- [x] 5.7 `host_for_path` picks this computer's newest row

## 6. Docs and checks

- [x] 6.1 e2e: 20 KB prompt, failed start + retry, failed reopen, timed-out model listing
- [x] 6.2 README
