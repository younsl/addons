# Changelog

Notable changes to the system-configuration-operator (SCO) app (the container images), newest first. Entries are headed by the image version and its release date (KST).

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
