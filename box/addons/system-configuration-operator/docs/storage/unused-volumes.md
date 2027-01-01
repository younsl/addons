# Unused volume identification

An hourly scan reports claims and volumes no workload uses, as metrics, Events, and annotations. It never deletes anything. Deleting is the separate, opt-in [orphan PVC cleanup](orphan-pvc-cleanup.md).

"Unused" does not mean the data is disposable. A claim kept for a quarterly job looks the same, so review before you delete.

| Annotation | Example |
| --- | --- |
| `volume-autoscaler.sh/unused` | `true` |
| `volume-autoscaler.sh/unused-since` | `2026-08-20T03:11:00Z` |
| `volume-autoscaler.sh/unused-reason` | `no_consumer_pod` |
| `volume-autoscaler.sh/unused-days` | `7` |
| `volume-autoscaler.sh/volume-id` | `vol-0fedcba9876543210` |
| `volume-autoscaler.sh/unused-observed-at` | `2026-08-27T09:00:00Z` |

`system-configuration-storage unused` prints the same report as a table, see [cli.md](cli.md#unused).

## What counts as unused

A claim is unused when no live Pod mounts it. A completed Job's Pod does not count as live.

| Reason | What it is |
| --- | --- |
| `no_consumer_pod` | A bound claim no live Pod mounts |
| `statefulset_scaled_down` | A `volumeClaimTemplate` claim whose ordinal is outside its StatefulSet's replica range |
| `unbound` | A claim that never bound and has no Pod to trigger binding. It costs nothing yet |
| `released` | A volume whose claim was deleted under a `Retain` policy. Kubernetes never reuses or deletes it |
| `available` | A volume that has never been claimed |
| `failed` | A volume whose automatic reclamation failed |
| `missing_claim` | A volume still `Bound` to a claim that does not exist, or has a different UID |
| `bound_to_unused_claim` | A volume bound to an unused claim, reported separately |

A claim inside its StatefulSet's replica range is in use even with no Pod. It is matched by the name `<template>-<statefulset>-<ordinal>`.

## The grace period

Nothing is reported until it has been continuously unused for 24 hours, which filters out workloads between two Pods.

<p align="center"><a href="../assets/storage/unused-volumes.svg"><img src="../assets/storage/unused-volumes.png" alt="A claim is reported only after 24 hours without a live Pod" width="760"></a></p>

The annotations appear from the first pass, because the clock lives in `unused-since`. Metrics, logs, and Events wait for the threshold.

## Knowing the scan is running

The findings gauges keep their last values even after the scan stops, so watch these:

| Metric | What it answers |
| --- | --- |
| `volume_autoscaler_unused_scan_total` | Whether the loop ticks. Counts attempts, not outcomes |
| `volume_autoscaler_unused_scan_failure_total` | How many passes failed. A single object that fails counts in `error_total{stage="pv_annotate"}` instead |
| `volume_autoscaler_unused_scan_last_success_timestamp_seconds` | How current the report is. Alert on `time()` minus this |
| `volume_autoscaler_leader` | Which replica runs the loops. A follower publishes no activity, so a liveness alert must take this into account |

See [metrics.md](metrics.md) for the alert expression and example queries.

## No configuration

The interval (1 hour), the threshold (24 hours), and the rules above are constants, and every namespace is in scope. Only the global `dryRun` applies, which suppresses the annotations and Events but not the report.

The ClusterRole always holds `list` on `pods` and `statefulsets`, and `get`, `list`, and `patch` on `persistentvolumeclaims` and `persistentvolumes`. It holds no `delete` unless cleanup is enabled. No AWS permission is needed. Outside a cluster the loop does not start.

## Kubernetes Events

Both are `Normal`, in the claim's namespace, or in `default` for a PersistentVolume.

| Reason | When |
| --- | --- |
| `UnusedVolumeDetected` | Every pass, for every reported finding. Repeats raise the count of one Event |
| `UnusedVolumeCleared` | Once, on the pass that erases the mark |

The API server expires Events after `--event-ttl` (one hour by default), so one can lapse between passes. The annotation and the metrics are the durable record.

See [designs/unused-volume-identification.md](designs/unused-volume-identification.md) for why the scan identifies rather than deletes.

## Conclusion

Every finding is a prompt for an operator to review. Read it from the annotations or the metrics, and alert on the age of the last successful scan.
