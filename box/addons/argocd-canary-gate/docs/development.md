# Development

```bash
make test        # unit tests
make coverage    # cargo llvm-cov, 70% line minimum
make lint        # rustfmt check + clippy -D warnings
make run         # run against the current kubeconfig context
make zigbuild    # static linux/amd64 + linux/arm64 binaries via cargo-zigbuild
```

## Container image

The container is `scratch` with a statically linked musl binary. The shared [release workflow](../../../../.github/workflows/_release-rust-scratch-containers.yml) builds it when the `org.opencontainers.image.version` label in the Dockerfile changes.

## Local test environment

The scripts under [scripts/e2e](../scripts/e2e) need kind, helm, cargo-zigbuild, and a docker or podman engine. The real kubeconfig is never touched.

| Script | Purpose |
| --- | --- |
| `scripts/e2e/up.sh` | Stands up a kind cluster with real Argo CD, real Argo Rollouts, and the gate built from the working tree, then prints a numbered walkthrough |
| `scripts/e2e/sync.sh <app>` | Triggers a sync the same way the UI does, so a denial lands as the kubectl error |
| `scripts/e2e/down.sh` | Removes everything |

The walkthrough covers an allowed sync against a settled Rollout, a denied sync mid-canary, the skip annotation bypass, promote-then-sync, and warn mode.

## Conclusion

`make lint`, `make test`, and `make coverage` are the checks a change has to pass. Use the kind environment to confirm a verdict against real Argo CD and Argo Rollouts.
