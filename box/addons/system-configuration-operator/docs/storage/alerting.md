# Alerting

## Overview

When the storage controllers alert, what each alert carries, and how to choose and route them.

## Background

The controllers push to the Alertmanager v2 API at `POST /api/v2/alerts` the moment a resize completes or fails, with no rule to write. Alerting is off until both the enable flag and a URL are set. For continuous numbers and your own rules, see [metrics.md](metrics.md).

## Alert types

Each resize attempt sends one alert at most.

<p align="center"><a href="../assets/storage/alert-flow.svg"><img src="../assets/storage/alert-flow.png" alt="An alert reports the outcome of a resize, never its start" width="760"></a></p>

### EBSRootVolumeAutoresizeCompleted

- Severity: `info`
- Fires when: a volume was grown and its filesystem was fully extended.

### EBSRootVolumeAutoresizeFailed

- Severity: `warning`
- Fires when: any step of a resize failed: the `ec2:ModifyVolume` call, the wait for `optimizing`, or the filesystem extension over SSM.

## Orphan PVC cleanup alerts

When [orphan PVC cleanup](orphan-pvc-cleanup.md) is enabled, it sends its own alerts, labeled with `namespace`, `persistentvolumeclaim`, `reason`, and `volume_id` (when the claim is EBS-backed):

| Alert | Severity | Fires when |
|-------|----------|------------|
| `OrphanPvcDeletionUpcoming` | `warning` | Once per claim, `orphanPvcCleanup.alertBefore` (default `6h`) before its deadline. The description carries the deadline and how to opt out |
| `OrphanPvcDeleted` | `info` | A claim was deleted. The description names the reclaim policy of its volume |
| `OrphanPvcDeletionFailed` | `warning` | The Pod recheck, the [final snapshot](orphan-pvc-cleanup.md#final-snapshot), or the delete failed. Retried on the next pass |

The upcoming alert is the only one before a deletion. A restart or failover never sends it twice (see [State](orphan-pvc-cleanup.md#state)). A claim canceled and scheduled again gets a new one.

They are sent only when `alertmanager.enabled`, `orphanPvcCleanup.enabled`, and `orphanPvcCleanup.alertEnabled` (default `true`) are all true. `notifyOn` does not apply, and a dry run sends none.

## Alert template examples

The `summary` is `EBS root volume autoresize completed` or `EBS root volume autoresize failed`. The `description` depends on the outcome. A failure reports the usage before the resize, and only its `Cause:` tells the cases apart, so route on `alertname` and `severity`, not on the text.

### Completed

`Instance i-0abc123 (web-01) device /dev/xvda was autoresized to 110 GiB. Root filesystem usage changed from 85% to 64%.`

### Failed: ModifyVolume rejected

For example a missing IAM permission, or the EBS limit of four modifications in 24 hours.

`Instance i-0abc123 (web-01) device /dev/xvda failed to autoresize at 85% root filesystem usage. Cause: ModifyVolume failed: <aws error>.`

### Failed: volume never reached optimizing

Not reached within `volumeModifyTimeout`, so the filesystem was not extended. The text ends with `Cause: volume did not reach optimizing: <timeout>.`

### Failed: filesystem extension failed

The volume grew but its filesystem did not, for example because the SSM command timed out or the instance is not SSM-managed. The text ends with `Cause: filesystem resize failed: <ssm error>.`

## Labels and annotations

Every resize alert carries a `summary`, a `description` when one applies, and these labels:

| Label | Meaning |
|-------|---------|
| `alertname` | Name of the alert |
| `severity` | `info` or `warning` |
| `instance_id` | EC2 instance ID |
| `instance_name` | Instance `Name` tag |
| `volume_id` | Root EBS volume ID |
| `device` | Root device name, for example `/dev/xvda` |

Static labels from the configuration are merged into every alert. On a key collision the alert's own label wins.

## Notify-on policy

`storage.alertmanager.notifyOn` selects the outcomes: `success` (default, completions only), `failure` (failures only), or `all`. The default never reports a failed resize.

## Per-autoscaler alert switch

An [InstanceVolumeAutoscaler](instance-volume-autoscaler.md) with `spec.alertEnabled: false` (default true) mutes alerts for its own instances, on top of `alertmanager.enabled` and `notifyOn`. Metrics, Events, and Grafana annotations are unaffected.

## Auto-resolution

Alerts carry `startsAt` and no `endsAt`, so Alertmanager resolves them after its own `resolve_timeout` (default `5m`). A firing `EBSRootVolumeAutoresizeFailed` means a resize failed at `startsAt`, not that the volume is still broken.

## Delivery guarantees

Best-effort: a failed POST is logged and never retried, and it never blocks a resize or fails a pass. An alert is lost while Alertmanager is unreachable, so use the [metrics](metrics.md) as the durable record.

## Configuration

| Helm value | Default | Meaning |
|------------|---------|---------|
| `storage.alertmanager.enabled` | `false` | Enable alerting |
| `storage.alertmanager.url` | (empty) | Alertmanager v2 base URL. Without it alerting stays off and a warning is logged, see [Invalid values](configuration.md#invalid-values) |
| `storage.alertmanager.timeout` | `5s` | Timeout for each POST |
| `storage.alertmanager.labels` | (empty) | Static labels merged into every alert for routing |
| `storage.alertmanager.notifyOn` | `success` | `all`, `success`, or `failure` |
| `storage.alertmanager.dashboardUrl` | (empty) | Optional dashboard link template, see [Configuration](configuration.md) |

```bash
helm upgrade --install system-configuration-operator \
    oci://ghcr.io/younsl/charts/system-configuration-operator \
    --version x.y.z \
    --namespace kube-system \
    --reuse-values \
    --set storage.alertmanager.enabled=true \
    --set storage.alertmanager.url=http://alertmanager-operated.monitoring:9093 \
    --set storage.alertmanager.notifyOn=all \
    --set storage.alertmanager.labels.cluster=prod
```

The URL matches a kube-prometheus-stack install. Adjust it to your own Alertmanager Service, with the fully qualified name when it runs in another namespace.

## Routing example

Page on failures and send completions to a quieter channel. A static `cluster` label can route by cluster the same way.

```yaml
route:
  routes:
    - matchers:
        - alertname = "EBSRootVolumeAutoresizeFailed"
      receiver: pager
    - matchers:
        - alertname = "EBSRootVolumeAutoresizeCompleted"
      receiver: slack-info
```

## Conclusion

Alerts are one-shot, best-effort notices of a resize that completed or failed. Set `notifyOn` to `failure` or `all` to hear about failures, and pair them with the [metrics](metrics.md).
