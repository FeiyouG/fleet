## 1. Long launch lines

- [x] 1.1 `On::write_file`, `On::data_dir`; the local adapter writes files
- [x] 1.2 `Tmux::spawn` saves the line to `<data>/launch/<group>.sh` and types `eval "$(cat …)"`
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

## 5. Docs and checks

- [x] 5.1 e2e: 20 KB prompt, failed start + retry, failed reopen, timed-out model listing
- [x] 5.2 README
