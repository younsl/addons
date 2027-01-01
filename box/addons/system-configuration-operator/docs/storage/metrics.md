# Metrics

## Overview

The storage Deployment serves these metrics at `/metrics` on port 8080 (`http`), and the chart value `podMonitor.enabled` scrapes them.

## Background

One scan over the instances is a **reconcile pass**. Each instance goes through these stages, the values of the `stage` label on `volume_autoscaler_error_total`: `discover`, `measure`, `cooldown`, `modify`, `wait` (until the modification reaches `optimizing`), and `resize`.

<p align="center"><a href="../assets/volume-path.svg"><img src="../assets/volume-path.png" alt="A root volume grows first, and its filesystem follows over SSM" width="760"></a></p>

## Metrics

All names start with `volume_autoscaler_`, so `{__name__=~"volume_autoscaler_.*"}` finds everything.

### volume_autoscaler_root_usage_percent

- Type: Gauge
- Labels: `instance_id`, `device`, `volume_id`, `name` (the instance `Name` tag)

Root filesystem usage of one instance in the last completed pass. A scrape never triggers a measurement. A terminated instance loses its series on the next pass. An instance whose measurement failed has none until a later pass measures it, counted as `stage="measure"`. A pass that fails to discover instances keeps the previous values.

### volume_autoscaler_root_volume_size_gib

- Type: Gauge
- Labels: `instance_id`, `device`, `volume_id`, `name`

Root EBS volume size in GiB for every discovered instance, paused ones included. A resize in the pass reports the new size.

### volume_autoscaler_resize_total

- Type: Counter
- Labels: `result`, `policy`

Resize attempts per InstanceVolumeAutoscaler (`policy` is its name). `success` counts only after the filesystem is fully extended, `failure` any error in `modify`, `wait`, or `resize`.

### volume_autoscaler_skip_total

- Type: Counter
- Labels: `reason`, `policy`

Instances evaluated but not resized.

| Reason | Meaning |
|--------|---------|
| `below_threshold` | Usage is under the `averageUtilization` target. Normal, grows on every pass |
| `max_size` | The target size would exceed `maxCapacity`. With high `root_usage_percent` the disk is stuck and needs a manual size bump |
| `cooldown` | The volume was modified within its cooldown (at least 6 hours) or is still modifying |
| `dry_run` | `dryRun` is enabled, the change was only logged |
| `paused` | `behavior.scaleUp.selectPolicy: Disabled`, the instance is never measured |
| `ambiguous` | More than one autoscaler targets the instance, so none scales it (one count per autoscaler) |

### volume_autoscaler_policy_instances

- Type: Gauge
- Labels: `policy`

Instances each InstanceVolumeAutoscaler reconciles in the latest pass. `0` means it targets nothing or is held back as ambiguous. Instances no autoscaler targets are not counted.

### volume_autoscaler_error_total

- Type: Counter
- Labels: `stage`

Errors by the stage they happened in:

| Source | `stage` |
| --- | --- |
| Resize pass | `discover`, `measure`, `cooldown`, `modify`, `wait`, `resize` |
| Throughput recommender | `node_list`, `query_peak`, `query_samples`, `describe_volumes`, `describe_instance_types`, `annotate` |
| [Protective auto-cordon](protective-auto-cordon.md) | `protective_cordon` |
| Unused volume scan | `pv_inventory` (fails the pass), `pv_annotate` (the pass goes on) |
| Orphan PVC cleanup | `orphan_pvc_cleanup_references`, `orphan_pvc_cleanup_state`, `orphan_pvc_cleanup_recheck`, `orphan_pvc_final_snapshot_preflight`, `orphan_pvc_final_snapshot`, `orphan_pvc_delete` |

### volume_autoscaler_reconcile_total

- Type: Counter
- Labels: none

Reconcile passes started, one per `reconcileInterval` (default `5m`). If it stops growing, the loop has stalled.

### volume_autoscaler_protective_cordon_total

- Type: Counter
- Labels: `action` (`cordon` or `uncordon`), `result` (`success` or `failure`)

Protective auto-cordon changes on Nodes. Only populated when an autoscaler targets EKS nodes. Dry runs count nothing. Alert on any `result="failure"`: a failed cordon leaves the Node open to new Pods, a failed uncordon keeps it closed. A cordon never followed by an uncordon is a Node whose disk cannot get back under the threshold.

### volume_autoscaler_node_throughput_current_mibps

- Type: Gauge
- Labels: `node`, `instance_id`, `volume_id`

Provisioned EBS throughput of the volume attached to a Node, in MiB/s. This and the next two gauges are exported only with `throughputRecommendation.enabled` and reset on every recommender pass.

### volume_autoscaler_node_throughput_observed_peak_mibps

- Type: Gauge
- Labels: `node`, `instance_id`, `volume_id`

Observed peak throughput over the observation window (the configured quantile, not the mean).

### volume_autoscaler_node_throughput_recommended_mibps

- Type: Gauge
- Labels: `node`, `instance_id`, `volume_id`

Recommended throughput in MiB/s. Equals the current value when no change is recommended.

### volume_autoscaler_recommendation_total

- Type: Counter
- Labels: `action` (`increase`, `decrease`, `none`, or `unknown`), `reason`

Recommendations published. The reasons, such as `clamped_to_instance_bandwidth`, are in [designs/ebs-throughput-recommendation.md](designs/ebs-throughput-recommendation.md).

### volume_autoscaler_throughput_apply_total

- Type: Counter
- Labels: `result`

Combined size, throughput, and IOPS requests sent to EC2. Only populated with `throughputRecommendation.applyOnResize`. `applied` means the request succeeded, `fallback_size_only` that it was rejected and the resize was retried without the throughput change.

### volume_autoscaler_throughput_apply_skip_total

- Type: Counter
- Labels: `reason`

Size modifications sent without a throughput change. Dry runs and `applyOnResize: false` count nothing.

| Reason | Meaning |
|--------|---------|
| `no_recommendation` | The volume was never evaluated (standalone instance, multiple attached volumes, node too young) |
| `stale` | The recommendation is older than 2 recommender intervals, so the recommender has stopped. The one reason to alert on |
| `not_increase` | A fresh recommendation asks for no raise. Healthy |

### volume_autoscaler_recommender_reconcile_total

- Type: Counter

Recommender passes started. Absent when the recommender is disabled.

### volume_autoscaler_unused_pvc_info

- Type: Gauge (always `1`)
- Labels: `namespace`, `name`, `volume_name`, `volume_id`, `storage_class`, `reason`

One series per reported unused claim. `reason` is `no_consumer_pod`, `statefulset_scaled_down`, or `unbound`. `volume_id` is empty when the claim never bound or is not EBS-backed.

### volume_autoscaler_unused_pv_info

- Type: Gauge (always `1`)
- Labels: `name`, `volume_id`, `storage_class`, `reason`, `reclaim_policy`, `claim_namespace`, `claim_name`

One series per reported unused volume. `reason` is `released`, `available`, `failed`, `missing_claim`, or `bound_to_unused_claim`. The claim labels are empty for a volume that was never claimed. Kubernetes never cleans up a `released` volume under `Retain`.

### volume_autoscaler_unused_pvc_age_seconds

- Type: Gauge
- Labels: `namespace`, `name`

How long a claim has been continuously unused. Only claims unused for at least 24 hours are exported.

### volume_autoscaler_unused_pvc_capacity_bytes

- Type: Gauge
- Labels: `namespace`, `name`

Provisioned capacity of the same claim.

### volume_autoscaler_unused_pv_age_seconds

- Type: Gauge
- Labels: `name`

How long a volume has been continuously unused.

### volume_autoscaler_unused_pv_capacity_bytes

- Type: Gauge
- Labels: `name`

Provisioned capacity of the same volume.

#### Why identity and measurement are separate series

A `reason` label on the value series would restart them on every reason change. Join the `_info` labels with `group_left` instead, see [Example queries](#example-queries).

### volume_autoscaler_unused_objects

- Type: Gauge
- Labels: `kind` (`persistentvolumeclaim` or `persistentvolume`), `reason`

Objects the latest scan reported. Every known reason is published, `0` included. Alert on this one, not on the per-object series.

### volume_autoscaler_unused_objects_capacity_bytes

- Type: Gauge
- Labels: `kind`, `reason`

Total capacity those objects hold.

### volume_autoscaler_unused_scan_total

- Type: Counter

Scan passes started, failed ones included.

### volume_autoscaler_unused_scan_failure_total

- Type: Counter

Scan passes that ended in an error.

### volume_autoscaler_unused_scan_last_success_timestamp_seconds

- Type: Gauge

Unix time of the last scan pass without an error, `0` until the first one. The findings gauges keep their last values when the scanner stops, so only the age of this one tells a fresh report from a frozen one. The scan runs every hour (not configurable), so this alerts after two missed passes. It also fires on the zero value before the first pass unless you guard against it.

```promql
(time() - max by (cluster) (
  volume_autoscaler_unused_scan_last_success_timestamp_seconds
    and on (pod) volume_autoscaler_leader == 1
)) > 3 * 3600
```

### volume_autoscaler_unused_scan_duration_seconds

- Type: Gauge

Duration of the most recent scan pass, successful or not.

### volume_autoscaler_orphan_pvc_cleanup_total

- Type: Counter
- Since: 0.2.0
- Labels: `action`

[Orphan PVC cleanup](orphan-pvc-cleanup.md) actions.

| Action | Counts |
| --- | --- |
| `scheduled`, `canceled` | Deadlines written and removed |
| `deleted` | Claims deleted |
| `skipped_in_use` | Claims a Pod mounted again right before the delete |
| `deferred` | Claims past their deadline held back by `maxDeletionsPerPass` |
| `snapshot_started`, `snapshot_pending` | [Final snapshot](orphan-pvc-cleanup.md#final-snapshot) backups created, and passes spent waiting for one |
| `failed` | Recheck, final snapshot, and delete errors |
| `dry_run` | What a dry run would have scheduled or deleted |

### volume_autoscaler_orphan_pvc_cleanup_scheduled

- Type: Gauge
- Since: 0.2.0

Claims scheduled for deletion and not yet deleted, `0` while cleanup is disabled. Alert above 0 to review deletions before their notice runs out.

### volume_autoscaler_claim_utilization_percent

- Type: Gauge
- Labels: `namespace`, `persistentvolumeclaim`, `autoscaler`, `resource` (`storage` or `inodes`)

Latest utilization of a claim a PersistentVolumeClaimAutoscaler targets, from `kubelet_volume_stats_*`. No measurement, no series.

### volume_autoscaler_claim_capacity_bytes

- Type: Gauge
- Labels: `namespace`, `persistentvolumeclaim`, `autoscaler`

The claim's `status.capacity.storage`.

### volume_autoscaler_claim_resize_total

- Type: Counter
- Labels: `namespace`, `autoscaler`, `result` (`success` or `failure`)

Claim resize requests. A failure is a rejected patch, not a failed expansion in the CSI driver.

### volume_autoscaler_claim_skip_total

- Type: Counter
- Labels: `namespace`, `autoscaler`, `reason`

Claims evaluated without a resize request, by [reason](persistent-volume-claim-autoscaler.md#status).

### volume_autoscaler_claim_reconcile_total

- Type: Counter
- Labels: `namespace`, `autoscaler`, `result` (`success` or `error`)

PersistentVolumeClaimAutoscaler reconciles. An error is a Kubernetes API failure. A metrics backend failure is a success that reports `FailedGetResourceMetric`.

### volume_autoscaler_build_info

- Type: Info
- Labels: `version`, `revision`, `rust_version`

Always `1`. Image version, Git commit, and Rust toolchain of the running build.

### volume_autoscaler_leader

- Type: Gauge

`1` on the replica that runs the loops, `0` on every other. Without leader election, or in a local run without `POD_NAME`, the process reports `1`. Inside a cluster a missing `POD_NAME` or `POD_NAMESPACE` fails startup. A follower publishes no scan, resize, or reconcile activity, so scope every liveness alert with `and on (pod) volume_autoscaler_leader == 1`.

## Example queries

| Question | Expression |
| --- | --- |
| Instances above 80% | `volume_autoscaler_root_usage_percent > 80` |
| Errors by stage | `sum by (stage) (rate(volume_autoscaler_error_total[1h]))` |
| Nodes wanting more throughput | `volume_autoscaler_node_throughput_recommended_mibps > volume_autoscaler_node_throughput_current_mibps` |
| Largest unused claims | `topk(10, volume_autoscaler_unused_pvc_capacity_bytes)` |

Unused volumes with every label (claims join on `namespace, name` the same way):

```promql
volume_autoscaler_unused_pv_capacity_bytes
  * on (name) group_left (volume_id, storage_class, reason, reclaim_policy, claim_namespace, claim_name)
    volume_autoscaler_unused_pv_info
```

Total GiB held by unused objects, without counting a claim and its volume twice:

```promql
sum(volume_autoscaler_unused_objects_capacity_bytes{kind="persistentvolumeclaim"}) / 1024^3
  + sum(volume_autoscaler_unused_objects_capacity_bytes{kind="persistentvolume", reason!="bound_to_unused_claim"}) / 1024^3
```

## Alert rules

The chart creates a PrometheusRule from `prometheusRule.groups`, off and empty by default. The values below are a starting point. They need `podMonitor.enabled` and the PrometheusRule CRD in the cluster.

```yaml
prometheusRule:
  enabled: true
  additionalLabels:
    release: kube-prometheus-stack
  groups:
    - name: storage
      rules:
        - alert: VolumeAutoscalerDown
          expr: |-
            absent(volume_autoscaler_leader == 1)
          for: 10m
          labels:
            severity: critical
          annotations:
            summary: The storage controllers are not running
            description: '[{{ $externalLabels.cluster }}] No controller replica is active, so no volume or claim grows. Check the Pods, the leader Lease, and the scrape target.'
        - alert: VolumeAutoscalerReconcileStalled
          expr: |-
            sum by (cluster, namespace, job) (increase(volume_autoscaler_reconcile_total[30m])) == 0
            and
            sum by (cluster, namespace, job) (volume_autoscaler_reconcile_total) > 0
          for: 10m
          labels:
            severity: critical
          annotations:
            summary: The storage controllers stopped reconciling instances
            description: '[{{ $externalLabels.cluster }}] {{ $labels.namespace }}/{{ $labels.job }} started no reconcile pass, so root volumes do not grow. Check the controller logs and restart it if the loop hangs.'
        - alert: VolumeAutoscalerResizeFailing
          expr: |-
            sum by (cluster, namespace, policy) (increase(volume_autoscaler_resize_total{result="failure"}[1h])) > 0
          for: 5m
          labels:
            severity: warning
          annotations:
            summary: Root volume resize is failing
            description: '[{{ $externalLabels.cluster }}] Resizes of InstanceVolumeAutoscaler {{ $labels.policy }} fail. Check the controller logs for the failed stage, then the IAM policy, the EBS modification state, or the SSM Agent.'
        - alert: VolumeAutoscalerClaimResizeFailing
          expr: |-
            sum by (cluster, namespace, exported_namespace, autoscaler) (increase(volume_autoscaler_claim_resize_total{result="failure"}[1h])) > 0
          for: 5m
          labels:
            severity: warning
          annotations:
            summary: PersistentVolumeClaim resize is failing
            description: '[{{ $externalLabels.cluster }}] Resizes of PersistentVolumeClaimAutoscaler {{ $labels.exported_namespace }}/{{ $labels.autoscaler }} are rejected. Check its status, the RBAC of the controller, and the StorageClass.'
        - alert: VolumeAutoscalerInstanceMaxCapacity
          expr: |-
            sum by (cluster, namespace, policy) (increase(volume_autoscaler_skip_total{reason="max_size"}[30m])) > 0
          for: 15m
          labels:
            severity: warning
          annotations:
            summary: Root volume cannot grow past maxCapacity
            description: '[{{ $externalLabels.cluster }}] An instance of InstanceVolumeAutoscaler {{ $labels.policy }} is over its target and already at maxCapacity. Raise maxCapacity or free disk space.'
        - alert: VolumeAutoscalerClaimMaxCapacity
          expr: |-
            sum by (cluster, namespace, exported_namespace, autoscaler) (increase(volume_autoscaler_claim_skip_total{reason="MaxCapacityReached"}[30m])) > 0
          for: 15m
          labels:
            severity: warning
          annotations:
            summary: PersistentVolumeClaim cannot grow past maxCapacity
            description: '[{{ $externalLabels.cluster }}] A claim of PersistentVolumeClaimAutoscaler {{ $labels.exported_namespace }}/{{ $labels.autoscaler }} is over its target and already at maxCapacity. Raise maxCapacity or free space.'
```

- With `storage.reconcileInterval` above 10 minutes, widen the 30 minute window of `VolumeAutoscalerReconcileStalled`.
- The claim rules read the claim namespace from `exported_namespace`, the name Prometheus gives it with the default `honorLabels: false`.
- The [push alerts](alerting.md) also report a failed resize when `storage.alertmanager.notifyOn` includes failures. Keep one of the two.

## Conclusion

Start with alerts on failed resizes, a stalled `reconcile_total`, and `skip_total{reason="max_size"}` with high `root_usage_percent`, which marks a disk stuck at its ceiling.
