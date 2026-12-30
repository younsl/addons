# Configuration

Every flag has an environment variable, which the chart sets.

| Flag | Environment variable | Default |
| --- | --- | --- |
| `--ghes-url` | `GHES_URL` | required |
| `--ghes-token` | `GHES_TOKEN` | required |
| `--ghes-ca-file` | `GHES_CA_FILE` | none |
| `--gitlab-url` | `GITLAB_URL` | none, PushMirror resources report `NotConfigured` |
| `--gitlab-token` | `GITLAB_TOKEN` | required with `--gitlab-url` |
| `--gitlab-ca-file` | `GITLAB_CA_FILE` | none |
| `--ghes-mirror-token` | `GHES_MIRROR_TOKEN` | required with `--gitlab-url` |
| `--actions-sync-source-url` | `ACTIONS_SYNC_SOURCE_URL` | `https://github.com` |
| `--actions-sync-source-token` | `ACTIONS_SYNC_SOURCE_TOKEN` | none, the source is read anonymously |
| `--resync-interval-seconds` | `RESYNC_INTERVAL_SECONDS` | `300` |
| `--waiting-resync-interval-seconds` | `WAITING_RESYNC_INTERVAL_SECONDS` | `60` |
| `--request-timeout-seconds` | `REQUEST_TIMEOUT_SECONDS` | `30` |
| `--preflight-attempts` | `PREFLIGHT_ATTEMPTS` | `5` |
| `--http-port` | `HTTP_PORT` | `8080` |
| `--console-enabled` | `CONSOLE_ENABLED` | `true` |
| `--console-port` | `CONSOLE_PORT` | `8081` |
| `--console-manual-sync` | `CONSOLE_MANUAL_SYNC` | `true`, `false` leaves the console read-only |
| `--console-tls-cert-file` | `CONSOLE_TLS_CERT_FILE` | none, the console serves plain HTTP |
| `--console-tls-key-file` | `CONSOLE_TLS_KEY_FILE` | required with `--console-tls-cert-file` |
| `--log-level` | `LOG_LEVEL` | `info` |
| `--log-format` | `LOG_FORMAT` | `json` |

The HTTP port serves `/healthz`, `/readyz`, and `/metrics`.

Chart values are listed in the [chart README](../charts/ghes-site-admin-operator).

## Conclusion

GHES_URL and GHES_TOKEN are the only required settings for Team and Organization. PushMirror also needs the GitLab URL, the GitLab token, and the mirror token. ActionsSync needs no extra setting, only the `repo` and `workflow` scopes on the GHES token. Every other flag has a working default.
