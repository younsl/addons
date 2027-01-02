# Kubernetes

[Kubernetes](https://github.com/kubernetes/kubernetes) operators, addons, and container images built in [Rust](https://github.com/rust-lang/rust).

## These addons are written in Rust

Scratch images of 5 to 15MB, about 10MB idle RSS, no nil pointer panics, and clean SIGTERM shutdown.

## Maturity

Every addon README carries a maturity badge. The level names follow the [CNCF project maturity levels](https://www.cncf.io/projects/), but the maintainer assigns them and no addon here is a CNCF project.

- **Sandbox**: Experimental or new. Breaking changes are expected
- **Incubating**: Past its first releases and stabilizing. A minor version can still break, and the changelog says so
- **Graduated**: Stable and production ready
- **Archived**: End of life. No further releases, and the artifacts can be removed

> [!WARNING]
> **Using an Archived addon is not recommended.** Its source code, container images, and Helm charts can be deleted at any time.

<details>
<summary>Maturity of every addon</summary>

| Addon | Maturity | Reason |
| --- | --- | --- |
| [jenkins-inbound-agent](jenkins-inbound-agent) | Graduated | Thin layer of tools on the upstream LTS agent image |
| [aurora-database-insights-exporter](aurora-database-insights-exporter) | Incubating | Past its first releases, still before 1.0 |
| [aws-health-event-notifier](aws-health-event-notifier) | Incubating | Past its first releases, still before 1.0 |
| [kagent-gateway](kagent-gateway) | Incubating | Regular releases, CRD still at v1alpha1 |
| [argocd-canary-gate](argocd-canary-gate) | Sandbox | Early releases, Rollout detection still being refined |
| [hyperbilling-mcp](hyperbilling-mcp) | Sandbox | Early releases |
| [imds-bridge](imds-bridge) | Sandbox | Temporary workaround until [Harbor](https://github.com/goharbor/harbor) supports [EKS Pod Identity](https://docs.aws.amazon.com/eks/latest/userguide/pod-identities.html) |
| [system-configuration-operator](system-configuration-operator) | Sandbox | New, CRDs at v1alpha1 |
| [ghes-site-admin-operator](ghes-site-admin-operator) | Archived | [End of support](ghes-site-admin-operator/docs/end-of-support.md) on 2027-01-04 (Mon) |

</details>

## License

Apache License 2.0. See [LICENSE](../../LICENSE).

## AI Disclosure

Developed with [Claude Opus 5.6](https://www.anthropic.com/claude/opus).
