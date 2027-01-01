# Applying throughput recommendations on resize

| Status | Category | Since |
| --- | --- | --- |
| implemented (`throughputRecommendation.applyOnResize`, default on whenever the recommender is enabled, an explicit `false` is the kill switch that keeps recommendations advisory-only) | performance | 0.1.0 |

The resize loop applies the gp3 recommendation that the throughput recommender only publishes, without giving the recommender write access and without spending an extra EBS modification slot.

![Decision flow](../../assets/storage/throughput-apply-on-resize.svg)

## The modification slot problem

[EBS allows four modifications per volume in a rolling 24 hours][ebs-modify-limit], and one `ModifyVolume` call can change size, throughput, and IOPS for a single slot. Adding a throughput change to a size expansion is therefore free, while a throughput-only change could spend the slot the next urgent expansion needs. A volume whose disk never fills keeps its recommendation as an annotation.

## Architecture: an in-process hand-off

`src/recstore.rs` is a mutex-guarded map keyed by volume ID, shared by the two loops of one process. Each recommender pass publishes every decided action (`increase`, `decrease`, `none`) with its values, deletes entries it can no longer decide, and sweeps volumes that are gone, so the store never outgrows the node count. The resizer looks an entry up right before `ModifyVolume`.

The store exists whenever the recommender is enabled, because it also tells the resizer which Node to address Events to. `applyOnResize` gates only the applying.

### Why not re-read the Node annotations

- **Freshness.** `throughput-observed-at` is rewritten only when a value changes or 24 hours pass, so it cannot show that the recommender is alive. The store entry is stamped every pass.
- **Dependency.** The resizer would need a Node lookup on every pass, and it must keep working outside a cluster.
- **Interface.** The annotations are an operator interface. Reading them back would turn their format into an internal API.

A CRD status, as VPA uses, is for loops in separate processes. Losing the store on a restart costs at most one size-only resize.

## Apply rules

Throughput and IOPS ride along only when all of these hold:

- `applyOnResize` is on and the store exists.
- The action is `increase`, and the recommended throughput is above the provisioned value observed with it. A decrease is never applied: it would cut bandwidth while the instance is busy filling its disk.
- The entry was observed within 2 recommender intervals. Older means the recommender has stopped.

The recommended IOPS is sent along because gp3 requires `throughput <= IOPS / 4`. It is never lower than the current value.

### Failure isolation

The size expansion is the urgent operation. If the combined request fails for any reason, the resizer logs it, counts `throughput_apply_total{result="fallback_size_only"}`, and retries size-only. Filtering by error code was rejected, since it could only skip a retry by mistake.

## Node events

Outcomes are published on the volume's Node when the recommender knows which Node that is:

- `VolumeModified` (Normal): every dimension changed, e.g. `size 100 GiB to 110 GiB, throughput 125 to 250 MiB/s, IOPS 3000 to 4000`, plus the usage change. On a fallback it names the rejected throughput change.
- `VolumeModifyFailed` (Warning): the attempted changes and the stage that failed (`modify`, `wait`, `resize`).

Skips are metrics and debug logs only, because they can occur every pass. Standalone EC2 instances and nodes the recommender cannot evaluate keep only the Pod-side `Resize*` Events. No new RBAC is needed.

## Observability

- `volume_autoscaler_throughput_apply_total{result}`: attempts, `applied` or `fallback_size_only`.
- `volume_autoscaler_throughput_apply_skip_total{reason}`: modifications without a throughput change, by `no_recommendation`, `stale`, or `not_increase`. Alert on `stale`: the recommender has stopped.
- `volume_autoscaler_recommender_reconcile_total`: recommender pass starts, the liveness signal.
- The Alertmanager alert and Grafana annotation of a completed resize name the applied change. The next recommender pass updates the Node annotations.

## What this deliberately does not do

- No throughput-only modification, and no `throughput-applied-at` annotation. The record is the metric, the logs, the alert, and the Node Event. If history must survive restarts, move the hand-off to a CRD status.
- No per-policy switch. It would be a third selector overlapping the resize scope and the recommender's eligibility rules.

[ebs-modify-limit]: https://docs.aws.amazon.com/ebs/latest/userguide/ebs-modify-volume.html

## Conclusion

A fresh `increase` is applied only as part of a size expansion, so it never spends an extra slot, and a failed combined request always retries size-only. Watch for fallbacks in `volume_autoscaler_throughput_apply_total` and for `volume_autoscaler_throughput_apply_skip_total{reason="stale"}`.
