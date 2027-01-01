# Grafana annotations

## Overview

How the storage controllers mark resizes on Grafana dashboards, and what a dashboard needs to show them.

## Background

The controllers push annotations to the Grafana HTTP API at `POST /api/annotations`. They are global and tag-based: any dashboard that subscribes to the tags draws them. Annotating is off until an enable flag, a URL, and a service account token are set.

![Grafana annotations](../assets/storage/grafana-annotations.svg)

## How annotations are posted

One annotation per resize attempt, posted when it ends, never when it starts.

### Completed resize (region annotation)

A shaded band from `time` to `timeEnd`, the time the resize took. The text gives the instance, device, new size in GiB, and usage before and after.

### Failed resize (point annotation)

A single line at the time the resize started. The text gives the instance, device, usage before the resize, and the cause.

## Tags

| Tag | Role | Example |
|-----|------|---------|
| `event:ebs-resize` | Base tag dashboards filter on | `event:ebs-resize` |
| `instance_id:<id>` | EC2 instance ID | `instance_id:i-0abc123` |
| `instance_name:<name>` | Instance `Name` tag | `instance_name:web-01` |
| `volume_id:<id>` | Root EBS volume ID | `volume_id:vol-0abc123` |
| `device:<name>` | Root device name | `device:/dev/xvda` |
| `result:<outcome>` | `success` or `failure` | `result:success` |

`storage.grafanaAnnotation.tags` lists the base tags. Add one such as `app:volume-autoscaler` for a sender tag.

## Displaying annotations on a dashboard

A dashboard shows nothing until it has an annotation query. Set it up once per dashboard:

1. Open **Settings**, **Annotations**, **Add annotation query**.
2. Set **Data source** to `-- Grafana --`.
3. Set **Filter by** to `Tags` and add `event:ebs-resize`.
4. Save the dashboard.

### Filtering further

Tags combine with AND. Add `instance_id:i-0abc123` for one instance, or `result:failure` for failures only.

### Limiting to specific panels

Use **Show in** of the annotation query to pick panels. Only Time series, Graph, and State timeline panels draw markers.

## Authentication

The controllers send a service account token as a `Bearer` credential.

1. In Grafana, under **Administration**, **Users and access**, **Service accounts**, create a service account with the **Editor** role, the minimum basic role that can create annotations. On Enterprise or Cloud a custom RBAC role with `annotations:create` is enough.
2. Create a token for it and pass it to the chart, see [Providing the token](#providing-the-token). The token is read from the environment only and never logged.

## Delivery guarantees

Best-effort: a failed POST is logged and never retried, and it never blocks a resize or fails a pass. A marker is lost while Grafana is unreachable, so use the [metrics](metrics.md) as the durable record.

## Configuration

| Helm value | Default | Meaning |
|------------|---------|---------|
| `storage.grafanaAnnotation.enabled` | `false` | Enable annotating, needs a URL and a token |
| `storage.grafanaAnnotation.url` | `http://grafana.monitoring:3000` | Grafana base URL, `/api/annotations` is appended |
| `storage.grafanaAnnotation.timeout` | `5s` | Timeout for each POST |
| `storage.grafanaAnnotation.tags` | `[event:ebs-resize]` | List of base tags merged into every annotation |
| `storage.grafanaAnnotation.annotateOn` | `all` | Outcomes to annotate: `all`, `success`, or `failure` |

Without a URL or a token, annotations stay off and a warning is logged, see [Invalid values](configuration.md#invalid-values).

### Providing the token

The token reaches the Pod as `GRAFANA_API_TOKEN` from a Secret, never through the ConfigMap.

- **Existing Secret (recommended for production)**: set `storage.grafanaAnnotation.existingSecret` to its name and `storage.grafanaAnnotation.existingSecretKey` to the key (default `token`).
- **Generated Secret**: set `storage.grafanaAnnotation.apiToken`. The chart creates the Secret `<release>-grafana-annotation`, but the token ends up in your values.

### Enabling through Helm

```yaml
storage:
  grafanaAnnotation:
    enabled: true
    url: http://grafana.monitoring:3000
    existingSecret: grafana-annotation-token
    existingSecretKey: token
```

```bash
helm upgrade --install system-configuration-operator \
    oci://ghcr.io/younsl/charts/system-configuration-operator \
    --version x.y.z \
    --namespace kube-system \
    --reuse-values \
    -f values.yaml
```

The URL matches a kube-prometheus-stack install. Adjust it to your own Grafana Service, with the fully qualified name when it runs in another namespace.

## Conclusion

Every finished resize becomes a band and every failed one a line, on each dashboard that has an annotation query for `event:ebs-resize`. Delivery is best-effort, so keep the [metrics](metrics.md) as the record.
