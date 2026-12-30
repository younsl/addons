# Metrics

The Prometheus metrics imds-bridge exposes at `/metrics` on the admin listener, for anyone building alerts or dashboards on the [sidecar](https://kubernetes.io/docs/concepts/workloads/pods/sidecar-containers/).

## Metric list

| Metric | Type | Description |
| --- | --- | --- |
| `imds_bridge_requests_total` | Counter | Instance metadata requests by route and status code. |
| `imds_bridge_credential_refreshes_total` | Counter | Fetches from the credentials endpoint by result. |
| `imds_bridge_credentials_expiration_timestamp_seconds` | Gauge | Expiration of the cached credentials. |

## Conclusion

The refresh counter by result and the expiration gauge together show whether the sidecar still holds valid credentials. The request counter shows whether the application is asking for them.
