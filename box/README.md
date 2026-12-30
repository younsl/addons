# box

Everything this repository ships. Each component is one directory, grouped by what it ships as.

## Directory structure

```
box/
├── addons/           container images with a Helm chart in charts/
│   ├── charts/       standalone Helm charts with no image of their own
│   └── containers/   standalone container images with no chart of their own
├── cli/              command-line tools for a workstation
└── skills/           Claude Code skills, shipped as a plugin marketplace
```

### addons

Long-running [Kubernetes operators](https://kubernetes.io/docs/concepts/extend-kubernetes/operator/), exporters, and services that run in a cluster. Each one is a static Rust binary on a [scratch](https://hub.docker.com/_/scratch) image, with its own chart under `charts/`. Images go to `ghcr.io/younsl/{name}` and charts to `ghcr.io/younsl/charts/{name}`.

Standalone container images that run inside a pod another chart or controller owns, such as sidecars and CI agents, live in [addons/containers](addons/containers/) with no chart of their own. They are published to `ghcr.io/younsl/{name}` like the others.

Standalone [Helm](https://helm.sh/) charts that only package Kubernetes resources, such as policies, node pools, and mesh config, live in [addons/charts](addons/charts/) with no image of their own. They are published as [OCI artifacts](https://helm.sh/docs/topics/registries/) to `ghcr.io/younsl/charts/{chart}`.

### cli

Command-line and [TUI](https://ratatui.rs/) tools that run on a workstation, not in a cluster. Each ships as a native binary.

### skills

[Claude Code](https://docs.claude.com/en/docs/claude-code) skills in the [Agent Skills](https://agentskills.io) format, shipped as the toil plugin through a plugin marketplace. Nothing is built or released.

## Conventions

- Rust images are cross-compiled with [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild) for `linux/amd64` and `linux/arm64`.
- A release runs when a version value changes on `main`: the Dockerfile `org.opencontainers.image.version` label, `version` in `Chart.yaml`, or `version` in `Cargo.toml`.
- Charts have no `helm repo` index. List versions with [crane](https://github.com/google/go-containerregistry/blob/main/cmd/crane/README.md): `crane ls ghcr.io/younsl/charts/{chart}`.
- A new component goes where its output belongs: an image with a chart in `addons/`, an image only in `addons/containers/`, a chart only in `addons/charts/`, a local tool in `cli/`, a Claude Code skill in `skills/`.
