## ADDED Requirements

### Requirement: Safe rename
A rename SHALL check every workspace's target folder before changing anything: a target that
exists MUST make the rename fail naming the folder, unless it is a symlink at one of this
task's own old paths, which SHALL be removed first. Paths SHALL be recorded canonical. After a
move, every old path of the workspace SHALL be a symlink straight to the new folder (no
chains). When a step fails, the steps already done (branch, folder, symlinks, tmux session)
SHALL be undone and the registry left unchanged. A rename recorded as pending for an
unreachable machine SHALL be applied the next time fleet reaches that machine, and a second
rename while one is pending SHALL replace its target. A pending step that fails 3 times SHALL
no longer be retried on its own: it SHALL stay listed on the workspace with its last error
("rename failed 3 times: <error>; rename again to retry") until the user renames again.

#### Scenario: Rename twice
- **WHEN** `wip-b3x8` is renamed `fix-a` and then `fix-b`
- **THEN** the workspace folder is `fix-b`, and both `wip-b3x8` and `fix-a` are symlinks straight to `fix-b`

#### Scenario: Target is another task's old name
- **WHEN** task X was renamed from `a` to `b` (leaving symlink `a`) and task Y is renamed `a`
- **THEN** the rename fails naming the folder `a`, and Y's branch, folder and record are unchanged

#### Scenario: A pending rename that keeps failing
- **WHEN** a rename waited for an unreachable machine and fails each of the next 3 times fleet reaches it
- **THEN** fleet stops trying, the workspace shows the error and "rename again to retry", and a new rename replaces the step

#### Scenario: Rename back
- **WHEN** `fix-a` was renamed `fix-b` and is now renamed `fix-a`
- **THEN** the symlink `fix-a` is replaced by the folder, `fix-b` becomes a symlink to it, and the agent restarts in `fix-a`
