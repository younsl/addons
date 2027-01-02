# Changelog

Notable changes to the system-configuration-operator (SCO) app (the container images), newest first. Entries are headed by the image version and its release date (KST).

## 0.2.0 (2027-01-01)

Fewer API calls, less memory, rollout metrics, and logs that name what stopped, stalled, or failed to grow. No value, CRD, or permission changes.

### Added

- Logs that explain why a component stopped: the signal and uptime of a normal stop, and an ERROR for a stop without a signal, a lost leader lease, a failed HTTP server, and a panic, which is now a JSON line. See [Logs](docs/logs.md).
- A watchdog in every component logs an ERROR when a loop hangs or no longer runs, and again when it recovers.
- A failed root volume growth logs its volume, stage, sizes, usage, and what is left behind. A failed or unfinished PersistentVolumeClaim growth, and an autoscaler that lost its target or metric, log an ERROR.
- Every HTTPS client of the three components is tested to offer the post-quantum key exchange X25519MLKEM768 first, and the `Starting` log line shows it as `tls_key_exchange`. See [Security](docs/security.md#post-quantum-tls).
- Rollout metrics of the node controller: the node counts and the `Progressing` reason of every NodeConfiguration, and a histogram of the time until every node is configured. See [Rollout metrics](docs/metrics.md#rollout-metrics).
- Agent sync metrics of the node controller: results of the DaemonSet and PodMonitor syncs, which tell a failed request from an invalid object, and the time of the last success. See [Agent sync metrics](docs/metrics.md#agent-sync-metrics).

### Changed

- A node heartbeat no longer starts a pass of every NodeConfiguration. The node controller watches only the metadata of nodes and reacts to new, deleted, relabeled, and cordoned ones. With 20 idle nodes and 3 NodeConfigurations it lists nothing between resyncs, and the node watch carries 90 percent less data.
- The status write of a PersistentVolumeClaimAutoscaler no longer starts another pass. With a metric that changes every 15 seconds this is 43 percent fewer Prometheus queries, and a metric that changes on every query can no longer keep the loop busy. The queries of one pass run at the same time.
- The root volume resizer looks up the volumes of targeted instances only, not of every running instance in the account, and writes an InstanceVolumeAutoscaler status only when it changed.
- The agent reads the bindings of its node from its watch instead of listing them on every run, and runs on two worker threads whatever the size of the node.
- The throughput recommender runs its queries and its EC2 calls at the same time.
- The node controller lists the bindings of a NodeConfiguration without their rules, 50 at a time. Decoding 200 bindings with 20 KiB of rules each takes 0.2 MiB at its peak instead of 8 MiB.
- The unused volume scan and the node lists read only the fields they use. Decoding a page of 100 Pods takes 0.1 MiB instead of 4 MiB, in a quarter of the time.
- The agent notices the end of a script within milliseconds instead of at the next 50 ms check, which shortens every run with script rules.

### Fixed

- One root volume that no longer exists failed the pass for every instance. Only its own instance is skipped now, with the reason `NoRootVolume`.
- An SSM command whose result may not be read failed only after the whole command timeout. It fails at once now.
- The filesystem step failed without a message on a root device that has no partition number, such as LVM. The reason is now in the log and the status.
- A script rule that wrote a lot to its error output could exhaust the memory of the agent. Only the last 4 KiB are kept now, of which the status shows the last 300 characters as before.

## 0.1.0 (2027-01-01)

First release. It combines node-configuration-operator 0.3.1 and volume-autoscaler 0.4.0 in one operator and starts a new version line. See [Migration](docs/migration.md) for the move from either one. Their earlier changes are in the changelogs of [node-configuration-operator](https://github.com/younsl/addons/blob/3ce6c44c/box/addons/node-configuration-operator/CHANGELOG.md) and [volume-autoscaler](https://github.com/younsl/addons/blob/3ce6c44c/box/addons/volume-autoscaler/CHANGELOG.md).

### Added

- API group `node.system-configuration-operator.sh` with NodeConfiguration and NodeConfigurationBinding, and API group `storage.system-configuration-operator.sh` with InstanceVolumeAutoscaler and PersistentVolumeClaimAutoscaler.
- Three images under one version: system-configuration-operator (the node controller), system-configuration-agent, and system-configuration-storage (the storage controllers). The chart runs node configuration and the storage controllers in separate Deployments, each with its own image, ServiceAccount, RBAC, and leader Lease.
- `system-configuration-storage --controllers` (env `CONTROLLERS`) picks the storage controllers to run: `instance-volume-autoscaler`, `persistent-volume-claim-autoscaler`, and `unused-volume-scan`, all by default. The chart runs node configuration and storage by default.
- `system-configuration-storage --config` (env `STORAGE_CONFIG_FILE`) names the config file of the storage controllers.
- `validate` and `unused` subcommands of system-configuration-storage.
- `volume_autoscaler_build_info` metric with the build of the storage controllers.
- `orphanPvcCleanup.stateConfigMap` names the ConfigMap of the cleanup state.

### Changed

- The storage controllers start without `region` and `metrics.url`. The region falls back to `AWS_REGION` and the instance metadata, a PersistentVolumeClaimAutoscaler without a metrics backend reports `FailedGetResourceMetric`, and no AWS API is called while no InstanceVolumeAutoscaler exists.
- The `volume_autoscaler_*` metrics are served on port 8080, under the same names and labels.
- The storage config keys `leaderElect`, `leaseName`, `logLevel`, `logFormat`, `healthPort`, and `metricsPort` are ignored with a warning. Flags replace them.
- Every direct dependency is at its latest release, including prometheus-client 0.26.0, tokio 1.55.1, and rustls 0.23.49.
