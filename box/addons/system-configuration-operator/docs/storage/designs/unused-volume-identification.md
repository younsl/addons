# Unused volume identification

| Status | Category | Since |
| --- | --- | --- |
| implemented, on by default as `unused-volume-scan` in `controllers`, no other configuration | cost | 0.1.0 |

A deleted Deployment leaves its claim behind, a scaled-down StatefulSet keeps the claims it no longer uses, and a `Retain` volume outlives its claim. Each keeps billing at full provisioned size and nothing reports it. This loop finds those objects and says so. It never deletes one.

## Why identification is the whole feature

"Unused" means no live Pod mounts the claim now. It says nothing about the data: a claim of a quarterly batch job and one nobody will read again look the same from inside the cluster, and a deletion is the one action no later pass can undo. The information that separates them lives with whoever created the workload. So the scan only lists and patches, needs no `delete` verb, and leaves the decision to an operator, who reads the verdict as an annotation with kubectl.

It calls no AWS API and adds no IAM permission. The EBS volume ID comes from the PersistentVolume's `spec.csi.volumeHandle`.

## Architecture

![Scan pass](../../assets/storage/unused-volume-identification.svg)

A pass runs every hour on the leader and makes four paginated list calls (PVCs, PVs, Pods, StatefulSets), whatever the number of objects. Classification is a pure function over that snapshot. Claims go first, because the verdict of a bound volume depends on its claim.

## What counts as unused

A claim is unused when no live Pod mounts it, with two refinements:

- **Terminal Pods are not consumers.** A `Succeeded` or `Failed` Pod mounts nothing, and counting it would hide the claim of every finished Job.
- **A StatefulSet replica slot is a consumer, even with no Pod.** A claim whose ordinal is inside `[spec.ordinals.start, start+replicas)` is in use, or a rolling update would report the whole StatefulSet. A claim outside the range is a scale-down leftover, reported as `statefulset_scaled_down`. Kubernetes keeps it on purpose so a scale-up reattaches the same data, which makes it the leak that stays unnoticed longest.

Slots are matched by the `<template>-<statefulset>-<ordinal>` name, because StatefulSet claims carry no owner reference. A name without an integer ordinal (`data-pg-backup`) is an ordinary claim.

| Reason | Kind | What it is |
|--------|------|------------|
| `no_consumer_pod` | PVC | A bound claim no live Pod mounts |
| `statefulset_scaled_down` | PVC | A template claim outside its StatefulSet's replica range |
| `unbound` | PVC | Never bound, and no Pod to trigger binding. Costs nothing yet |
| `released` | PV | Claim deleted under `Retain`. Never reused, never deleted |
| `available` | PV | Never claimed |
| `failed` | PV | Automatic reclamation failed |
| `missing_claim` | PV | Still `Bound` to a claim that does not exist, or exists with a different UID |
| `bound_to_unused_claim` | PV | Bound to a claim that is itself unused |

- `missing_claim` skips the UID check when `claimRef` has no UID, which means the volume was pre-bound by hand.
- A volume bound to an unused claim is reported on its own, so summing both kinds double counts. Exclude `reason="bound_to_unused_claim"` from totals.
- A `Pending` volume is not unused, because its provisioning is in flight.

## The grace period and where its clock lives

Nothing is reported until it has been unused for `minUnusedAge` (24h) without a break, since most of what one pass sees as unused is a workload between two Pods. The clock lives in the object's own `unused-since` annotation, because process memory would reset it on every restart, failover, or rollout.

- **Annotations** are written from the first pass that sees an object unused, or the clock would never start. **Metrics and info logs** wait for the threshold.
- A timestamp that does not parse or lies in the future restarts the clock at now.
- An object back in use loses every key on the next pass. A stale "unused" mark on a live claim is an invitation to delete live data.
- `unused-observed-at` is rewritten only when a value changed or 24h have passed, so a current reading differs from a stopped scanner. Objects in use are not written at all.
- `unused-days` is written because `custom-columns` cannot subtract timestamps.

## Observability

All series are gauges except the last, a counter:

| Series | Labels | Use |
| --- | --- | --- |
| `volume_autoscaler_unused_pv_info` | `name`, `volume_id`, `storage_class`, `reason`, `reclaim_policy`, `claim_namespace`, `claim_name` | Listing, always `1` |
| `volume_autoscaler_unused_pvc_info` | `namespace`, `name`, `volume_name`, `volume_id`, `storage_class`, `reason` | Listing, always `1` |
| `volume_autoscaler_unused_pv_age_seconds`, `volume_autoscaler_unused_pv_capacity_bytes` | `name` | Values per volume |
| `volume_autoscaler_unused_pvc_age_seconds`, `volume_autoscaler_unused_pvc_capacity_bytes` | `namespace`, `name` | Values per claim |
| `volume_autoscaler_unused_objects`, `volume_autoscaler_unused_objects_capacity_bytes` | `kind`, `reason` | Summary, the series to alert on. A reason with no match reads `0` |
| `volume_autoscaler_unused_scan_total` | | Pass starts, the liveness signal |

- `claim_namespace` and `claim_name` name the workload that left a `released` volume behind.
- The per-object gauges carry a name label and are too wide for an alert rule.
- Values and descriptions are separate series, so an age series does not restart when the reason changes. Join them with `group_left`.
- The per-object gauges are cleared at the start of every pass, so a deleted claim does not stay exported.
- A claim's capacity comes from `status.capacity`, or `spec.resources.requests` when it never bound.

## Why there is nothing to configure

`Interval` (1 hour) and `MinUnusedAge` (24 hours) are constants and every namespace is in scope. The scan is advisory and costs four list calls an hour, so a knob could only configure it into reporting nothing. A namespace filter was rejected too: a report someone narrowed and forgot is worse than a longer one filtered in the query. Startup logs print the effective values, the scope, and what the loop reads and writes. The global `dryRun` suppresses the annotations and the Events, and the scan still reports.

## Kubernetes Events

The verdict is also an Event on the object, visible in `kubectl describe pvc`. Both are `Normal`, since a Warning on every unused claim would drown the ones that mean something is failing.

| Event | When |
| --- | --- |
| `UnusedVolumeDetected` | Every pass while the finding stands. Repeats raise the count of one Event |
| `UnusedVolumeCleared` | Once, on the pass that erases the mark |

`--event-ttl` and the scan interval are both one hour by default, so the standing Event can lapse briefly between passes. The annotation and the metrics are the durable record.

## Why not an admission webhook or a CRD

- **Admission webhook**: misses every claim orphaned before it was installed, and sits in the request path of every delete.
- **CRD**: a second controller with its own lifecycle, for a state the annotation and the metric already show. It becomes the right choice once history or a per-object workflow is needed.

## What this deliberately does not do

- **No deletion.** Deleting claims is a separate, opt-in feature, see [orphan-pvc-cleanup.md](orphan-pvc-cleanup.md).
- **No EBS volumes without a PersistentVolume.** No Kubernetes object is left to classify. Finding them takes an EC2 `DescribeVolumes` sweep on the `kubernetes.io/created-for/pvc/*` tags.
- **No configuration at all**, as explained in [Why there is nothing to configure](#why-there-is-nothing-to-configure).
- **No alerting integration.** Set a threshold on `unused_objects` in your own alerting rules.

## Conclusion

The scanner reports unused claims and volumes and never deletes them, because "unused" describes the cluster and not the data. Its 24-hour clock lives in the `unused-since` annotation and survives restarts, and `volume_autoscaler_unused_objects` is the series to alert on.
