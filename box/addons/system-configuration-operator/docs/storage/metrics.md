# Metrics

## Overview

This document explains the Prometheus metrics that the storage controllers of system-configuration-operator
exposes. It describes what each metric means, which labels it carries, and how
you can use it to watch the addon in production.

Read this if you are:

- A platform or DevOps engineer who runs this addon and wants to build
  dashboards or alerts.
- An on-call engineer who needs to check whether disk resizes are working.
- Anyone who wants to understand the numbers on the `/metrics` endpoint.

You do not need to read the source code to follow this document. Basic
familiarity with Prometheus and PromQL is enough.

## Background

The addon runs as a long-lived [Deployment][k8s-deployment] inside EKS. On a fixed interval it
scans standalone EC2 instances, measures their root disk usage, and grows the
root EBS volume when usage crosses a threshold. One full scan is called a
**reconcile pass**, and each instance inside a pass goes through several
**stages** in order:

1. `discover` find the target instances and their root volumes.
2. `measure` run `df` over SSM and read the root usage percent.
3. `cooldown` check that the volume is not inside its cooldown (at least 6 hours) or still modifying.
4. `modify` call `ec2:ModifyVolume` to grow the volume.
5. `wait` poll until the modification reaches the `optimizing` state.
6. `resize` extend the filesystem with `growpart` and `resize2fs`.

The storage Deployment serves these metrics at `/metrics` on port 8080 (`http`). The chart value `podMonitor.enabled` scrapes them. Prometheus
scrapes that endpoint on its own schedule. All metric names share the prefix
`volume_autoscaler_`.

A short reminder on metric types:

- A **gauge** is a value that can go up and down, like a temperature. It always
  reports the latest reading.
- A **counter** only goes up. It resets to zero when the process restarts. You
  usually look at how fast it grows with `rate()`, not at its raw value.

## Metrics

Every metric name follows the [Prometheus naming
conventions](https://prometheus.io/docs/practices/naming/) and is built from
three parts:

```
volume_autoscaler_<subject>_<unit or suffix>
```

- `volume_autoscaler_` is the prefix of the storage controllers (the Prometheus
  "namespace"), kept from the volume-autoscaler addon they come from. It scopes every metric to this addon, so names never collide
  with other exporters and `{__name__=~"volume_autoscaler_.*"}` finds
  everything the addon exposes.
- `<subject>` says what is measured, for example `root_usage`, `root_volume_size`,
  or `resize`.
- The last part encodes the unit or the type convention: gauges end with their
  unit (`_percent`, `_gib`) or a plain noun (`_instances`), and counters always
  end with `_total`.

So `volume_autoscaler_root_volume_size_gib` reads as: this addon's root
volume size, in GiB.

### volume_autoscaler_root_usage_percent

- Type: Gauge
- Labels: `instance_id`, `device`, `volume_id`, `name`

The root filesystem usage percent for one instance, measured in the last
completed reconcile pass. A value of `85` means the root disk was 85% full at
that measurement.

Both per-instance gauges are served from a snapshot of the last completed pass,
the way the Prometheus exporter guidelines recommend for values that are
expensive to read: measuring takes an SSM round trip, so a scrape never triggers
one. A pass collects its readings and replaces the snapshot when it ends, so a
scrape never sees a half-finished pass. An instance that is no longer discovered,
such as a terminated one, has no series from the next pass on. An instance whose
measurement failed in the last pass has no usage series until a later pass
measures it, and the failure is counted in `volume_autoscaler_error_total` with
`stage="measure"`. A pass that fails to discover instances keeps the previous
snapshot.

The labels tell you exactly which disk the reading belongs to:

| Label | Meaning |
|-------|---------|
| `instance_id` | EC2 instance ID, for example `i-0abc123` |
| `device` | Root device name, for example `/dev/xvda` |
| `volume_id` | Root EBS volume ID, for example `vol-0abc123` |
| `name` | Value of the instance `Name` tag |

Use it to see which instances are close to filling up, and to confirm that usage
drops after a resize.

### volume_autoscaler_root_volume_size_gib

- Type: Gauge
- Labels: `instance_id`, `device`, `volume_id`, `name`

The root EBS volume size in GiB for one instance, from the last completed
reconcile pass. The addon records it for every discovered instance on each pass
(including paused ones, which are never measured), and a resize in that pass
reports the new size.

The size is deliberately a gauge value rather than a label: a label value change
would start a new time series on every resize and break usage history, while a
gauge keeps the series identity stable and shows each resize as a step in the
graph.

The labels are identical to `root_usage_percent`, so the two gauges join
cleanly. In a Grafana table, query both with instant table-format queries and
combine them with a Merge (or Join by field on `instance_id`) transformation to
show usage percent and volume size side by side. In PromQL you can also compute
absolute usage:

```promql
volume_autoscaler_root_volume_size_gib
  * on (instance_id, device, volume_id, name)
volume_autoscaler_root_usage_percent / 100
```

### volume_autoscaler_resize_total

- Type: Counter
- Labels: `result`, `policy`

The total number of resize attempts, split by outcome and the InstanceVolumeAutoscaler that
targets the instance. The `result` label is either `success` or `failure`. A
`success` is counted only after the filesystem is fully extended. Any failure
during `modify`, `wait`, or `resize` is counted as `failure`. The `policy` label
is the targeting InstanceVolumeAutoscaler's name.

Use it to track how many resizes happen over time, to catch a rising failure
rate, and to break both down per autoscaler.

### volume_autoscaler_skip_total

- Type: Counter
- Labels: `reason`, `policy`

The total number of instances that the addon looked at but did not resize,
grouped by why it held back and by the targeting autoscaler. The `reason` label is one
of:

| Reason | Meaning |
|--------|---------|
| `below_threshold` | Root usage was under the autoscaler's `averageUtilization` target, so nothing was needed. This is the normal healthy case and grows on every pass. |
| `max_size` | The target size would exceed the autoscaler's `maxCapacity`, so the volume was left as is. |
| `cooldown` | The volume was modified within its cooldown (at least 6 hours), or is [still modifying][ebs-monitor], so it could not be grown yet. |
| `dry_run` | `dryRun` is enabled, so the addon only logged what it would have done. |
| `paused` | The autoscaler has `behavior.scaleUp.selectPolicy: Disabled`, so the instance is out of scope and never measured. |
| `ambiguous` | More than one autoscaler targets the instance, so none of them scales it (one count per autoscaler). |

The `policy` label is the autoscaler name. This metric makes
the addon's silent decisions visible. `resize_total` and `error_total` say
nothing when an instance is above threshold but skipped, so without `skip_total`
a disk can keep filling up at the `max_size` ceiling with no signal at all.
Watch `reason="max_size"` together with `root_usage_percent` to catch volumes
that are stuck and need a manual size bump.

### volume_autoscaler_policy_instances

- Type: Gauge
- Labels: `policy`

The number of discovered instances each InstanceVolumeAutoscaler reconciles in the latest pass. The `policy` label is the autoscaler name. Every valid autoscaler is reported each pass, set to `0` when it targets nothing or is held back as ambiguous, so a `scaleTargetRef` that stops matching is immediately visible. Instances no autoscaler targets are not counted.

Use it to confirm an autoscaler's reach after a change, and to alert when one you expect to cover instances drops to `0`.

### volume_autoscaler_error_total

- Type: Counter
- Labels: `stage`

The total number of errors, grouped by the reconcile stage where each error
happened. The `stage` label is one of `discover`, `measure`, `cooldown`,
`modify`, `wait`, or `resize` (see the Background section for what each stage
does), plus `node_list`, `query_peak`, `query_samples`, `describe_volumes`,
`describe_instance_types`, and `annotate` from the throughput recommender, and `protective_cordon` when listing [Nodes][k8s-node] or writing the `ProtectiveCordon` condition for the [protective auto-cordon][k8s-cordon] fails.

This metric is more detailed than `resize_total` because it shows *where* things
break. For example, many errors with `stage="measure"` point to an SSM or
permissions problem, not a volume problem.

### volume_autoscaler_reconcile_total

- Type: Counter
- Labels: none

The total number of reconcile passes that have started. It increases by one each
interval (set by `reconcileInterval`, default `5m`).

Use it as a liveness signal. If this counter stops growing, the reconcile loop
has stalled, even if the [Pod][k8s-pod] still looks healthy.

### volume_autoscaler_protective_cordon_total

- Type: Counter
- Labels: `action`, `result`

The total number of protective auto-cordon changes on Nodes whose root filesystem usage crossed the threshold. `action` is `cordon` or `uncordon`, `result` is `success` or `failure`. Only populated when an autoscaler targets EKS nodes. Dry runs count nothing.

A cordon that is never followed by an uncordon means a Node stays unschedulable because its disk cannot get back under the threshold, usually paired with `skip_total{reason="max_size"}`. Alert on any `result="failure"`: a failed cordon leaves the Node open to new Pods, and a failed uncordon keeps it closed.

### volume_autoscaler_node_throughput_current_mibps

- Type: Gauge
- Labels: `node`, `instance_id`, `volume_id`

The provisioned EBS throughput, in MiB/s, of the volume attached to one Kubernetes
Node. Only exported when `throughputRecommendation.enabled` is true.

### volume_autoscaler_node_throughput_observed_peak_mibps

- Type: Gauge
- Labels: `node`, `instance_id`, `volume_id`

The observed peak throughput of one Node over the configured observation window
(the configured quantile of per-step throughput, not the mean). This is the demand
signal the recommendation is derived from.

### volume_autoscaler_node_throughput_recommended_mibps

- Type: Gauge
- Labels: `node`, `instance_id`, `volume_id`

The recommended throughput, in MiB/s. It equals the current value when no change is
recommended, so `recommended > current` is exactly the set of nodes with a pending
increase.

All three gauges carry the same labels on purpose, so headroom is a plain vector
match rather than a relabeling exercise. They are reset at the start of every
recommender pass: nodes are short-lived under Karpenter, and a terminated node's
last reading would otherwise stay exported and read as a live node.

### volume_autoscaler_recommendation_total

- Type: Counter
- Labels: `action`, `reason`

The total number of recommendations published. `action` is one of `increase`,
`decrease`, `none`, or `unknown`; `reason` explains it (for example
`clamped_to_instance_bandwidth`, `insufficient_samples`). The full reason list is in
[designs/ebs-throughput-recommendation.md](designs/ebs-throughput-recommendation.md).

### volume_autoscaler_throughput_apply_total

- Type: Counter
- Labels: `result`

The total number of throughput piggybacks attempted on volume size modifications,
only populated when `throughputRecommendation.applyOnResize` is enabled. An
attempt means a combined size + throughput + IOPS request was sent to EC2;
modifications that proceeded without one are counted separately in
`throughput_apply_skip_total`, the same split `resize_total` and `skip_total` use.

| Result | Meaning |
|--------|---------|
| `applied` | The combined modification succeeded. |
| `fallback_size_only` | The combined request was rejected; the resize was retried (and succeeded or failed on its own merits) without the throughput change. |

### volume_autoscaler_throughput_apply_skip_total

- Type: Counter
- Labels: `reason`

The total number of volume size modifications that proceeded without a throughput
piggyback, by reason. Only counted when a modification actually spends a slot: dry
runs and `applyOnResize: false` configurations count nothing. The label set is
fixed, so the series count does not grow with fleet size.

| Reason | Meaning |
|--------|---------|
| `no_recommendation` | The recommender has never evaluated this volume (standalone instance, multiple attached volumes, node too young). The normal case outside the recommender's scope. |
| `stale` | A recommendation exists but is older than the freshness bound (2 recommender intervals): the recommender has stopped producing while the resizer kept going. The one reason worth alerting on. |
| `not_increase` | A fresh recommendation exists and asks for no raise. The healthy steady state for in-scope volumes. |

### volume_autoscaler_recommender_reconcile_total

- Type: Counter

The total number of throughput recommender passes started, the liveness signal of
the recommender loop the way `reconcile_total` is for the resize loop. Absent when
the recommender is disabled.

### volume_autoscaler_unused_pvc_info

- Type: Gauge (always `1`)
- Labels: `namespace`, `name`, `volume_name`, `volume_id`, `storage_class`,
  `reason`

One series per reported unused [PersistentVolumeClaim][k8s-pvc], carrying every descriptive
label the report is listed by. The value is always `1`: this is an identity
series, not a measurement. `reason` is one of `no_consumer_pod`,
`statefulset_scaled_down`, or `unbound`. `volume_id` is the EBS volume behind the
claim's bound volume, empty when the claim never bound or is not EBS-backed.

Query it alone for the list of unused claims, or join it to the two value series
below for a table that also carries the numbers.

### volume_autoscaler_unused_pv_info

- Type: Gauge (always `1`)
- Labels: `name`, `volume_id`, `storage_class`, `reason`, `reclaim_policy`,
  `claim_namespace`, `claim_name`

One series per reported unused [PersistentVolume][k8s-pv]. `reason` is one of `released`,
`available`, `failed`, `missing_claim`, or `bound_to_unused_claim`.
`reclaim_policy` matters for reading the row: a `Released` volume under `Retain`
is one Kubernetes will never clean up on its own. `claim_namespace` and
`claim_name` are the claim it is or was bound to, empty for a volume that was
never claimed, and they are what lets a table listed by volume name still name
the workload that left it behind.

### volume_autoscaler_unused_pvc_age_seconds

- Type: Gauge
- Labels: `namespace`, `name`

How long a claim has been continuously unused, in seconds. Only claims unused for
at least 24 hours are exported, so a workload between two Pods never appears
here.

### volume_autoscaler_unused_pvc_capacity_bytes

- Type: Gauge
- Labels: `namespace`, `name`

The provisioned capacity of the same claim, keyed identically to the age gauge.

### volume_autoscaler_unused_pv_age_seconds

- Type: Gauge
- Labels: `name`

How long a volume has been continuously unused, in seconds.

### volume_autoscaler_unused_pv_capacity_bytes

- Type: Gauge
- Labels: `name`

The provisioned capacity of the same volume.

#### Why identity and measurement are separate series

The descriptive labels live on the `_info` series and the value gauges are keyed
by nothing but the object's own name. That split is deliberate:

- A series identity that includes `reason` restarts whenever the reason changes,
  so a range query over an object's age would break exactly when something about
  it changed. Keyed by name alone, the age series is continuous for as long as
  the object is unused.
- The label set is written once rather than duplicated across three metrics.

The cost is that a full table needs a join, which is one `group_left` (see the
example queries). The `_info` pattern is the standard Prometheus shape for
exactly this, and Grafana renders the joined result as one table.

### volume_autoscaler_unused_objects

- Type: Gauge
- Labels: `kind`, `reason`

How many objects the latest scan reported, by kind (`persistentvolumeclaim`,
`persistentvolume`) and reason. Every known reason is published on every pass, so
a reason that has stopped occurring reads as `0` rather than vanishing. This is
the series to alert on: the per-object series carry a name label and are too wide
for an alert rule.

### volume_autoscaler_unused_objects_capacity_bytes

- Type: Gauge
- Labels: `kind`, `reason`

The total capacity the reported objects hold, by kind and reason.

### volume_autoscaler_unused_scan_total

- Type: Counter

The total number of unused volume scan passes started. It is incremented before
the pass runs, so it counts attempts rather than outcomes: a pass that cannot
list the cluster still raises it. Use it for "is the loop ticking at all", and
`unused_scan_last_success_timestamp_seconds` for "is the report current".

### volume_autoscaler_unused_scan_failure_total

- Type: Counter

The total number of scan passes that ended in an error. Subtract it from
`unused_scan_total` for the number that succeeded.

This is a different unit of work from `error_total`. A pass fails as a whole when
it cannot read the cluster inventory (`error_total{stage="pv_inventory"}`), while
a per-object [annotation][k8s-annotations] failure (`error_total{stage="pv_annotate"}`) is logged,
counted, and skipped without aborting the pass. A pass can therefore raise
`error_total` several times and still succeed.

### volume_autoscaler_unused_scan_last_success_timestamp_seconds

- Type: Gauge

The Unix timestamp of the last scan pass that completed without an error, and `0`
until the first one does.

This is the health signal of the scanner, and the reason it is a timestamp rather
than a boolean `up` gauge. The findings gauges (`unused_objects`,
`unused_pvc_info`, and the rest) are reset and republished on every pass, so they
hold their last values for as long as the process lives. A scanner that stopped
running an hour ago and a cluster with nothing to report look identical in every
one of them. A boolean set at startup has the same defect: it stays `1` while the
loop is wedged. The age of this timestamp is the only thing that separates a
fresh report from a frozen one.

Alert on the age, scoped to the leader:

```promql
(time() - max by (cluster) (
  volume_autoscaler_unused_scan_last_success_timestamp_seconds
    and on (pod) volume_autoscaler_leader == 1
)) > 3 * 3600
```

The scan interval is one hour and is not configurable, so three hours is two
missed passes. Guard against the zero value if you do not want the alert to fire
during the first pass after a restart, which normally lands within seconds of
startup.

### volume_autoscaler_unused_scan_duration_seconds

- Type: Gauge

How long the most recent scan pass took, successful or not. The pass reads the
whole cluster in four list calls, so a rising value is the API server slowing
down before it starts failing outright. It is recorded for failed passes too,
because how long a pass ran before failing separates a slow API server from one
rejecting the calls.

### volume_autoscaler_orphan_pvc_cleanup_total

- Type: Counter
- Since: 0.2.0
- Labels: `action`

[Orphan PVC cleanup](orphan-pvc-cleanup.md) actions. `scheduled` and `canceled` count deadlines written and removed, `deleted` counts claims deleted, `skipped_in_use` counts claims a Pod mounted again right before the delete, `deferred` counts claims past their deadline held back by `maxDeletionsPerPass`, `snapshot_started` and `snapshot_pending` count [final snapshot](orphan-pvc-cleanup.md#final-snapshot) backups created and passes spent waiting for one, `failed` counts recheck, final snapshot, and delete errors, and `dry_run` counts what a dry run would have scheduled or deleted. Failures also raise `error_total` with stage `orphan_pvc_cleanup_references`, `orphan_pvc_cleanup_state`, `orphan_pvc_cleanup_recheck`, `orphan_pvc_final_snapshot_preflight`, `orphan_pvc_final_snapshot`, or `orphan_pvc_delete`.

### volume_autoscaler_orphan_pvc_cleanup_scheduled

- Type: Gauge
- Since: 0.2.0

The number of claims scheduled for deletion and not yet deleted after the latest scan. It reads `0` while cleanup is disabled. Alert on it to review deletions before their notice runs out:

```promql
max by (cluster) (
  volume_autoscaler_orphan_pvc_cleanup_scheduled
    and on (pod) volume_autoscaler_leader == 1
) > 0
```

### volume_autoscaler_claim_utilization_percent

- Type: Gauge
- Labels: `namespace`, `persistentvolumeclaim`, `autoscaler`, `resource` (`storage` or `inodes`)

Most recently measured utilization of a claim a PersistentVolumeClaimAutoscaler targets, from `kubelet_volume_stats_*`. A resource without a measurement has no series.

### volume_autoscaler_claim_capacity_bytes

- Type: Gauge
- Labels: `namespace`, `persistentvolumeclaim`, `autoscaler`

The claim's `status.capacity.storage`.

### volume_autoscaler_claim_resize_total

- Type: Counter
- Labels: `namespace`, `autoscaler`, `result` (`success` or `failure`)

Claim resize requests. A failure is a rejected patch, not a failed expansion in the CSI driver, which the claim reports as `ResizeInProgress` on the next pass.

### volume_autoscaler_claim_skip_total

- Type: Counter
- Labels: `namespace`, `autoscaler`, `reason`

Claims evaluated without a resize request, by the reasons listed in [PersistentVolumeClaimAutoscaler](persistent-volume-claim-autoscaler.md#status).

### volume_autoscaler_claim_reconcile_total

- Type: Counter
- Labels: `namespace`, `autoscaler`, `result` (`success` or `error`)

PersistentVolumeClaimAutoscaler reconciles. An error is a Kubernetes API failure. A metrics backend failure is a success that reports `FailedGetResourceMetric`.

### volume_autoscaler_build_info

- Type: Info
- Labels: `version`, `revision`, `rust_version`

Always `1`. The labels identify the image version, the Git commit, and the Rust toolchain of the build that runs in the Pod.

### volume_autoscaler_leader

- Type: Gauge

`1` on the replica currently running the reconcile loops, `0` on every other
replica.

Every loop (resizer, throughput recommender, claim autoscaler, unused volume scanner) runs under
one [leader election][k8s-leader-election], so a follower publishes no scan, resize, or reconcile
activity at all. That is by design, and it is indistinguishable from a leader
whose loops have wedged. Any liveness alert over the counters above must be
scoped with `and on (pod) volume_autoscaler_leader == 1`, or it fires on
every non-leader replica as soon as the Deployment is scaled past one.

When leader election is disabled, or `POD_NAME` is unset in a local run outside a cluster, the process runs the
loops directly and reports `1`. Inside a cluster a missing `POD_NAME` or `POD_NAMESPACE` fails startup instead.

## Example queries

Instances currently above 80% usage:

```promql
volume_autoscaler_root_usage_percent > 80
```

Resize failure rate over the last hour:

```promql
rate(volume_autoscaler_resize_total{result="failure"}[1h])
```

Errors by stage over the last hour:

```promql
sum by (stage) (rate(volume_autoscaler_error_total[1h]))
```

Scan passes that failed over the last day:

```promql
increase(volume_autoscaler_unused_scan_failure_total[1d])
```

How long ago the unused volume report was last refreshed, in seconds:

```promql
time() - max(volume_autoscaler_unused_scan_last_success_timestamp_seconds)
```

Volumes stuck at the max-size ceiling while still filling up (above 90%):

```promql
rate(volume_autoscaler_skip_total{reason="max_size"}[1h]) > 0
  and on() max(volume_autoscaler_root_usage_percent) > 90
```

The full list of unused PersistentVolumes, one row per volume with every label
and both numbers. This is the table query: `group_left` copies the `_info`
labels onto the value series, and the second join adds capacity.

```promql
(
  volume_autoscaler_unused_pv_age_seconds
    * on (name) group_left (volume_id, storage_class, reason, reclaim_policy, claim_namespace, claim_name)
      volume_autoscaler_unused_pv_info
)
```

Capacity instead of age, with the same labels:

```promql
volume_autoscaler_unused_pv_capacity_bytes
  * on (name) group_left (volume_id, storage_class, reason, reclaim_policy, claim_namespace, claim_name)
    volume_autoscaler_unused_pv_info
```

The same list for claims, joined on both identity labels:

```promql
volume_autoscaler_unused_pvc_age_seconds
  * on (namespace, name) group_left (volume_name, volume_id, storage_class, reason)
    volume_autoscaler_unused_pvc_info
```

In Grafana, run either query as a **Table** panel with **Format: Table** and
**Instant** on, then use an *Organize fields* transform to drop `Time` and
`__name__` and to rename `Value`. To show both numbers in one table, add the age
and capacity queries as separate refIds and join them with a *Join by field*
transform on `name`.

Every unused volume of one storage class, released and never reclaimed:

```promql
volume_autoscaler_unused_pv_info{reason="released", reclaim_policy="Retain", storage_class="gp3"}
```

Unused claims left behind by one namespace, whatever the reason:

```promql
volume_autoscaler_unused_pvc_info{namespace="legacy"}
```

Total GiB held by unused claims and volumes, without double counting a claim and
the volume bound to it:

```promql
sum(volume_autoscaler_unused_objects_capacity_bytes{kind="persistentvolumeclaim"}) / 1024^3
  + sum(volume_autoscaler_unused_objects_capacity_bytes{kind="persistentvolume", reason!="bound_to_unused_claim"}) / 1024^3
```

Claims left behind by a [StatefulSet][k8s-statefulset] scale-down, oldest first. The `and on` filters
the value series by an `_info` selector without copying its labels:

```promql
topk(20,
  volume_autoscaler_unused_pvc_age_seconds
    and on (namespace, name) volume_autoscaler_unused_pvc_info{reason="statefulset_scaled_down"}
)
```

The ten unused claims holding the most storage:

```promql
topk(10, volume_autoscaler_unused_pvc_capacity_bytes)
```

Detect a stalled reconcile loop (no new pass in 15 minutes):

```promql
increase(volume_autoscaler_reconcile_total[15m]) == 0
```

Detect a stopped recommender while resizes keep spending modification slots, from
either side:

```promql
increase(volume_autoscaler_recommender_reconcile_total[2h]) == 0
  or increase(volume_autoscaler_throughput_apply_skip_total{reason="stale"}[6h]) > 0
```

Nodes wanting more EBS throughput than they have:

```promql
volume_autoscaler_node_throughput_recommended_mibps
  > volume_autoscaler_node_throughput_current_mibps
```

Throughput utilization per node, the same number the
`volume-autoscaler.sh/throughput-utilization-percent` annotation carries:

```promql
100 * volume_autoscaler_node_throughput_observed_peak_mibps
  / volume_autoscaler_node_throughput_current_mibps
```

Over 100 is normal rather than a fault: node exporter measures bytes actually moved
and a gp3 volume bursts above its provisioned throughput.

Nodes throughput-bound at a ceiling, where a volume change alone will not help:

```promql
sum by (reason) (
  rate(volume_autoscaler_recommendation_total{reason=~"clamped_to_.*"}[1h])
)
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

| Alert | Severity | Fires when |
| --- | --- | --- |
| `VolumeAutoscalerDown` | critical | No replica is active for 10 minutes |
| `VolumeAutoscalerReconcileStalled` | critical | No instance reconcile pass started in 30 minutes |
| `VolumeAutoscalerResizeFailing` | warning | Root volume resizes fail |
| `VolumeAutoscalerClaimResizeFailing` | warning | Claim resize requests are rejected |
| `VolumeAutoscalerInstanceMaxCapacity` | warning | An instance is over its target at `maxCapacity` |
| `VolumeAutoscalerClaimMaxCapacity` | warning | A claim is over its target at `maxCapacity` |

- With `storage.reconcileInterval` above 10 minutes, widen the 30 minute window of `VolumeAutoscalerReconcileStalled`.
- The claim rules read the namespace of the claim from `exported_namespace`, the name Prometheus gives it with the default `honorLabels: false`.
- The [push alerts](alerting.md) also report a failed resize when `storage.alertmanager.notifyOn` includes failures. Keep one of the two.

## Conclusion

The addon exposes fifteen metrics, and together they answer fifteen simple
questions:

| Question | Metric | Type |
|----------|--------|------|
| How full are the disks? | `root_usage_percent` | Gauge |
| How big are the volumes? | `root_volume_size_gib` | Gauge |
| Are resizes succeeding? | `resize_total` | Counter |
| When the addon holds back, why? | `skip_total` | Counter |
| If something fails, where? | `error_total` | Counter |
| Is the loop still running? | `reconcile_total` | Counter |
| Which policy covers which instances? | `policy_instances` | Gauge |
| Which Nodes did the addon cordon or uncordon? | `protective_cordon_total` | Counter |
| What throughput do nodes have? | `node_throughput_current_mibps` | Gauge |
| What throughput do they actually use? | `node_throughput_observed_peak_mibps` | Gauge |
| What should they have? | `node_throughput_recommended_mibps` | Gauge |
| What is being recommended, and why? | `recommendation_total` | Counter |
| Are recommendations being applied on resize? | `throughput_apply_total` | Counter |
| When a spent slot carried no throughput change, why? | `throughput_apply_skip_total` | Counter |
| Is the recommender loop still running? | `recommender_reconcile_total` | Counter |

A good starting point is one dashboard panel per metric, plus three alerts: one
on a rising `resize_total{result="failure"}` rate, one on a stalled
`reconcile_total`, and one on `skip_total{reason="max_size"}` paired with high
`root_usage_percent` to catch disks stuck at the ceiling. From there you can add
per-instance usage views using the labels on `root_usage_percent`.

[k8s-deployment]: https://kubernetes.io/docs/concepts/workloads/controllers/deployment/
[k8s-cordon]: https://kubernetes.io/docs/concepts/architecture/nodes/#manual-node-administration
[k8s-node]: https://kubernetes.io/docs/concepts/architecture/nodes/
[k8s-pod]: https://kubernetes.io/docs/concepts/workloads/pods/
[k8s-pvc]: https://kubernetes.io/docs/concepts/storage/persistent-volumes/#persistentvolumeclaims
[k8s-pv]: https://kubernetes.io/docs/concepts/storage/persistent-volumes/
[k8s-annotations]: https://kubernetes.io/docs/concepts/overview/working-with-objects/annotations/
[k8s-leader-election]: https://kubernetes.io/docs/concepts/architecture/leases/#leader-election
[k8s-statefulset]: https://kubernetes.io/docs/concepts/workloads/controllers/statefulset/
[ebs-monitor]: https://docs.aws.amazon.com/ebs/latest/userguide/monitoring-volume-modifications.html
