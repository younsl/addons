# argocd-canary-gate

[![Maturity](https://img.shields.io/badge/maturity-sandbox-black?style=flat-square&logo=semver&logoColor=white)](../README.md#maturity)
[![GitHub Container Registry](https://img.shields.io/badge/ghcr.io-argocd--canary--gate-black?style=flat-square&logo=docker&logoColor=white)](https://github.com/younsl/addons/pkgs/container/argocd-canary-gate)
[![Helm Chart](https://img.shields.io/badge/ghcr.io-charts%2Fargocd--canary--gate-black?style=flat-square&logo=helm&logoColor=white)](https://github.com/younsl/addons/pkgs/container/charts%2Fargocd-canary-gate)
[![Rust](https://img.shields.io/badge/rust-1.101.0-black?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Argo Rollouts](https://img.shields.io/badge/argo%20rollouts-v1.8-black?style=flat-square&logo=argo&logoColor=white)](https://argoproj.github.io/rollouts/)
[![GitHub license](https://img.shields.io/github/license/younsl/addons?style=flat-square&color=black)](https://github.com/younsl/addons/blob/main/LICENSE)

Blocks an [Argo CD Application](https://argo-cd.readthedocs.io/en/stable/operator-manual/declarative-setup/#applications) sync while an [Argo Rollouts](https://argoproj.github.io/rollouts/) canary owned by that Application is still in progress. A sync that lands mid-canary hands the Rollout new desired state, which restarts the step progression and throws away the analysis the canary was running. The gate refuses that sync until the rollout is promoted, finished, or aborted. An Application that manages no Rollout syncs freely.

![argocd-canary-gate architecture](docs/assets/architecture.svg)

## Features

- **[Every sync path](docs/how-it-works.md#why-a-webhook)**: One admission webhook covers the UI, the CLI, and the REST API
- **[Rollout status](docs/how-it-works.md#rollout-status)**: Blocks a sync while a canary is progressing, paused, or rolling back
- **[Other clusters](docs/how-it-works.md#application-health)**: Judged by the health Argo CD reports, with no credentials for those clusters
- **[Enforce and warn modes](docs/configuration.md#mode)**: Warn mode lets the sync through with a warning, to measure the impact first
- **[UI extension](docs/ui-extension.md)**: Shows the verdict in the Application status panel before anyone presses Sync

## Install

```bash
helm install argocd-canary-gate \
  oci://ghcr.io/younsl/charts/argocd-canary-gate \
  --namespace argocd \
  --values values.yaml
```

## Documentation

- [How it works](docs/how-it-works.md): why the gate is a webhook, and which Rollout states block a sync
- [Installation](docs/installation.md): chart install, serving certificate, and RBAC
- [Configuration](docs/configuration.md): enforce and warn modes, watched strategies, and exemptions
- [UI extension](docs/ui-extension.md): the CANARY GATE tile, its wiring, and the verdict API
- [Failure modes](docs/failure-modes.md): what happens to a sync when the gate or a lookup fails
- [Development](docs/development.md): make targets, release trigger, and the local kind environment

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.6](https://www.anthropic.com/claude/opus) (High effort).
