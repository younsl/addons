# Endpoints

The HTTP paths imds-bridge serves on its two listeners, for anyone wiring probes or debugging a client.

## Instance metadata listener

Bound to loopback.

| Method | Path | Response |
| --- | --- | --- |
| PUT | `/latest/api/token` | Session token. Requires the token TTL header, rejects forwarded requests. |
| GET | `/latest/meta-data/iam/security-credentials/` | Role name. |
| GET | `/latest/meta-data/iam/security-credentials/{role}` | Credentials document, or 503 when none are valid. |

Both GET paths require the session token header, so IMDSv1 style requests get 401. Every other metadata path returns 404.

## Admin listener

| Path | Description |
| --- | --- |
| `/healthz` | Always 200 while the process runs. |
| `/readyz` | 200 once unexpired credentials are cached. |
| `/metrics` | Prometheus metrics. |

## Conclusion

The metadata listener answers the three paths an instance role provider needs and nothing else, and it accepts IMDSv2 requests only. Point the readiness probe at `/readyz`, which turns 200 once unexpired credentials are cached.
