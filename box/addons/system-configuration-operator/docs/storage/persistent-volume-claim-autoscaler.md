# PersistentVolumeClaimAutoscaler

Grows the PersistentVolumeClaims of a workload before they fill up.

## Overview

A PersistentVolumeClaimAutoscaler (`pvca`) is namespaced and targets every claim of a StatefulSet, or one claim. No other claim is resized.

![PersistentVolumeClaimAutoscaler architecture](../assets/storage/persistent-volume-claim-autoscaler.svg)

```yaml
apiVersion: storage.system-configuration-operator.sh/v1alpha1
kind: PersistentVolumeClaimAutoscaler
metadata:
  name: web
  namespace: web
spec:
  scaleTargetRef:
    kind: StatefulSet
    name: web
  maxCapacity: 200Gi
  metrics:
    - type: Resource
      resource:
        name: storage
        target: {type: Utilization, averageUtilization: 80}
  behavior:
    scaleUp:
      policies:
        - {type: Percent, value: 20}
        - {type: GiB, value: 5}
```

The chart value is `persistentVolumeClaimAutoscalers`. See also [statefulset.yaml](../../examples/storage/statefulset.yaml) and [persistent-volume-claim.yaml](../../examples/storage/persistent-volume-claim.yaml).

## Design

It combines [gardener/pvc-autoscaler](https://github.com/gardener/pvc-autoscaler) and [topolvm/pvc-autoresizer](https://github.com/topolvm/pvc-autoresizer).

## Volumes only grow

Every resize is permanent. Set `maxCapacity` to the size you are willing to pay for.

## Metrics backend

| Setting | Prometheus in the cluster | Central Mimir |
| --- | --- | --- |
| `metrics.url` | `http://prometheus-operated.monitoring:9090` | `http://mimir-gateway.monitoring` (the `/prometheus` prefix is probed) |
| `metrics.tenantId` | empty | the tenant, sent as `X-Scope-OrgID` |
| `metrics.labelSelector` | empty | the label of this cluster, such as `cluster: prd` |

A claim no Pod mounts has no series and reports `FailedGetResourceMetric`.

| Utilization | Used | Capacity |
| --- | --- | --- |
| `storage` | `kubelet_volume_stats_used_bytes` | `kubelet_volume_stats_capacity_bytes` |
| `inodes` | `kubelet_volume_stats_inodes_used` | `kubelet_volume_stats_inodes` |

A claim does not grow again until kubelet reports more than `status.claims[].capacityAtLastScale`.

## Spec

| Field | Default | Description |
| --- | --- | --- |
| `scaleTargetRef.kind` | required | `StatefulSet` or `PersistentVolumeClaim` |
| `scaleTargetRef.name` | required | Name in the autoscaler's namespace |
| `maxCapacity` | required | Upper bound of a claim, at least `1Gi` |
| `metrics` | `storage` at 80 | `storage` and `inodes`, each once. Either one crossing its target grows the claim |
| `behavior.scaleUp.selectPolicy` | `Max` | `Max` or `Min` of the policy steps, or `Disabled` |
| `behavior.scaleUp.policies` | 10 percent and 1 GiB | `Percent` of the capacity (rounded up to whole GiB) or a fixed `GiB` step |
| `behavior.scaleUp.cooldownDuration` | `30m` | Minimum time between two resizes of a claim, at least `1m` |

EBS accepts four modifications per volume in a rolling 24 hours. A resize past that limit stays `ResizeInProgress` until the window allows it.

## Validation

The API server rejects an invalid spec. An invalid one stored before a CRD upgrade reports `InvalidSpec`.

## StorageClass pre-check

Every `StorageClass` of a target claim or `volumeClaimTemplate` must exist and set `allowVolumeExpansion: true`. Otherwise `AbleToScale` turns `False` with the reason `VolumeExpansionNotAllowed`, and a Warning Event is recorded once. A StatefulSet without claims yet only reports `ScalingActive=False`.

## Claims Argo CD tracks

After a resize, Argo CD sees drift on a standalone claim of a chart, and its sync fails trying to shrink it. Claims from `volumeClaimTemplates` are not affected. Add to the Application for each such claim:

```yaml
spec:
  ignoreDifferences:
    - kind: PersistentVolumeClaim
      name: forklift-seaweedfs-all-in-one-data
      namespace: forklift
      jsonPointers:
        - /spec/resources/requests/storage
```

For a claim with the `argocd.argoproj.io/tracking-id` annotation, `status.claims[].trackedBy` names the Application and every resize records a `GitOpsDriftExpected` Warning Event, even when the entry exists.

## Overlapping autoscalers

When two autoscalers target the same claim, both refuse to scale it and report `AmbiguousSelector`.

## Status

`status.claims` holds the capacity, utilization, cooldown end, and latest reason of each claim.

| Reason | Meaning |
| --- | --- |
| `BelowTarget` | Every utilization is under its target |
| `SucceededRescale` | The request was raised, also an Event |
| `DryRun` | A resize was due, but `dryRun` is set |
| `Cooldown` | Waiting for `cooldownDuration` |
| `ResizeInProgress` | A previous resize is still pending |
| `AwaitingFilesystemResize` | Resized, but kubelet still reports the old size |
| `MaxCapacityReached` | Over the target, already at `maxCapacity` |
| `VolumeExpansionNotAllowed` | See [StorageClass pre-check](#storageclass-pre-check) |
| `ClaimNotBound` | Not bound, or reports no capacity |
| `FailedGetResourceMetric` | No series, or a failed query |
| `FailedRescale` | The patch was rejected |
| `ScalingDisabled` | `selectPolicy` is `Disabled` |
| `AmbiguousSelector` | See [Overlapping autoscalers](#overlapping-autoscalers) |

The conditions are `AbleToScale`, `ScalingActive`, and `ScalingLimited`.

## Conclusion

Set `maxCapacity` with care, and read each decision in `status.claims`.
