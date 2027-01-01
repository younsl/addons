# How it works

How the resize loop finds, measures, and grows a root volume, and what it leaves behind on the cluster.

## Architecture

![Architecture](../assets/storage/architecture.svg)

## Resize flow

Each pass processes every instance that exactly one [InstanceVolumeAutoscaler](instance-volume-autoscaler.md) targets, in parallel up to `reconcileConcurrency`. An instance no autoscaler targets is left alone, and one that two target is refused (`AmbiguousSelector`).

1. **Measure**: run `df` over SSM Run Command (read-only).
2. **Decide**: skip if usage is below the `averageUtilization` target.
3. **Resolve**: find the root EBS volume and its current size.
4. **Guard**: skip if the volume was modified within the cooldown (at least 6 hours, which keeps it within the EBS limit of four modifications per 24 hours) or if the target size would exceed `maxCapacity`.
5. **Grow**: call `ec2:ModifyVolume`. Each `behavior.scaleUp` policy proposes a step, `selectPolicy` takes the largest (`Max`) or smallest (`Min`), and a step is at least 1 GiB.
6. **Wait**: poll until the modification reaches `optimizing`, when extending the filesystem is safe.
7. **Extend**: run `growpart` and `resize2fs` over SSM Run Command.
8. **Verify**: measure again and log before and after.
9. **Report**: write each autoscaler's status.

`dryRun: true` stops after the decision and never mutates anything.

## SSM execution context

SSM Run Command (`SendCommand` with `AWS-RunShellScript`) runs as **root** by default, unlike Session Manager, so the resize needs no `sudo`. The script falls back to `sudo` on hardened AMIs that run commands as a non-root user.

## Kubernetes Events

| Object | Events |
| --- | --- |
| InstanceVolumeAutoscaler | `SuccessfulRescale`, `FailedRescale`, and the Warning `AmbiguousSelector` on overlapping autoscalers |
| Controller Pod | `ResizeStarted`, `ResizeCompleted`, `ResizeFailed` |
| Node | `VolumeModified`, `VolumeModifyFailed`, only when the throughput recommender has evaluated the Node. They name every dimension changed or rejected |

The chart's ClusterRole grants create, patch, and update on Events. Read them with `kubectl describe` or `kubectl -n <namespace> get events`.

## High availability

The storage Deployment has its own Lease, so only the leader reconciles and one volume never gets concurrent `ModifyVolume` calls. See [High availability](../installation.md#high-availability).

A leader that stops drops the pass in progress. If that happens after `ModifyVolume` and before the filesystem is extended, the filesystem keeps its old size, and the next leader waits for the volume's cooldown to end. Extend the filesystem by hand when the disk cannot wait that long.

![High availability with two replicas and a Lease](../assets/storage/high-availability.svg)

## Annotations

Every key lives under the `volume-autoscaler.sh/` prefix:

| Object | Keys | Written by |
|--------|------|------------|
| PersistentVolumeClaim, PersistentVolume | `unused`, `unused-since`, `unused-reason`, `unused-days`, `volume-id`, `unused-observed-at` | [Unused volume identification](unused-volumes.md) |
| PersistentVolumeClaim | `orphan-pvc-delete-after` (a display copy of the [cleanup state](orphan-pvc-cleanup.md#state)) | [Orphan PVC cleanup](orphan-pvc-cleanup.md) |
| PersistentVolumeClaim | `orphan-pvc-cleanup` | The operator, to opt a claim out |
| PersistentVolumeClaim | `final-snapshot` (a label) | [Final snapshot](orphan-pvc-cleanup.md#final-snapshot) |
| Node | `protective-cordon` | [Protective auto-cordon](protective-auto-cordon.md) |
| Node | `volume-id`, `throughput-*`, `iops-*` | [Node throughput recommendations](throughput-recommendation.md) |

volume-autoscaler 0.1.0 used the prefix `volume-autoscaler/`. The controllers still read its `unused-since` and `protective-cordon`, and remove every old key on the next write to the object.

## Conclusion

A volume grows only when usage reaches the target and neither the cooldown nor `maxCapacity` blocks it, and only the leader modifies it. Use `dryRun: true` to see what the addon would do first.
