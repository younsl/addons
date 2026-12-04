# Preflight

Every start calls `GET /meta` and `GET /user` before any controller runs. The log line `GHES preflight passed` records the GHES version, the token's login, whether it is a site administrator, its scopes, and the latency. Network errors, server errors, and rate limits are retried up to `PREFLIGHT_ATTEMPTS` times (default 5) with a doubling backoff from 2 seconds. A rejected token, or GHES still unreachable after the last attempt, stops the process with exit code 1, so a misconfigured URL, CA bundle, or token shows up as a crash loop with the cause in the log. A classic token without the admin:org scope only logs a warning. Preflight cannot be turned off.

`/healthz` answers during preflight, and `/readyz` turns ready only once the controllers start.
