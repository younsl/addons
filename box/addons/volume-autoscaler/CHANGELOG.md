# Changelog

Notable changes to the volume-autoscaler app (the container image), newest first. Entries are headed by the image version and its release date (KST).

## 0.4.0 (2026-11-27)

Adds an opt-in Velero final snapshot before orphan PVC cleanup deletes a claim.

### Added

- Final snapshot, configured by the new `orphanPvcCleanup.finalSnapshot` block and disabled by default. With it enabled, a bound claim past its deadline is deleted only after a Velero Backup of it has completed with at least one volume snapshot. The addon creates the Backup and takes no snapshot by itself, so no AWS permission is added. See [docs/orphan-pvc-cleanup.md](docs/orphan-pvc-cleanup.md#final-snapshot).
- The first pass after the deadline labels the claim `volume-autoscaler.sh/final-snapshot` and creates the Backup `orphan-pvc-<claim UID>-<deadline>` in `finalSnapshot.namespace` (default `velero`), with a Normal Event `OrphanPvcFinalSnapshotStarted`. The claim is deleted on the first later pass that finds the Backup `Completed`, and the `OrphanPvcDeleted` Event and alert name the Backup.
- A Backup that fails, partially fails, or completes without a volume snapshot keeps the claim and sends `OrphanPvcDeletionFailed` every pass. It is not retried until an operator deletes the Backup. A claim that never bound has no volume and is deleted without a Backup.
- `finalSnapshot.ttl` (default `30d`, at least `1h`) sets how long Velero keeps the Backup and its snapshots. `storageLocation`, `volumeSnapshotLocations`, and `snapshotMoveData` pass through to the Backup.
- A preflight on every pass checks that the cluster serves the Velero Backup API (`backups.velero.io`). Without it, bound claims past their deadline are kept with an `OrphanPvcDeletionFailed` alert, and no claim is labeled and no Backup is attempted. Added after the first build of this version, so the image is rebuilt at the same version.
- `volume_autoscaler_orphan_pvc_cleanup_total` actions `snapshot_started` and `snapshot_pending`, and the `volume_autoscaler_error_total` stages `orphan_pvc_final_snapshot_preflight` and `orphan_pvc_final_snapshot`.

### Security

- [kube](https://github.com/kube-rs/kube) 4.2.1 (RUSTSEC-2026-0600). The addon builds kube with rustls only, so the affected `openssl-tls` path was never compiled in. `cargo audit` reports no vulnerability. The unmaintained warnings for chrono and unsafe-libyaml (through serde_yaml) remain, as neither has a replacement release.
- serde_json 1.0.157: stack overflow when parsing a Value from untrusted input (RUSTSEC-2026-0650), RawValue from a Map skipping JSON validation (RUSTSEC-2026-0649), and a non-UTF-8 error message from a `bool` map key (RUSTSEC-2026-0659). The image is rebuilt at the same version.

### Changed

- [kube](https://github.com/kube-rs/kube) 5.2.0 and k8s-openapi 0.29.0 (Kubernetes API v1_33). The image is rebuilt at the same version.
- [kube](https://github.com/kube-rs/kube) 5.3.0 (from 5.2.0). The image is rebuilt at the same version.

### Fixed

- `volume_autoscaler_root_usage_percent` and `volume_autoscaler_root_volume_size_gib` kept the last reading of every instance the process had ever measured, so terminated instances, most of them replaced Karpenter nodes, stayed exported until a restart. Both gauges are now served by a collector from a snapshot of the last completed reconcile pass, as the Prometheus exporter guidelines recommend for values that are expensive to read. A terminated instance has no series from the next pass on, a scrape never sees a half-finished pass, and a pass that fails to discover instances keeps the previous snapshot. An instance whose measurement failed has no usage series until a later pass measures it, and the failure is still counted in `volume_autoscaler_error_total{stage="measure"}`. Metric names and labels are unchanged. The image is rebuilt at the same version.

## 0.3.0 (2026-11-24)

Enforces the SSM Run Command timeout floor and adds AWS Emulator tests for the EC2 root volume growth path.

### Fixed

- `ssmCommandTimeout` below `30s` is raised to `30s` with a config warning. SSM rejects a `TimeoutSeconds` below 30, so a shorter value failed every measure and resize on real AWS.

### Changed

- Startup fails inside a cluster when `leaderElect` is `true` but `POD_NAME` or `POD_NAMESPACE` is unset. It used to run every replica without leader election, so two replicas could reconcile the same volumes and claims. The chart always sets both. Outside a cluster (a local run) it logs a warning and runs directly. Added after the first build of this version, so the image is rebuilt at the same version.
- AWS SDK update within semver: aws-config 1.13.3, aws-sdk-ec2 1.283.0, aws-sdk-ssm 1.139.0, and the smithy runtime crates. The pin-utils unmaintained warning from the previous SDK is gone.

### Security

- No patchable advisory. `cargo audit` and a Trivy scan of the lockfile report no vulnerability. The unmaintained warnings for chrono and unsafe-libyaml (through serde_yaml) remain, as neither has a replacement release.

### Development

- `make emulator-test` runs ignored tests against [AWS Emulator](https://github.com/aws/aws-emulator) through the real AWS SDK clients: instance discovery, the `modifying`, `optimizing`, `completed` states of a resize, the `IncorrectModificationState` refusal, throughput and IOPS changes, SSM Run Command results, and a full reconcile pass. See [docs/development.md](docs/development.md#aws-emulator).

## 0.2.1 (2026-11-18)

Dependency update for RUSTSEC advisories. No behavior change.

### Security

Only the crates with an advisory move, so the lockfile stays close to 0.2.0.

- url 2.5.9 (RUSTSEC-2026-0592), released after the first build of this version, so the image is rebuilt at the same version.
- rustls 0.23.46 (RUSTSEC-2026-0346, 0347, 0348, 0349), rustls-webpki 0.103.17 (RUSTSEC-2026-0382), webpki-root-certs 1.0.12 (RUSTSEC-2026-0383).
- ctutils 0.4.8 (RUSTSEC-2026-0385).
- tokio 1.54.1 and rustix 1.1.6 for their unsound warnings (RUSTSEC-2026-0386, 0486).
- The unmaintained warnings for chrono, pin-utils (through the AWS SDK), and unsafe-libyaml (through serde_yaml) remain, as none has a replacement release in the current dependency set.

## 0.2.0 (2026-11-10)

Adds opt-in orphan PVC cleanup and moves every annotation to the `volume-autoscaler.sh/` prefix.

### Added

- Orphan PVC cleanup, configured by the new `orphanPvcCleanup` config block and disabled by default. It deletes PersistentVolumeClaims the unused volume scan reports, never a PersistentVolume or an EBS volume, which follow their own reclaim policy. See [docs/orphan-pvc-cleanup.md](docs/orphan-pvc-cleanup.md).
- A claim is deleted once it has been unused for `minUnusedAge` (default `7d`, at least `24h`), with a Normal Event `OrphanPvcDeleted`. It is scheduled `alertBefore` ahead with a `volume-autoscaler.sh/orphan-pvc-delete-after` annotation and a Warning Event `OrphanPvcDeletionScheduled`, and the deadline is never less than `alertBefore` after scheduling, so even claims unused for months are announced first. The unused clock and the deadline live in a `<fullname>-orphan-pvc` ConfigMap only the controller writes, so a restart neither resets nor skips them and nothing on the claim can bring a deletion forward: the claim's `unused-since` can only delay the clock, and its deadline annotation is a display copy honored only when it matches the stored one.
- A scheduled claim that stops being eligible is canceled with a Normal Event `OrphanPvcDeletionCanceled`, and a later schedule announces it again.
- `reasons` (default all of `no_consumer_pod`, `statefulset_scaled_down`, and `unbound`), `includeNamespaces`, `excludeNamespaces` (default `[kube-system]`), and `maxDeletionsPerPass` (default `1`, 1 to 100) scope what is deleted.
- Alertmanager alerts `OrphanPvcDeletionUpcoming` (warning), `OrphanPvcDeleted` (info), and `OrphanPvcDeletionFailed` (warning), switched by `orphanPvcCleanup.alertEnabled` (default `true`) behind `alertmanager.enabled`. The upcoming alert is sent once per claim, `orphanPvcCleanup.alertBefore` (default `6h`, at least `1h`) before its deadline, and recorded in the cleanup state so a restart never repeats it.
- Guards that keep a claim: the `volume-autoscaler.sh/orphan-pvc-cleanup` annotation with any value but `enabled`, an owner reference, and a Deployment, ReplicaSet, DaemonSet, StatefulSet, Job, or CronJob Pod template naming the claim. Each delete rechecks for a mounting Pod and carries a UID precondition. A failed list pauses cleanup for the pass.
- Metrics `volume_autoscaler_orphan_pvc_cleanup_total{action}` and `volume_autoscaler_orphan_pvc_cleanup_scheduled`, and `volume_autoscaler_error_total` stages `orphan_pvc_cleanup_references`, `orphan_pvc_cleanup_state`, `orphan_pvc_cleanup_recheck`, and `orphan_pvc_delete`.

### Changed

- Duration keys accept `d` for days (`7d`, `1d12h`) and reject fractions. A value such as `1.5h`, valid in 0.1.0, is now invalid.
- Invalid config values fail open. An unparseable or out-of-range value takes its default or is clamped, a feature missing what it needs (such as `alertmanager.enabled` without `url`) is turned off, and unknown or retired keys are ignored. Each correction is logged at WARN on startup and printed by `volume-autoscaler validate`. Only a missing `region`, malformed YAML, or a value of the wrong type still fail startup.
- Annotation prefix `volume-autoscaler.sh/` (was `volume-autoscaler/`), the same domain as the API group. Update kubectl commands, dashboards, and alerts that read the old keys, and escape the dot in custom-columns and JSONPath as `volume-autoscaler\.sh/`.
- 0.1.0 keys are still read where losing them would hurt: the `unused-since` clock, so the 24-hour grace period does not restart, and the `protective-cordon` mark, so a Node cordoned by 0.1.0 is still uncordoned. Every 0.1.0 key is removed on the next write to the object.

## 0.1.0 (2026-11-04)

First release under the volume-autoscaler name, the successor of external-ebs-autoresizer (last released as 0.8.0), which is no longer released. It adds a second autoscaler for PersistentVolumeClaims. Both run from one image.

### Added

- `PersistentVolumeClaimAutoscaler` custom resource (`autoscaling.volume-autoscaler.sh/v1alpha1`, namespaced, short name `pvca`). It grows every claim of a StatefulSet, or one PersistentVolumeClaim, when space or inode utilization from `kubelet_volume_stats_*` crosses the target. See [docs/persistent-volume-claim-autoscaler.md](docs/persistent-volume-claim-autoscaler.md).
- The spec follows the HorizontalPodAutoscaler: `scaleTargetRef`, `maxCapacity`, `metrics` (`storage` and `inodes`), and `behavior.scaleUp` with `Percent` and `GiB` policies, `selectPolicy`, and `cooldownDuration` (default `30m`, at least `1m`). The schema and CEL rules reject an invalid spec on admission.
- A claim is left alone when it is not bound, its StorageClass does not allow expansion, its previous resize has not finished, or it has no metrics. After a resize it also waits, as `AwaitingFilesystemResize`, until kubelet reports a larger filesystem than the one recorded in `status.claims[].capacityAtLastScale`, so a stale measurement never grows it twice. Each step is clamped to `maxCapacity`. Two autoscalers targeting the same claim both stop with `AmbiguousSelector`.
- StorageClass pre-check. A missing or non-expandable class on a target claim or on a StatefulSet `volumeClaimTemplate` (the default class when the template names none) turns `AbleToScale` false with reason `VolumeExpansionNotAllowed` and records one Warning Event, before the first claim exists.
- A claim with the Argo CD `argocd.argoproj.io/tracking-id` annotation shows its Application in `status.claims[].trackedBy`, and each resize records a `GitOpsDriftExpected` Warning Event naming the `ignoreDifferences` entry the Application needs to accept the larger size.
- `kubectl get pvca` and `kubectl get iva` print `TARGET`, `STATUS`, `VOLUMES`, `UTILIZATION`, `MAXSIZE`, `LASTSCALE`, and `AGE`. `status.claims` lists each claim's capacity, desired capacity, utilization, cooldown, and reason.
- `--controllers` flag (env `CONTROLLERS`) choosing which of `instance-volume-autoscaler`, `persistent-volume-claim-autoscaler`, and `unused-volume-scan` run. All three by default.
- `metrics` config block (`url`, `tenantId`, `labelSelector`) shared by the claim autoscaler and the throughput recommender. It serves a cluster-local Prometheus and a central Mimir, where `labelSelector` (for example `cluster: prd`) scopes every query to this cluster.
- `claimReconcileInterval` config key (default `1m`, at least `10s`).
- `crdgen` build binary (`make crd`) that renders both CRDs into the chart from the Rust types. A drift test fails `cargo test` when the chart is stale, and the image ships only the controller binary.
- Metrics `volume_autoscaler_claim_utilization_percent`, `volume_autoscaler_claim_capacity_bytes`, `volume_autoscaler_claim_resize_total`, `volume_autoscaler_claim_skip_total`, and `volume_autoscaler_claim_reconcile_total`.
- Examples [examples/statefulset.yaml](examples/statefulset.yaml) and [examples/persistent-volume-claim.yaml](examples/persistent-volume-claim.yaml).

### Changed

- Renamed from external-ebs-autoresizer. Image `ghcr.io/younsl/volume-autoscaler`, API group `autoscaling.volume-autoscaler.sh` (was `autoscaling.external-ebs-autoresizer.sh`), metric prefix `volume_autoscaler_` (was `external_ebs_autoresizer_`), annotation prefix `volume-autoscaler/` (was `external-ebs-autoresizer/`), and config path `/etc/volume-autoscaler/config.yaml`. InstanceVolumeAutoscaler resources must be recreated in the new group.
- `throughputRecommendation.prometheusUrl` and `prometheusTenantId` moved to `metrics.url` and `metrics.tenantId`. The old keys fail startup with a pointer to the new ones.
- Root volume sizes are read with one `DescribeVolumes` call per 100 volumes instead of one per running instance.
- The claim autoscaler reads claims, StatefulSets, StorageClasses, and autoscalers from watch caches holding only the fields it uses, and queries Prometheus for the target claims only. It needs `watch` on PersistentVolumeClaims, StatefulSets, and StorageClasses.
- The async runtime runs two worker threads instead of one per node core.
- In a benchmark with 300 instances (30 targeted) and 200 claims under 10 autoscalers, CPU time fell 62 percent and peak memory 45 percent against the same workload on the previous code.

### Removed

- The `crd`, `autoscalers`, and `instances` subcommands. CRDs come from the `crdgen` build binary, and `kubectl get iva` with `status.instances` shows what the other two printed.
- The AWS SDK's legacy HTTP client (hyper 0.14, rustls 0.21, ring). Every client now shares one rustls stack on aws-lc-rs, and the binary is 1.4 MB smaller.
