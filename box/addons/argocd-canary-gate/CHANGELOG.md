# Changelog

Notable changes to the argocd-canary-gate app (the container image), newest first. Entries are headed by the image version and its release date (KST).

## 0.3.0 (2026-12-31)

Recognises Rollouts the gate used to miss. Syncs that passed as `NoRollouts` can now be denied in `enforce` mode, so check the verdicts in `warn` mode first.

### Added

- Applications on other clusters are judged by the health Argo CD reports for them. One that manages a Rollout is blocked while `Suspended` or `Progressing`. No token or credentials are needed.
- `argocd.localClusterNames` lists the destination names that mean the cluster the gate runs in, where Rollouts are read directly.
- `cluster` and `health` in the response of `GET /api/v1/gate` and in the admission log line. `health` is set when the verdict rests on it.
- The tile and flyout show the strategy, step, and duration of Rollouts on other clusters, read by the browser from Argo CD.
- The tile shows how the workloads of an Application without Rollouts update, such as `Rolling update` or `Recreate`.

### Changed

- The tile reads `Not applicable` instead of `No rollouts`.

### Fixed

- A Rollout that Argo CD tracks by the `argocd.argoproj.io/tracking-id` annotation alone, the default since Argo CD v3, is recognised. Only the tracking label was read before.

## 0.2.0 (2026-12-31)

Shows the deployment strategy in the Argo CD UI extension. Which syncs are allowed or denied does not change.

### Added

- The CANARY GATE tile has a STRATEGY row naming the deployment strategy of the Rollouts, `Canary` or `Blue-green`.
- Rollouts using an unwatched strategy are visible. The tile reads `Not watched` instead of `No rollouts` when an Application manages only such Rollouts, and the flyout table has a Watched column.
- Entries in `rollouts` from `GET /api/v1/gate` carry `watched`. The list now holds every Rollout found, watched ones first, where it used to hold the watched ones only.
- The flyout table has a Duration column with the time an in-progress Rollout has spent in its current state, such as `1h 48m`. The API carries the start time as `since`. Added after the first build of this version, so the image is rebuilt at the same version.

### Changed

- The tile label follows the strategy: `Canary running`, `Blue-green running`, or `Rollouts running` when in-progress Rollouts use different strategies.
- One STATE row replaces the row per Rollout name. With several Rollouts in progress it shows how many. Rollout names are in the flyout.
- The verdict message and the `rollouts` log field mention the Rollouts the gate ignored.

### Fixed

- The denial message for a paused Rollout without steps reads `update in progress, paused` instead of `update in progress at paused`.

## 0.1.1 (2026-11-19)

Dependency update for RUSTSEC advisories. No behavior change.

### Security

The 0.1.0 image was built before these crates were updated in the lockfile, so 0.1.1 is the first image that carries the fixes.

- rustls 0.23.46 (RUSTSEC-2026-0285, 0346, 0348, 0349), rustls-webpki 0.103.17 (RUSTSEC-2026-0382), webpki-root-certs 1.0.12 (RUSTSEC-2026-0383).
- tokio 1.54.1 and rustix 1.1.6 for their unsound warnings (RUSTSEC-2026-0386, 0486).
- rustls-pemfile is removed (RUSTSEC-2025-0134). The webhook keypair is now parsed by the PEM reader in rustls-pki-types, which the crate already depends on through rustls.
- The unmaintained warning for unsafe-libyaml (RUSTSEC-2024-0449, through serde_yaml) remains, as no maintained replacement drops it.
- serde_json 1.0.157: stack overflow when parsing a Value from untrusted input (RUSTSEC-2026-0650), RawValue from a Map skipping JSON validation (RUSTSEC-2026-0649), and a non-UTF-8 error message from a `bool` map key (RUSTSEC-2026-0659). The image is rebuilt at the same version.

### Changed

- [kube](https://github.com/kube-rs/kube) 5.2.0 and k8s-openapi 0.29.0 (Kubernetes API v1_33). The image is rebuilt at the same version.
- TLS 1.3 handshakes offer the hybrid post-quantum key exchange X25519MLKEM768 first (rustls `prefer-post-quantum`). Peers without it fall back to X25519 with no extra round trip. The image is rebuilt at the same version.
- [kube](https://github.com/kube-rs/kube) 5.3.0 (from 5.2.0). The image is rebuilt at the same version.

## 0.1.0

Initial release.
