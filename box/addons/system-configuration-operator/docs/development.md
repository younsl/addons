# Development

## Layout

The component is one [Cargo workspace](https://doc.rust-lang.org/cargo/reference/workspaces.html) of five crates under `crates/`, next to the chart. The root `Cargo.toml` holds the version, the dependency versions, the lints, and the release profile, and one `Cargo.lock` pins every image to the same dependencies. Each image is built from the directory of its crate.

| Path | Role |
| --- | --- |
| `crates/node-controller/` | The node controller: crate and Dockerfile of the system-configuration-operator image |
| `crates/node-agent/` | The agent: crate and Dockerfile of the system-configuration-agent image |
| `crates/storage-controller/` | The storage controllers: crate and Dockerfile of the system-configuration-storage image |
| `crates/common/` | What the images share: the NodeConfiguration types, the revision hash, leader election, and the process plumbing |
| `crates/crdgen/` | The build tool that renders the chart CRDs, in no image |
| `charts/` | The Helm chart. `templates/` has one directory per component, named after its crate, next to the shared helpers and the generated CRDs |
| `Cargo.toml` | The [workspace](https://doc.rust-lang.org/cargo/reference/workspaces.html): shared package fields, dependency versions, lints, and the release profile |

| Path | Role |
| --- | --- |
| `crates/common/src/crd.rs` | The NodeConfiguration types the CRD is generated from |
| `crates/common/src/crd/validate.rs` | Checks the schema cannot express, shared by the controller and the agent |
| `crates/common/src/crd/binding.rs` | The NodeConfigurationBinding type |
| `crates/common/src/payload.rs` | The revision hash |
| `crates/common/src/boot.rs` | Shared flags, logging, the shutdown signal, and the startup log with the build information |
| `crates/common/src/leader.rs` | Leader election over a Lease |
| `crates/common/src/telemetry/` | Health and metrics server |
| `crates/node-controller/src/controller/rollout.rs` | Which node gets which revision, within the budget |
| `crates/node-controller/src/controller/status.rs` | Conditions and counts |
| `crates/node-controller/src/controller/cordon.rs` | Cordon and uncordon of a node that moves, with the Node events |
| `crates/node-controller/src/controller/cleanup.rs` | Bindings and cordons a deleted NodeConfiguration left behind |
| `crates/node-controller/src/controller/agentset.rs` | The agent DaemonSet and its PodMonitor |
| `crates/node-agent/src/reconcile.rs` | One run of a binding and its status |
| `crates/node-agent/src/hostfs.rs` | Path resolution and atomic writes inside the host mount |
| `crates/node-agent/src/rules.rs` | The rule actions |
| `crates/node-agent/src/script.rs` | The script runner and its host helper |
| `crates/storage-controller/src/daemon.rs` | Builds the storage controllers and runs their loops |
| `crates/storage-controller/src/autoscaler/` | The two autoscaler types and their controllers |
| `crates/storage-controller/src/pvscan.rs` | The unused volume scan |
| `crates/crdgen/src/lib.rs` | Renders the chart CRDs |

## Commands

| Command | Purpose |
| --- | --- |
| `make lint` | rustfmt check and clippy with warnings denied |
| `make test` | Unit tests of every crate and the CRD drift test |
| `make coverage` | Enforce 70 percent line coverage of the operator, the agent, and the storage crate |
| `make emulator-test` | EC2 and SSM tests against AWS Emulator, needs docker or podman |
| `make validate` | Check the example storage config file |
| `make crd` | Regenerate the chart CRDs from the Rust types |
| `make zigbuild` | Static musl binaries of every image for amd64 and arm64 |

The chart CRDs are generated. Change the Rust type, run `make crd`, and commit both. The drift test fails when they differ.

## Testing

The rule engine only needs a directory, so its tests run against a temporary directory that stands in for the host root. The rollout planner is a pure function over nodes and bindings. The controller and agent loops run against a mock API server.

## AWS Emulator

![AWS Emulator tests](assets/storage/aws-emulator-tests.svg)

The EC2 side of the instance volume path runs against [AWS Emulator](https://github.com/aws/aws-emulator) through the real AWS SDK clients, with no AWS account. `make emulator-test` builds the emulator image from crates/storage-controller/tests/aws-emulator/Dockerfile (the RPM is verified against the AWS publishing key), starts it on 127.0.0.1:9297, and runs the ignored tests in crates/storage-controller/src/aws_emulator.rs. They cover instance discovery, the `modifying`, `optimizing`, `completed` states of a root volume resize, the `IncorrectModificationState` refusal while one is in progress, throughput and IOPS changes, SSM Run Command results, and a full reconcile pass that grows a tagged instance.

The emulated guest shell has no `df`, `growpart`, or `xfs_growfs`, so the reconcile test scripts the filesystem side and the measure and resize scripts themselves are not run. The tests refuse to start unless `AWS_ENDPOINT_URL` points at a loopback address, so they never reach a real account.

## Release

Bump `org.opencontainers.image.version` in the Dockerfiles of `crates/node-controller`, `crates/node-agent`, and `crates/storage-controller` for the images, and `version` in `Chart.yaml` for the chart. The images share a version, and the chart pulls them at its app version. Each release runs on push to `main`. The release workflow tests the whole workspace for the node controller image, and its own crate for each of the others.

## Conclusion

The Rust types are the source of the CRDs, the chart, and the checks, so a change starts there and `make crd`, `make lint`, and `make test` carry it through. A release is a version bump pushed to `main`, nothing else.
