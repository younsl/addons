# Configuration

The flags and environment variables of imds-bridge, for anyone tuning the [sidecar](https://kubernetes.io/docs/concepts/workloads/pods/sidecar-containers/) beyond its defaults.

## Flags

Every flag falls back to an environment variable.

| Flag | Environment variable | Default | Description |
| --- | --- | --- | --- |
| `--listen-addr` | `LISTEN_ADDR` | `127.0.0.1:1338` | Instance metadata listener. Only loopback addresses are accepted. |
| `--metrics-addr` | `METRICS_ADDR` | `0.0.0.0:9090` | Listener for health, readiness, and metrics. |
| `--role-name` | `ROLE_NAME` | `imds-bridge` | Role name reported to the application. Cosmetic, it does not select a role. |
| `--credentials-uri` | `AWS_CONTAINER_CREDENTIALS_FULL_URI` | injected | Container credentials endpoint. Plain http to loopback or a container credentials address only. |
| `--authorization-token-file` | `AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE` | injected | Token file sent as the Authorization header. |
| `--refresh-interval-seconds` | `REFRESH_INTERVAL_SECONDS` | `60` | Interval between fetches from the credentials endpoint. |
| `--expiry-margin-seconds` | `EXPIRY_MARGIN_SECONDS` | `300` | Seconds subtracted from the reported expiration. |
| `--log-level` | `LOG_LEVEL` | `info` | Log level. `RUST_LOG` overrides it. |
| `--log-format` | `LOG_FORMAT` | `json` | `json` or `text`. |

## Conclusion

The defaults fit a pod with a Pod Identity association, since the webhook injects the credentials endpoint and the token file. The refresh interval and the expiry margin are the two values worth changing, and the listener accepts loopback addresses only.
