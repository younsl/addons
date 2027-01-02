# Releasing

A release starts on a push to `main` that changes a version value, and skips a version that is already published. No release is tag-based. The image comes from the shared [Release Rust Scratch Containers](../../../../.github/workflows/_release-rust-scratch-containers.yml) workflow and the chart from [Release Charts](../../../../.github/workflows/_release-charts.yml).

| Artifact | Bump this | Published to |
| --- | --- | --- |
| Container image | `org.opencontainers.image.version` label in `Dockerfile` | `ghcr.io/younsl/hyperbilling-mcp` |
| Helm chart | `version` in `charts/hyperbilling-mcp/Chart.yaml` | `ghcr.io/younsl/charts/hyperbilling-mcp` |

## Steps

1. Bump the version in `Cargo.toml` and the `Dockerfile` label together. Set `appVersion` in `Chart.yaml` to the same value and bump the chart `version`.
2. Add the release to `CHANGELOG.md`, headed by the version and the release date as `YYYY-MM-DD KST`.
3. Push to `main`.

The image release runs these jobs, and a failing test or scan stops the release before anything is pushed.

| Job | Gate |
| --- | --- |
| test | Documentation page build, formatting, clippy, tests, and 70% line coverage |
| scan | Trivy on every lockfile under `box/addons/hyperbilling-mcp`. Any CRITICAL, HIGH, or MEDIUM vulnerability fails the release, with or without a fix available |
| build-binaries | Documentation page build, then static musl binaries for both architectures with cargo-zigbuild |
| build-docker | One multi-platform image tagged with the version and `latest` |

The chart releases in its own workflow, so push the image version before or with a chart whose `appVersion` points at it.

The image is `scratch` with a stripped static binary, so an image scanner sees no package inside it. The lockfile scan is the one that covers the Rust dependencies in `Cargo.lock` and the documentation page dependencies in `web/package-lock.json`.

## Re-release

To rebuild a published image, run the image workflow by hand with `project` set to `hyperbilling-mcp` and `force` enabled. For the chart, run Release Charts with `chart` set to `hyperbilling-mcp` and `force` enabled. Both overwrite the tag.

## Toolchain pins

The build pins Rust 1.101.0, zig 0.15.2, and cargo-zigbuild 0.25.1. The release builds the documentation page with Node 24, and local builds read `web/.node-version`. Statically linked musl binaries built with zig 0.16.0 grew their memory without bound at runtime, so bump zig only after watching the memory of a rebuilt image stay flat.
