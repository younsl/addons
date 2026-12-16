# Preflight

Every start runs the preflight in a fixed order, and no controller starts until every step passes. `/healthz` answers during the preflight, and `/readyz` turns ready only once the controllers start.

![Preflight steps run in order before any controller starts](assets/preflight.svg)

| Step | Runs when | Calls | Requires |
| --- | --- | --- | --- |
| 1. GitLab | `GITLAB_URL` is set | `GET /version`, `GET /user`, `GET /personal_access_tokens/self` | `api` scope |
| 2. GHES operator token | Always | `GET /meta`, `GET /user` | `admin:org`, and `repo` when GitLab is set |
| 3. GHES mirror token | `GITLAB_URL` is set | `GET /user` | `repo` and `workflow` |

Each step logs a `... preflight passed` line with the server version, the token's user, its scopes, and the latency. Without GitLab settings the log says that the GitLab preflight is skipped, and PushMirror resources report `NotConfigured`.

## Failures

- Network errors, server errors, and rate limits are retried up to `PREFLIGHT_ATTEMPTS` times (default 5) with a doubling backoff from 2 seconds.
- A rejected token, a server still unreachable after the last attempt, or a token whose scopes lack a required one stops the process with exit code 1. A misconfigured URL, CA bundle, or token shows up as a crash loop with the failing step in the log.
- A token that reports no scopes, such as a fine-grained token, cannot be checked. The preflight logs a warning and the first sync shows whether the permissions suffice.
- A GitLab token that is not an administrator only logs a warning: with `allGroups` it mirrors the projects it can see.
- A GHES token whose known scopes lack `repo` or `workflow` only logs a warning, since ActionsSync is the only resource that pushes with it. Every ActionsSync resource then reports `MissingScopes`.

The preflight cannot be turned off.

## Conclusion

A running controller means every token it needs was checked at start. A misconfiguration fails fast as a crash loop instead of failing later during a reconcile.
