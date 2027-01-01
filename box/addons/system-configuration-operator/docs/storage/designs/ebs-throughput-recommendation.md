# Node EBS throughput recommendation

| Status | Category | Since |
| --- | --- | --- |
| implemented, disabled by default (`throughputRecommendation.enabled: false`). | performance | 0.1.0 |

Recommends a gp3 throughput, and the IOPS it requires, for each Node of its own cluster and publishes it as Node annotations and Prometheus metrics.

## Scope

Out of scope, deliberately:

- **Applying the recommendation.** This path has no `ModifyVolume` and sees AWS through a read-only interface. Resizing from a statistical inference is a different decision from resizing because a filesystem is full.
- **Lowering IOPS.** IOPS only goes up, as far as the gp3 ratio forces. Small random IO never shows in a throughput metric, so a lower value could throttle a workload the signal cannot see.
- **Volume types other than gp3.** gp2 derives throughput from size, io1/io2 from IOPS.
- **Nodes with more than one attached EBS volume.** See [Single volume per node](#single-volume-per-node).

## Architecture

![Architecture](../../assets/storage/ebs-throughput-recommendation.svg)

One pass makes four calls for the first 200 nodes: two instant queries, one `DescribeVolumes`, and one `DescribeInstanceTypes`, cached for the process lifetime. Queries are batched at 200 node names and run one at a time. Each Node costs at most one `PATCH`.

## Why node exporter and not CloudWatch

Throughput sizing needs the peak, and CloudWatch averages it away. A workload that saturates the 125 MiB/s baseline for ten seconds averages to roughly 30 MiB/s over CloudWatch's best resolution of 1 minute, while node exporter is scraped every 15-30s. CloudWatch also lags 2-5 min and charges per metric. Its one advantage, `EBSByteBalance%` for instance bottlenecks, is covered by reading the instance ceiling from `DescribeInstanceTypes`.

## Demand signal

Two instant queries, identical for Prometheus and Mimir:

```promql
# peak: MiB/s per node
quantile_over_time(0.99,
  (max by (node) (sum by (node, instance) (
      rate(node_disk_read_bytes_total{node=~"<this cluster's nodes>",device=~"nvme[0-9]+n[0-9]+|xvd[a-z]+|sd[a-z]+"}[1m])
    + rate(node_disk_written_bytes_total{node=~"<this cluster's nodes>",device=~"nvme[0-9]+n[0-9]+|xvd[a-z]+|sd[a-z]+"}[1m])
  )))[7d:1m]
) / 1048576

# confidence: how many data points backed that peak
count_over_time((max by (node) (sum by (node, instance) (...)))[7d:1m])
```

- The device matcher excludes `dm-*`, `loop*`, and `md*`, whose IO is already counted on the underlying device.
- The sample count is the confidence gate. Below 30% coverage of the window the recommendation is `unknown` with reason `insufficient_samples`.
- `metricNodeNameLabel` is the metric label with the Node name: `node` with kube-prometheus-stack, `instance` with a plain node exporter scrape. Series without it are dropped with a warning.
- The `7d:1m` subquery is the most expensive query the addon issues, so the recommender has its own interval (default `30m`). If it is too slow on your backend, shorten `lookbackWindow`.

### Scoping to this cluster without a setting

The node matcher lists the regex-escaped Node names from the addon's own API server, so a backend shared by several clusters needs no `cluster` label. `sum by (node, instance)` totals the devices of one scrape target, and `max by (node)` keeps the busier target instead of adding them. That covers two clusters with the same node name and a restarted node exporter Pod whose old and new targets overlap. When the target label is identical too, no aggregation can separate them.

### Skipping nodes too young to have history

A Node younger than `0.3 × lookbackWindow` (about 2 days at the default) cannot pass the sample gate, so it is not queried and reports `node_younger_than_window`: wait, nothing is broken. Its volume and provisioning are still reported. When every node is too young, the pass issues no query.

### Presence check

A missing scrape and a wrong `metricNodeNameLabel` both return no series. Only then, one cheap query separates them, and a non-zero result means the data exists without these node names:

```promql
count(node_disk_read_bytes_total{device=~"nvme[0-9]+n[0-9]+|xvd[a-z]+|sd[a-z]+"})
```

### Prometheus and Mimir compatibility

- **API prefix.** The startup preflight probes `<base>/api/v1` and `<base>/prometheus/api/v1` and pins the one that answers, so the URL may include the prefix or not. Only a 404/405 rejects a prefix. A 401 or a connection failure is reported as itself.
- **Tenant.** The tenant ID is sent as `X-Scope-OrgID`, which Mimir requires with multi-tenancy and Prometheus ignores.
- **Method.** Queries are sent as `POST`, since the expression can exceed URL length limits.

## Decision

```
peak     = p99 of per-step throughput over the window          (MiB/s)
desired  = peak × 1.3                                          (30% headroom)
target   = ceil(desired / 125) × 125                           (125 MiB/s step)
ceiling  = min(1000, floor(instance EBS bandwidth in MiB/s))
target   = clamp(target, 125, ceiling)

action   = increase   if target > current
           decrease   if target ≤ current − 125
           none       otherwise
```

1. **gp3 throughput needs IOPS.** EC2 rejects throughput above `IOPS/4`, so 3000 IOPS caps a volume at 750 MiB/s. `iops-recommended` is raised to `4 × throughput` when needed.
2. **The instance caps the volume.** `DescribeInstanceTypes` reports decimal **MB/s**, gp3 uses binary **MiB/s**. The value is converted, or headroom would be overstated by about 4.9%.
3. **Hysteresis.** A decrease needs a full 125 MiB/s step, so a value near a step boundary does not flip every pass.
4. **A missing peak is not a quiet node.** `NaN`, `Inf`, and negative peaks resolve to `insufficient_samples`.

A decrease is reported too, because hiding it would hide a computed result. A quiet window can understate real demand, so read `throughput-observation-window` and `throughput-observation-samples` before applying one. A volume at its ceiling stays visible through a `clamped_to_*` reason even when the action is `none`.

## Annotation structure

Keys are `volume-autoscaler.sh/<suffix>`. The prefix is a constant.

| Key | Example | Meaning |
| --- | --- | --- |
| `volume-id` | `vol-0a1b2c3d4e5f6a7b8` | The single attached EBS volume |
| `throughput-current-mibps` | `125` | Provisioned throughput |
| `throughput-observed-peak-mibps` | `287.4` | Measured peak over the window |
| `throughput-utilization-percent` | `229.9` | Peak as a percentage of provisioned. Over 100 is normal. Omitted when the peak is not a number |
| `throughput-recommended-mibps` | `375` | Equals current when the action is `none` |
| `iops-current` | `3000` | Provisioned IOPS |
| `iops-recommended` | `3000` | IOPS the throughput needs, never below current |
| `throughput-recommendation` | `increase` | `increase`, `decrease`, `none`, or `unknown` |
| `throughput-recommendation-reason` | `observed_peak_above_provisioned` | See below |
| `throughput-observation-window` | `7d/p99` | Lookback and quantile |
| `throughput-observation-samples` | `10080` | Data points backing the peak |
| `throughput-observed-at` | `2026-07-31T04:12:07Z` | When it was computed (RFC 3339, UTC) |

| Reason | Action | Meaning |
| --- | --- | --- |
| `observed_peak_above_provisioned` | `increase` | Demand plus headroom exceeds provisioned |
| `observed_peak_far_below_provisioned` | `decrease` | At least one step below provisioned |
| `observed_peak_within_provisioned` | `none` | Current provisioning fits |
| `clamped_to_gp3_maximum` | `increase` / `none` | Demand exceeds 1000 MiB/s |
| `clamped_to_instance_bandwidth` | `increase` / `none` | The instance type cannot drive more |
| `insufficient_samples` | `unknown` | Under 30% of a full window, or the peak is not a number |
| `node_younger_than_window` | `unknown` | Too young, never queried. Wait |
| `unsupported_volume_type` | `unknown` | Not gp3 |
| `multiple_attached_volumes` | `unknown` | More than one EBS volume |
| `no_attached_volume` | `unknown` | No attached EBS volume |
| `no_metrics_for_node` | `unknown` | The query returned no series for this node |
| `not_an_ec2_node` | `unknown` | Not EC2-backed, **not written to the Node** |

List the recommendation of every node, then apply one once reviewed:

```bash
kubectl get nodes \
  -o custom-columns='NODE:.metadata.name,\
ACTION:.metadata.annotations.volume-autoscaler\.sh/throughput-recommendation,\
CURRENT:.metadata.annotations.volume-autoscaler\.sh/throughput-current-mibps,\
PEAK:.metadata.annotations.volume-autoscaler\.sh/throughput-observed-peak-mibps,\
TARGET:.metadata.annotations.volume-autoscaler\.sh/throughput-recommended-mibps,\
IOPS:.metadata.annotations.volume-autoscaler\.sh/iops-recommended'

aws ec2 modify-volume --volume-id vol-0a1b2c3d4e5f6a7b8 --throughput 375 --iops 3000
```

## Kubernetes Events

Each evaluation records a Normal `ThroughputMeasurementStarted` Event on the Node, in the `default` namespace, whose message says that no volume is modified. Repeats raise the count of one Event instead of creating new ones. Without an emitter (outside a cluster) the recommender logs a warning and carries on.

### Write behavior

- **Merge patch**, so the annotations of other writers stay untouched.
- **No write when nothing changed** and `throughput-observed-at` is younger than 24h. It is refreshed at least daily, so a frozen timestamp means a stopped recommender.
- **Stale keys are deleted.** A Node that drops to `unknown` loses its numeric keys in the same patch.
- **`dryRun: true` writes nothing** and still computes, logs, and exports everything.

Every Node's outcome is logged:

| Outcome | Level | Meaning |
| --- | --- | --- |
| `written` | INFO | Patched. The line carries the values and the removed keys |
| `dry_run` | INFO | What would have been written |
| `failed` | ERROR | Patch rejected, the pass continues |
| `unchanged` | DEBUG | Already current, no patch |
| `not_applicable` | DEBUG | Not an EC2-backed Node |

## Single volume per node

A node with more than one attached EBS volume reports `multiple_attached_volumes` and is left alone. The signal is summed per node, and mapping a `device` label back to a volume ID needs a privileged DaemonSet on every node. Nodes with only a root volume, the common EKS and Karpenter shape, are unaffected.

## Startup

Startup logs that the feature is enabled, which endpoint and API prefix the preflight pinned, and a metrics check that runs the real query:

```json
{"level":"INFO","msg":"EBS throughput recommendation metrics check succeeded","nodes":12,"series":12,"latency":"1.42s","busiest_node":"ip-10-0-1-5.ap-northeast-2.compute.internal","busiest_node_peak_mibps":287.4}
```

`latency` is the real cost of the query. Tens of seconds is the sign to shorten `lookbackWindow`.

### When the probe does not come back clean

| Log | Level | Meaning |
| --- | --- | --- |
| `metrics check returned no usable series: the configured node label is missing from every result` | ERROR | `metricNodeNameLabel` is wrong. The line names the fix |
| `metrics check returned no data` | WARN | node exporter is not scraped into this backend |
| `metrics check failed; the recommender will retry on its interval` | ERROR | The query itself failed |

None of them stops startup or disables the feature, and the query timeout bounds the probe. It runs on **every replica** before leader election, so a standby that cannot read the backend shows at startup rather than at failover.

## Configuration

```yaml
metrics:
  url: ""                   # Prometheus, or a Mimir query-frontend/gateway
  tenantId: ""              # X-Scope-OrgID; empty for Prometheus
throughputRecommendation:
  enabled: false            # requires metrics.url when true
  metricNodeNameLabel: node           # "instance" for a plain node exporter scrape
  lookbackWindow: 7d        # a Prometheus duration (7d, 12h)
  interval: 30m             # separate from reconcileInterval
  applyOnResize: true       # see throughput-apply-on-resize.md; false = advisory-only
```

A gateway with token auth reads `PROMETHEUS_BEARER_TOKEN` from the environment. It is not a config key, because the config is rendered into a ConfigMap in plain text. Inject it from a Secret through the chart's `extraEnv`. `applyOnResize` has its own design: [throughput-apply-on-resize.md](throughput-apply-on-resize.md).

### What is no longer configurable

| Was a setting | Now | Why |
| --- | --- | --- |
| `annotationPrefix` | `volume-autoscaler.sh` | Changing it orphans every annotation already written |
| `quantile` | 0.99 | 1.0 lets a single spike set the recommendation |
| `headroomPercent` | 30 | |
| `stepMiBps` | 125 | The gp3 baseline |
| `minThroughputMiBps` / `maxThroughputMiBps` | 125 / 1000 | The gp3 limits |
| `deviceRegex` | `nvme[0-9]+n[0-9]+\|xvd[a-z]+\|sd[a-z]+` | Covers every AWS device name |
| `rateWindow` / `queryStep` | 1m | Longer averages away the bursts |
| `queryTimeout` | 60s | |
| `nodeSelector` | every Node | A Node without a recommendation reports why |
| `byteRateQuery` | removed | Lower `lookbackWindow` instead |
| `allowDecrease` | always on | The loop only annotates |
| `minSamples` | 30% of the window | An absolute count of 1000 failed every window under ~17h |
| `prometheusHeaders` | removed | It invited a credential in plain text |
| `seriesSelector` | derived | See [Scoping to this cluster without a setting](#scoping-to-this-cluster-without-a-setting) |

A config with any of these keys starts with a warning naming the key. `lookbackWindow` and `metricNodeNameLabel` are validated, which also keeps them from injecting PromQL. Every rule is checked at startup even when `enabled` is false.

## Metrics

| Metric | Type | Labels |
| --- | --- | --- |
| `volume_autoscaler_node_throughput_current_mibps` | gauge | `node`, `instance_id`, `volume_id` |
| `volume_autoscaler_node_throughput_observed_peak_mibps` | gauge | `node`, `instance_id`, `volume_id` |
| `volume_autoscaler_node_throughput_recommended_mibps` | gauge | `node`, `instance_id`, `volume_id` |
| `volume_autoscaler_recommendation_total` | counter | `action`, `reason` |

The gauges are reset at the start of every pass, so a terminated node does not read as live.

```promql
# nodes wanting more throughput than they have
volume_autoscaler_node_throughput_recommended_mibps
  > volume_autoscaler_node_throughput_current_mibps

# nodes stuck at a ceiling
sum by (reason) (
  rate(volume_autoscaler_recommendation_total{reason=~"clamped_to_.*"}[1h])
)
```

Errors count on `volume_autoscaler_error_total` with the stages `node_list`, `query_peak`, `query_samples`, `describe_volumes`, `describe_instance_types`, and `annotate`.

## Permissions

| Where | Permission | Why |
| --- | --- | --- |
| ClusterRole | `get`, `list`, `patch` on `nodes` | Nodes are cluster-scoped |
| ClusterRole | `create`, `patch` on `events` | A Node's Events are stored in `default` |
| IAM | `ec2:DescribeInstanceTypes` on `*` | The instance ceiling |

`ec2:DescribeVolumes` is already granted for the resize loop. No mutating IAM permission is added.

## Failure behavior

| Failure | Result |
| --- | --- |
| Not running in-cluster | Recommender disabled at startup, resize loop unaffected |
| Backend unreachable at startup | Logged, the recommender still starts with the unprefixed API path |
| A query or EC2 describe fails during a pass | The pass aborts before any annotation is written, the error is counted, the next pass retries |
| One Node's patch fails | Logged and counted, the pass continues |
| `metricNodeNameLabel` wrong | Startup ERROR names the fix, every Node reports `no_metrics_for_node` |

## Conclusion

The recommender turns the p99 of node exporter throughput plus 30% headroom into a gp3 throughput, clamped to the gp3 and instance limits, and only annotates Nodes and exports metrics. When it cannot evaluate a Node it says why instead of guessing.
