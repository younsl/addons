# Releasing

A release starts on a push to `main` that changes the version label in the Dockerfile, and skips a version that is already published. No release is tag-based. The shared [Release Rust Scratch Containers](../../../../../.github/workflows/_release-rust-scratch-containers.yml) workflow builds it.

| Artifact | Bump this | Published to |
| --- | --- | --- |
| Container image | `org.opencontainers.image.version` label in `Dockerfile` | `ghcr.io/younsl/imds-bridge` |

## Steps

1. Bump the version in `Cargo.toml` and the `Dockerfile` label together.
2. Add the release to `CHANGELOG.md`, headed by the version and the release date as `YYYY-MM-DD KST`.
3. Push to `main`.

The release runs these jobs, and a failing test or scan stops the release before anything is pushed.

| Job | Gate |
| --- | --- |
| test | Formatting, clippy, tests, and 70% line coverage |
| scan | Trivy on every lockfile under `box/addons/containers/imds-bridge`. Any CRITICAL or HIGH vulnerability fails the release, with or without a fix available |
| build-binaries | Static musl binaries for both architectures with cargo-zigbuild |
| build-docker | One multi-platform image tagged with the version and `latest` |

The image is `scratch` with a stripped static binary, so an image scanner sees no package inside it. The lockfile scan is the one that covers the Rust dependencies in `Cargo.lock`.

## Re-release

To rebuild a published version, run the workflow by hand with `project` set to `imds-bridge` and `force` enabled. It overwrites the tag.

## Toolchain pins

The build pins Rust 1.101.0, zig 0.15.2, and cargo-zigbuild 0.25.1. Statically linked musl binaries built with zig 0.16.0 grew their memory without bound at runtime, so bump zig only after watching the memory of a rebuilt image stay flat.
