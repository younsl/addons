# Orphan PVC cleanup

Deletes the claims the [unused volume scan](unused-volumes.md) reports as unused. It is set in the ConfigMap (`storage.orphanPvcCleanup`) and disabled by default.

![Orphan PVC cleanup](../assets/storage/orphan-pvc-cleanup.svg)

## Features

Every deletion is announced ahead, limited per pass, and guarded by opt-outs and an optional Velero backup.

## What it deletes

Only PersistentVolumeClaims, without any AWS API call. Check the reclaim policy of your StorageClasses first. On a `Delete` class, deleting the claim deletes the data.

| Reclaim policy | After the claim is deleted |
| --- | --- |
| `Delete` | The CSI driver deletes the PersistentVolume and the EBS volume |
| `Retain` | The PersistentVolume turns `Released`, and the EBS volume stays and is reported as `released` |

## Enabling it

```yaml
storage:
  orphanPvcCleanup:
    enabled: true
```

| Key | Default | Meaning |
| --- | --- | --- |
| `enabled` | `false` | Turns cleanup on. Requires the `unused-volume-scan` controller |
| `minUnusedAge` | `3d` | How long a claim must stay unused, at least `24h`. Without the chart the binary defaults to `7d` |
| `reasons` | all three | Eligible [unused reasons](unused-volumes.md#what-counts-as-unused): `no_consumer_pod`, `statefulset_scaled_down`, `unbound` |
| `includeNamespaces` | `[]` | Namespaces in scope. Empty means all |
| `excludeNamespaces` | `[kube-system]` | Never cleaned up. Exclude wins over include |
| `maxDeletionsPerPass` | `1` | Claims deleted per hourly scan, 1 to 100 |
| `alertEnabled` | `true` | Needs `alertmanager.enabled`, see [Alerting](alerting.md#orphan-pvc-cleanup-alerts) |
| `alertBefore` | `6h` | The least notice any deletion gets, at least `1h` |
| `finalSnapshot.enabled` | `false` | See [Final snapshot](#final-snapshot) |
| `finalSnapshot.namespace` | `velero` | The namespace Velero watches |
| `finalSnapshot.ttl` | `30d` | How long Velero keeps the backup, at least `1h` |
| `finalSnapshot.storageLocation`, `finalSnapshot.volumeSnapshotLocations` | `""`, `[]` | Empty uses the Velero defaults |
| `finalSnapshot.snapshotMoveData` | `false` | Uploads the snapshot data to the backup storage |

Durations are whole numbers with `m`, `h`, or `d`, such as `1d12h`. For others the default applies, see [Invalid values](configuration.md#invalid-values).

Once a `statefulset_scaled_down` claim is deleted, a later scale-up starts empty. Remove the reason or opt the claims out where that data matters.

Only while `enabled` is true, the ClusterRole holds `delete` on `persistentvolumeclaims` and `list` on Deployments, ReplicaSets, DaemonSets, Jobs, and CronJobs.

## Lifecycle

1. **Eligible**: the reason and namespace are in scope, no guard protects the claim, and it is within `alertBefore` of `minUnusedAge`.
2. **Scheduled**: the scan writes the deadline to `volume-autoscaler.sh/orphan-pvc-delete-after`, never less than `alertBefore` from now. It records the Event `OrphanPvcDeletionScheduled` and sends one `OrphanPvcDeletionUpcoming` alert.
3. **Deleted**: on the first pass after the deadline, longest unused first. The scan skips a claim a Pod mounts, and a UID precondition protects a claim recreated under the same name. The Event `OrphanPvcDeleted` names the volume.
4. **Canceled**: a claim that stops being eligible before the deadline, or when cleanup is disabled, loses the annotation and gets the Event `OrphanPvcDeletionCanceled`.

With the chart defaults a claim is scheduled after 66 hours unused and deleted at 72 hours.

## State

The clock and the deadline live in the ConfigMap `storage.orphanPvcCleanup.stateConfigMap` (default `volume-autoscaler-orphan-pvc`) in the controller's namespace, one key per claim UID.

- Editing the annotations of a claim can only delay its deletion, never bring it forward.
- The clock starts when the controller first sees the claim unused and eligible, so the first deletions happen `minUnusedAge` after cleanup is enabled.
- A restart or leader failover keeps every clock.

While cleanup is enabled, the chart grants `create` on ConfigMaps and `get` and `patch` on this one name, in the release namespace only.

## Guards

A claim is never scheduled while any of these holds:

- Its `volume-autoscaler.sh/orphan-pvc-cleanup` annotation has any value but `enabled`, so a typo still protects.
- It has an owner reference.
- A workload Pod template names it, even with no Pod running.

```bash
kubectl annotate pvc -n legacy uploads volume-autoscaler.sh/orphan-pvc-cleanup=disabled
```

The guards fail closed. When the workload lists or the state cannot be read, the pass changes nothing and counts `error_total{stage="orphan_pvc_cleanup_references"}` or `error_total{stage="orphan_pvc_cleanup_state"}`. When the Pod recheck fails, that claim is skipped.

## Final snapshot

![A claim is deleted only after its Velero backup completes with a volume snapshot](../assets/storage/orphan-pvc-final-snapshot.svg)

Needs [Velero](https://github.com/vmware-tanzu/velero) with a volume snapshotter (the AWS plugin or CSI snapshot support).

| Pass | What happens |
| --- | --- |
| First after the deadline | Labels the claim `volume-autoscaler.sh/final-snapshot=<backup name>` and creates the Backup, with the Event `OrphanPvcFinalSnapshotStarted` |
| Backup runs | The claim waits as `snapshot_pending` and takes one of the `maxDeletionsPerPass` slots |
| Backup `Completed` with a volume snapshot | The claim is deleted |
| Backup failed, partially failed, or has no volume snapshot | The claim is kept, counted as `failed` with `error_total{stage="orphan_pvc_final_snapshot"}`, and `OrphanPvcDeletionFailed` is sent every pass |

- An `unbound` claim has no volume and is deleted without a backup.
- Without the Velero API every bound claim past its deadline is kept, with an `OrphanPvcDeletionFailed` alert. Alert on `error_total{stage="orphan_pvc_final_snapshot_preflight"}` to catch it early.
- A failed Backup is never retried. Fix the cause and delete it, and the next pass creates a new one:

```bash
velero backup delete orphan-pvc-<claim UID>-<deadline> --confirm
```

Find and restore a backup:

```bash
kubectl get backups -n velero -l app.kubernetes.io/managed-by=volume-autoscaler
velero restore create --from-backup <backup name>
```

The chart grants `get` and `create` on `backups.velero.io` in `finalSnapshot.namespace`, which must exist.

## Dry run

The global `dryRun` logs and counts what cleanup would do as `orphan_pvc_cleanup_total{action="dry_run"}`. It writes and deletes nothing.

## Observing it

| Signal | What it answers |
| --- | --- |
| `volume_autoscaler_orphan_pvc_cleanup_scheduled` | Claims waiting out their notice. Alert on it to review them first |
| `volume_autoscaler_orphan_pvc_cleanup_total{action}` | `scheduled`, `canceled`, `deleted`, `failed`, `deferred`, `skipped_in_use`, `snapshot_started`, `snapshot_pending`, `dry_run` |

List what is scheduled and when:

```bash
kubectl get pvc -A -o json | jq -r '.items[]
  | select(.metadata.annotations["volume-autoscaler.sh/orphan-pvc-delete-after"])
  | [.metadata.namespace, .metadata.name, .metadata.annotations["volume-autoscaler.sh/orphan-pvc-delete-after"]] | @tsv'
```

## Conclusion

Check the reclaim policy and opt out the claims you need before you enable cleanup. The [design](designs/orphan-pvc-cleanup.md) explains the reasons.
