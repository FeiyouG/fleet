## 1. opencode discovery

- [x] 1.1 `run` writes stdout to a temporary file (`spawn` + `wait_with_output`; tokio's `output()` replaces it with a pipe)
- [x] 1.2 `parse_agent_list` fails on output with permission lists and no closing `]`
- [x] 1.3 Tests: cut-off, empty and header-only output; a 300 KB output read whole

## 2. Review names

- [x] 2.1 `review_task_name`: `review-<id>`, else `review-<project>-<id>`, then `-2`, `-3`, …
- [x] 2.2 Test: the clash, a second clash, a project name that is not a valid task name

## 3. Docs

- [x] 3.1 README
