# Changelog

Notable changes to the system-configuration-operator (SCO) app (the container images), newest first. Entries are headed by the image version and its release date (KST).

## 0.1.0 (2027-01-01)

First release. It combines node-configuration-operator 0.3.1 and volume-autoscaler 0.4.0 in one operator and starts a new version line. See [Migration](docs/migration.md) for the move from either one. Their earlier changes are in the changelogs of [node-configuration-operator](https://github.com/younsl/addons/blob/3ce6c44c/box/addons/node-configuration-operator/CHANGELOG.md) and [volume-autoscaler](https://github.com/younsl/addons/blob/3ce6c44c/box/addons/volume-autoscaler/CHANGELOG.md).

### Added

- API group `node.system-configuration-operator.sh` with NodeConfiguration and NodeConfigurationBinding, and API group `storage.system-configuration-operator.sh` with InstanceVolumeAutoscaler and PersistentVolumeClaimAutoscaler.
- `--controllers` (env `CONTROLLERS`) picks the controllers to run: `node-configuration` (the default), `instance-volume-autoscaler`, `persistent-volume-claim-autoscaler`, and `unused-volume-scan`. The chart runs node configuration and the storage controllers in separate Deployments, each with its own ServiceAccount, RBAC, and leader Lease.
- `--storage-config` (env `STORAGE_CONFIG_FILE`) names the config file of the storage controllers.
- `storage validate` and `storage unused` subcommands.
- `orphanPvcCleanup.stateConfigMap` names the ConfigMap of the cleanup state.

### Changed

- The `volume_autoscaler_*` metrics are served on port 8080 with the metrics of the operator, under the same names and labels.
- The storage config keys `leaderElect`, `leaseName`, `logLevel`, `logFormat`, `healthPort`, and `metricsPort` are ignored with a warning. The operator flags replace them.
- Every direct dependency is at its latest release, including prometheus-client 0.26.0, tokio 1.55.1, and rustls 0.23.49.
