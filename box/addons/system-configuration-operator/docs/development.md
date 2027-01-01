# Development

## Layout

One Cargo workspace of five crates next to the chart. The root `Cargo.toml` holds the version, dependency versions, lints, and release profile. Each image is built from the directory of its crate.

| Path | Role |
| --- | --- |
| `crates/node-controller/` | The system-configuration-operator image |
| `crates/node-agent/` | The system-configuration-agent image |
| `crates/storage-controller/` | The system-configuration-storage image |
| `crates/common/` | NodeConfiguration types, revision hash, leader election, and process plumbing |
| `crates/crdgen/` | Renders the chart CRDs, in no image |
| `charts/` | The Helm chart, with one `templates/` directory per component |

Where to start reading:

| Path | Role |
| --- | --- |
| `crates/common/src/crd.rs` | The types the CRD is generated from |
| `crates/common/src/crd/validate.rs` | Checks the schema cannot express |
| `crates/node-controller/src/controller/rollout.rs` | Which node gets which revision, within the budget |
| `crates/node-agent/src/reconcile.rs` | One run of a binding and its status |
| `crates/node-agent/src/rules.rs` | The rule actions |
| `crates/node-agent/src/hostfs.rs` | Path resolution and atomic writes inside the host mount |
| `crates/storage-controller/src/daemon.rs` | Builds the storage controllers and runs their loops |
| `crates/storage-controller/src/autoscaler/` | The two autoscaler types |

## Commands

| Command | Purpose |
| --- | --- |
| `make lint` | rustfmt check and clippy with warnings denied |
| `make test` | Unit tests and the CRD drift test |
| `make coverage` | Enforce 70 percent line coverage |
| `make emulator-test` | EC2 and SSM tests, needs docker or podman |
| `make validate` | Check the example storage config |
| `make crd` | Regenerate the chart CRDs |
| `make zigbuild` | Static musl binaries for amd64 and arm64 |

After changing a CRD type, run `make crd` and commit both, or the drift test fails.

## Testing

Rule tests use a temporary directory as the host root. The controller and agent loops run against a mock API server.

## AWS Emulator

![AWS Emulator tests](assets/storage/aws-emulator-tests.svg)

`make emulator-test` runs the ignored tests in `crates/storage-controller/src/aws_emulator.rs` against [AWS Emulator](https://github.com/aws/aws-emulator) on 127.0.0.1:9297, with no AWS account. They refuse to start unless `AWS_ENDPOINT_URL` is a loopback address. The cases cover discovery, every gate that leaves a volume alone, growth and cooldown, rejected and combined changes, a fleet with a broken instance, a guest without `growpart`, and missing IAM permissions.

The emulated guest has no `growpart` or `xfs_growfs`. The unit tests in `crates/storage-controller/src/scripts.rs` run the measure and resize scripts in a real shell with stand-ins for the disk tools.

## Release

Each release runs on push to `main`. For the images, bump `org.opencontainers.image.version` in the three Dockerfiles, which share a version. For the chart, bump `version` in `Chart.yaml`. The chart pulls the images at its app version.

## Conclusion

Change the Rust types first, then run `make crd`, `make lint`, and `make test`. A release is a version bump pushed to `main`.
