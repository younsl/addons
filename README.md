# addons

[![Docs](https://img.shields.io/badge/docs-younsl.github.io-black?style=flat-square&logo=readthedocs&logoColor=white)](https://younsl.github.io/addons/)
[![Rust](https://img.shields.io/badge/rust-1.101.0-black?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GitHub license](https://img.shields.io/github/license/younsl/addons?style=flat-square&color=black)](https://github.com/younsl/addons/blob/main/LICENSE)

![A woman in a black turtleneck and deep red lipstick typing at a vintage terminal](./docs/assets/terminal.png)

A monorepo of [Observability](https://opentelemetry.io/docs/concepts/observability-primer/) and [Kubernetes](https://github.com/kubernetes/kubernetes) addons where every addon and container image is built in [Rust](https://github.com/rust-lang/rust) [1.101+](https://github.com/rust-lang/rust/releases/tag/1.101.0). It holds [CLI tools](./box/cli/), [Kubernetes addons](./box/addons/), [Helm charts](./box/addons/charts/), [container images](./box/addons/containers/), [Claude Code skills](./box/skills/) and [docs](https://younsl.github.io/addons/). [Kubernetes operators](https://kubernetes.io/docs/concepts/extend-kubernetes/operator/) are built with [kube.rs](https://github.com/kube-rs/kube).

Everything lives in one repository, like [Google does](https://cacm.acm.org/research/why-google-stores-billions-of-lines-of-code-in-a-single-repository/), so one commit can change code, [Makefiles](https://www.gnu.org/software/make/), [CI workflows](https://github.com/features/actions), and [Helm](https://github.com/helm/helm) charts together. A new tool is just a new folder, which keeps each tool small and focused on one job ([Unix philosophy](https://en.wikipedia.org/wiki/Unix_philosophy)) and lets coding agents see all projects at once.

## License

This repository is licensed under the Apache License 2.0. See the [LICENSE](./LICENSE) file for details.

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.5](https://www.anthropic.com/claude/opus) (High effort).
