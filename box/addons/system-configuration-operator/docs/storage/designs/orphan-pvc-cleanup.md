# Orphan PVC cleanup

| Status | Category | Since |
| --- | --- | --- |
| implemented, opt-in, disabled by default | cost | 0.2.0 |

The [unused volume scan](unused-volume-identification.md) never deletes, because "unused" says nothing about the data. Orphan PVC cleanup is the operator's explicit opt-in to delete the claims it reports.

![Orphan PVC cleanup](../../assets/storage/orphan-pvc-cleanup.svg)

## Scope: claims only

Cleanup deletes PersistentVolumeClaims and nothing else, and adds no AWS permission. The reclaim policy decides the rest: `Delete` removes the PersistentVolume and the EBS volume, `Retain` keeps both and the scan keeps reporting the volume as `released`. Deleting a `Retain` volume directly was rejected, since it would orphan the EBS volume where the scan cannot see it.

## ConfigMap, not a custom resource

One cluster-wide block, because cleanup is a property of the cluster and not of a workload. Exceptions are an annotation on the claim.

## Prior art: kube-janitor

[kube-janitor](https://codeberg.org/hjacobs/kube-janitor) gave the model, except for three properties:

| kube-janitor | Orphan PVC cleanup | Why |
|--------------|--------------------|-----|
| TTL counted from `creationTimestamp` | Counted from `unused-since` | A year-old claim detached today must not be deleted on the next run |
| Scaled-down claims count as referenced | `statefulset_scaled_down` is a selectable reason | The operator can choose |
| A failed list reads as "no references" | It pauses cleanup for the pass | An API error must never be the reason data is deleted |

## The notice and where its deadline lives

A claim is deleted once unused for `minUnusedAge`, and announced `alertBefore` ahead. No deletion gets less notice than that. A claim that leaves and re-enters eligibility is announced again, and a config change never pulls an announced deadline forward. While scheduled, its Event is the Warning `OrphanPvcDeletionScheduled`.

The clock and the deadline live in a ConfigMap in the controller's namespace that only the controller writes, keyed by claim UID. Claim annotations were rejected as the store, because anyone who can patch a claim could forge a past deadline and have the controller delete it.

- The cleanup clock starts when the controller first records the claim. The later of it and `unused-since` wins, so editing the annotation can only delay a deletion.
- The deadline annotation `orphan-pvc-delete-after` is a display copy. If it differs from the stored deadline, the claim is rescheduled instead of deleted.
- A pass that cannot read the state does nothing.

The cost is a slower first run: long-orphaned claims wait `minUnusedAge` from the moment cleanup is enabled.

## Guards

Each guard covers a claim that no Pod mounts and someone still wants. All of them fail closed: a failed workload list schedules, cancels, and deletes nothing, and a failed recheck or delete skips the claim and counts it as `failed`.

- **Workload Pod templates.** Claims named by a Deployment, ReplicaSet, DaemonSet, StatefulSet, Job, or CronJob are kept, even at zero replicas or suspended.
- **Owner references.** An owned claim belongs to another controller.
- **The opt-out annotation.** Any value of `orphan-pvc-cleanup` but `enabled` protects the claim, a misspelled `disabled` included.
- **A Pod recheck** right before every delete.
- **A UID precondition**, so a claim recreated under the same name is refused.
- **A per-pass cap.** `maxDeletionsPerPass` claims per hour, longest unused first.

## What this deliberately does not do

- **No PersistentVolume or EBS deletion.**
- **No snapshot taken by the addon.** The opt-in final snapshot below hands it to Velero.
- **No per-namespace policy.** One policy, a namespace scope, and a per-claim opt-out.

## Final snapshot through Velero

Since 0.4.0, `finalSnapshot.enabled` (disabled by default) requires a completed [Velero](https://github.com/vmware-tanzu/velero) Backup before every deletion.

- **Velero owns the snapshot**: its permissions, retention (`ttl`), and storage location. The addon gains `get` and `create` on Backups in one namespace and no AWS permission.
- **One Backup per claim and deadline.** Its name carries the claim UID and the deadline, so a restart finds it again and a rescheduled claim never reuses an old one. It selects the claim by a label with the backup name.
- **Completed is not enough.** The Backup must report at least one completed volume snapshot or data upload. Anything else keeps the claim and alerts.
- **Preflight every pass.** A missing `backups.velero.io` API is reported at once, not at the first deadline.
- **No automatic retry.** A failed Backup stays failed until an operator deletes it.
- **Polled by the hourly scan**, so a deletion lands one pass after its backup.

## Conclusion

Cleanup is opt-in, deletes only claims, and leaves each volume to its reclaim policy. Every deletion gets a full notice, and every guard fails closed.
