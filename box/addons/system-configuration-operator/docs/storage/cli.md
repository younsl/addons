# Built-in CLI

## Overview

The `system-configuration-operator` binary ships `storage` subcommands alongside the controllers. They validate the storage config file and list unused volumes, from a laptop before deploying or inside the [Pod][k8s-pod] with `kubectl exec` after. What each autoscaler targets and does is in its status: `kubectl get iva` and `kubectl get pvca`, with per-target detail in `kubectl describe`. See [InstanceVolumeAutoscaler](instance-volume-autoscaler.md#status) and [PersistentVolumeClaimAutoscaler](persistent-volume-claim-autoscaler.md#status).

| Command | Purpose |
| --- | --- |
| `system-configuration-operator` | Run the controllers `--controllers` enables |
| `system-configuration-operator storage validate` | Load and validate the storage config file, then exit |
| `system-configuration-operator storage unused` | List unused PersistentVolumeClaims and PersistentVolumes. Reads the Kubernetes API, writes nothing |

Every command exits `0` on success and non-zero on any error, so they compose with CI checks and shell scripts.

## The --storage-config flag

Every command reads the same config file, resolved in this order:

1. `--storage-config <path>` flag
2. `STORAGE_CONFIG_FILE` environment variable
3. `/etc/system-configuration-operator/storage.yaml` (the chart's [ConfigMap][k8s-configmap] mount)

## The --controllers flag

One image runs every controller. `--controllers` (env `CONTROLLERS`, chart value `controllers`) picks which ones this process runs, comma separated:

- `node-configuration`: rolls NodeConfigurations out to nodes. See [How it works](../how-it-works.md).
- `instance-volume-autoscaler`: grows EC2 root volumes. The throughput recommender runs with it when `throughputRecommendation.enabled` is set.
- `persistent-volume-claim-autoscaler`: grows PersistentVolumeClaims. Requires `metrics.url`.
- `unused-volume-scan`: reports unused claims and volumes.

Only `node-configuration` runs by default. An unknown name fails at startup. The chart grants RBAC only for the enabled controllers.

```bash
system-configuration-operator --controllers persistent-volume-claim-autoscaler
```

## Commands

### validate

Loads the config file, applies defaults, and validates every field. Each invalid value the controller would correct at startup is printed as a `warning:` line. It exits non-zero only when the controller could not start: a missing `region`, malformed YAML, or a value of the wrong type. Never contacts AWS or the Kubernetes API.

```console
$ system-configuration-operator storage validate --storage-config config.example.yaml
config config.example.yaml is valid: region=ap-northeast-2
```

Typical use: a CI check on config changes, failing the job on any `warning:` line. A file that still carries the retired `defaultPolicy` or `policies` key warns with a pointer to InstanceVolumeAutoscaler.

### unused

Lists the [PersistentVolumeClaims][k8s-pvc] and [PersistentVolumes][k8s-pv] no workload is using,
sorted longest-unused first. It reads the Kubernetes API and writes nothing, so
it is safe to run at any time. It uses the in-cluster config, else the local kubeconfig.

```console
$ kubectl exec deploy/system-configuration-operator-storage -- /app/system-configuration-operator storage unused
KIND                   NAMESPACE  NAME               REASON                   UNUSED_FOR  CAPACITY  STORAGE_CLASS  EBS_VOLUME             BOUND_TO
persistentvolume       -          pvc-9f2c1a4b       released                 512h0m0s    100.0Gi   gp3            vol-0a1b2c3d4e5f67890  legacy/reports
persistentvolumeclaim  analytics  data-clickhouse-3  statefulset_scaled_down  336h0m0s    500.0Gi   gp3            vol-0123456789abcdef0  pvc-3d7e2b91
persistentvolumeclaim  legacy     uploads            no_consumer_pod          72h0m0s     20.0Gi    gp3            vol-0fedcba9876543210  pvc-77c1e004

3 unused objects holding 620.0Gi, out of 214 objects scanned (minUnusedAge 24h0m0s)
```

| Column | Meaning |
|--------|---------|
| `KIND` | `persistentvolumeclaim` or `persistentvolume` |
| `NAMESPACE` | The claim's namespace, `-` for a cluster-scoped volume |
| `REASON` | Why it is unused. See [Unused volume identification](unused-volumes.md#what-counts-as-unused) for each value |
| `UNUSED_FOR` | How long it has been continuously unused |
| `CAPACITY` | Provisioned size, the number that turns the report into a cost |
| `EBS_VOLUME` | The EBS volume ID to price or delete in EC2, `-` when not EBS-backed |
| `BOUND_TO` | The bound volume for a claim, the bound claim for a volume |

The `UNUSED_FOR` clock lives in the [annotation][k8s-annotations] the scan loop writes, so a freshly
started controller reports every object as unused since now until its first pass
lands. Which objects are listed is unaffected. Pass `--all` to include objects
that have not yet been unused for 24 hours.

Nothing in this command deletes anything, and neither does the loop behind it.
"Unused" is an observation about the cluster's current state, not a statement
that the data is disposable: a claim held for a quarterly job and a claim nobody
will ever read again look identical from here.

## Running inside the Pod

The container image ships the same binary, so every command works via `kubectl exec` against the mounted ConfigMap:

```bash
kubectl exec deploy/system-configuration-operator-storage -- /app/system-configuration-operator storage unused
```

`unused` needs no AWS credentials, only the [ClusterRole][k8s-rbac] rules the chart creates with the `unused-volume-scan` controller.

## Local verification

`crates/storage/config.example.yaml` mirrors the config the chart renders, and `make validate` checks it. `unused` needs a kubeconfig or the in-cluster config.

## Conclusion

- Is the config valid? `storage validate`
- Which volumes does no workload use? `storage unused`
- What does each autoscaler target, and why did it (not) resize? `kubectl get iva`, `kubectl get pvca`, and `kubectl describe`

Wire `storage validate` into CI for config changes.

[k8s-pod]: https://kubernetes.io/docs/concepts/workloads/pods/
[k8s-configmap]: https://kubernetes.io/docs/concepts/configuration/configmap/
[k8s-pvc]: https://kubernetes.io/docs/concepts/storage/persistent-volumes/#persistentvolumeclaims
[k8s-pv]: https://kubernetes.io/docs/concepts/storage/persistent-volumes/
[k8s-annotations]: https://kubernetes.io/docs/concepts/overview/working-with-objects/annotations/
[k8s-rbac]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/#role-and-clusterrole
