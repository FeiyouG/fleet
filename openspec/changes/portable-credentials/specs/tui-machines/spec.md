## MODIFIED Requirements

### Requirement: Remote actions
On an agent row the leader menu SHALL offer attach (waking a paused machine), open plan,
diff (nvim in a new tmux window on that machine), message, rename and close. On a machine
row it SHALL offer shell, pause, resume, keep awake, idle timer, stop/start, delete and push
credentials (`machine.creds`, default `Space P`; refused on this computer).

#### Scenario: Diff on a cloud machine
- **WHEN** the user picks diff on `feat-b`
- **THEN** a tmux window running nvim's diff against `origin/<base>` opens on
  `instabox-feat-b` and the user is attached to it

#### Scenario: Push credentials from a machine row
- **WHEN** the user presses `Space P` on a running `instabox-feat-b` row
- **THEN** the status line shows `credentials on instabox-feat-b: pushed …` or `unchanged`
