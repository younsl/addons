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
| `--resync-interval-seconds` | `RESYNC_INTERVAL_SECONDS` | `300` |
| `--waiting-resync-interval-seconds` | `WAITING_RESYNC_INTERVAL_SECONDS` | `60` |
| `--request-timeout-seconds` | `REQUEST_TIMEOUT_SECONDS` | `30` |
| `--preflight-attempts` | `PREFLIGHT_ATTEMPTS` | `5` |
| `--http-port` | `HTTP_PORT` | `8080` |
| `--log-level` | `LOG_LEVEL` | `info` |
| `--log-format` | `LOG_FORMAT` | `json` |

The HTTP port serves `/healthz`, `/readyz`, and `/metrics`.

Chart values are listed in the [chart README](../charts/ghes-site-admin-operator).

## Conclusion

GHES_URL and GHES_TOKEN are the only required settings for Team and Organization. PushMirror also needs the GitLab URL, the GitLab token, and the mirror token. Every other flag has a working default.
