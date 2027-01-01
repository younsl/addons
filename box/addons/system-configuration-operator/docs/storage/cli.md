# Built-in CLI

## Overview

`system-configuration-storage` validates the config file and lists unused volumes, from a laptop or inside the Pod. For what an autoscaler targets and does, use `kubectl get iva`, `kubectl get pvca`, and `kubectl describe`, see [InstanceVolumeAutoscaler](instance-volume-autoscaler.md#status) and [PersistentVolumeClaimAutoscaler](persistent-volume-claim-autoscaler.md#status).

| Command | Purpose |
| --- | --- |
| `system-configuration-storage` | Run the controllers `--controllers` enables |
| `system-configuration-storage validate` | Validate the config file, then exit |
| `system-configuration-storage unused` | List unused claims and volumes. Writes nothing |

Every command exits `0` on success and non-zero on any error.

## The --config flag

Every command reads the first one set of:

1. `--config <path>` flag
2. `STORAGE_CONFIG_FILE` environment variable
3. `/etc/system-configuration-operator/storage.yaml` (the chart's mount)

## The --controllers flag

`--controllers` (env `CONTROLLERS`) picks the controllers, comma separated. All three run by default, and an unknown name fails at startup. The chart sets it from the `controllers` value and grants RBAC only for the enabled ones.

| Name | Does |
| --- | --- |
| `instance-volume-autoscaler` | Grows EC2 root volumes, and runs the throughput recommender when `throughputRecommendation.enabled` is set |
| `persistent-volume-claim-autoscaler` | Grows claims. Reports `FailedGetResourceMetric` without `metrics.url` |
| `unused-volume-scan` | Reports unused claims and volumes |

## Commands

### validate

Prints each value the controller would correct as a `warning:` line, so let CI fail on those. Exits non-zero only for malformed YAML or a wrong type. Never contacts AWS or the Kubernetes API.

```console
$ system-configuration-storage validate --config config.example.yaml
config config.example.yaml is valid: region=ap-northeast-2
```

### unused

Lists the claims and volumes no workload uses, longest-unused first, with the in-cluster config or else the local kubeconfig. `--all` adds objects unused for less than 24 hours.

```bash
kubectl exec deploy/system-configuration-operator-storage -- /app/system-configuration-storage unused
```

| Column | Meaning |
|--------|---------|
| `KIND` | `persistentvolumeclaim` or `persistentvolume` |
| `NAMESPACE`, `NAME` | The object, with `-` as the namespace of a volume |
| `REASON` | See [What counts as unused](unused-volumes.md#what-counts-as-unused) |
| `UNUSED_FOR` | Continuously unused time. Starts at now until the scan loop's first pass lands |
| `CAPACITY`, `STORAGE_CLASS` | Provisioned size and class |
| `EBS_VOLUME` | EBS volume ID, `-` when not EBS-backed |
| `BOUND_TO` | The bound volume of a claim, or the bound claim of a volume |

"Unused" does not mean disposable: a claim held for a quarterly job looks the same as an abandoned one. This command deletes nothing.

## Running inside the Pod

Any command works the same way. `unused` needs no AWS credentials, only the ClusterRole the chart creates with the `unused-volume-scan` controller.

## Local verification

`make validate` checks `crates/storage-controller/config.example.yaml`.

## Conclusion

Run `validate` in CI, and `unused` to find volumes to review.
