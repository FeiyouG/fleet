## 1. Free stale published ports

- [x] 1.1 `api_status` on InstaBox API errors
- [x] 1.2 `port_url`: on 429, unpublish published ports nothing listens on, then publish again
- [x] 1.3 Clear error when every published port is still in use
- [x] 1.4 Tests: a full box keeps the listening and requested ports and frees the rest; `ss` parsing

## 2. Review fixes (PR #21)

- [x] 2.1 A failed DELETE no longer aborts the cleanup; a 404 counts as freed
- [x] 2.2 Errors while freeing keep the original 429 text
- [x] 2.3 Only the port-limit 429 starts the cleanup, not rate limits or other quotas
- [x] 2.4 `GET /ports` checked live (read-only); an unknown shape is an error; app ports kept
- [x] 2.5 README: links you published with nothing listening can be removed
- [x] 2.6 Tests: failed unpublish, rate limit, unknown list shape, every port in use
