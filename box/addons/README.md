# Addons

[Kubernetes operators](https://kubernetes.io/docs/concepts/extend-kubernetes/operator/) and addons that each do one job in a cluster. All of them are written in [Rust](https://doc.rust-lang.org/) and ship as container images, except jenkins-inbound-agent, which adds tools to an upstream image.

## These addons are written in Rust

Scratch images of 5 to 15MB, about 10MB idle RSS, no nil pointer panics, and clean SIGTERM shutdown.

## Addon Status

What every addon does and how ready it is. The maintainer assigns both values, and no addon here is a CNCF project or listed in the CNCF Landscape.

**Category** is the [CNCF Landscape](https://landscape.cncf.io/) category and subcategory whose projects do the closest job.

**Maturity** is how ready an addon is for production, named after the [CNCF project maturity levels](https://www.cncf.io/projects/). Every addon README shows it as a badge.

- **Sandbox**: Experimental or new. Breaking changes are expected
- **Incubating**: Past its first releases and stabilizing. A minor version can still break, and the changelog says so
- **Graduated**: Stable and production ready
- **Archived**: End of life and not recommended for use. No further releases, and the source code, container images, and Helm charts can be deleted at any time

| Addon | Category | Maturity | Reason |
| --- | --- | --- | --- |
| [jenkins-inbound-agent](jenkins-inbound-agent) | App Definition and Development / Continuous Integration & Delivery | Graduated | Thin layer of tools on the upstream LTS agent image |
| [aurora-database-insights-exporter](aurora-database-insights-exporter) | Observability and Analysis / Observability | Incubating | Past its first releases, still before 1.0 |
| [aws-health-event-notifier](aws-health-event-notifier) | Observability and Analysis / Observability | Incubating | Past its first releases, still before 1.0 |
| [kagent-gateway](kagent-gateway) | AI Native Infra / Gateway | Incubating | Regular releases, CRD still at v1alpha1 |
| [argocd-canary-gate](argocd-canary-gate) | App Definition and Development / Continuous Integration & Delivery | Sandbox | Early releases, Rollout detection still being refined |
| [hyperbilling-mcp](hyperbilling-mcp) | AI Agent / Agent Tool | Sandbox | Early releases |
| [system-configuration-operator](system-configuration-operator) | Provisioning / Automation & Configuration | Sandbox | New, CRDs at v1alpha1 |
| [ghes-site-admin-operator](ghes-site-admin-operator) | Provisioning / Automation & Configuration | Archived | [End of support](ghes-site-admin-operator/docs/end-of-support.md) on 2027-01-04 (Mon) |
| [imds-bridge](imds-bridge) | Provisioning / Key Management | Archived | Stopgap until [Harbor](https://github.com/goharbor/harbor) natively supports [IRSA](https://docs.aws.amazon.com/eks/latest/userguide/iam-roles-for-service-accounts.html) and [EKS Pod Identity](https://docs.aws.amazon.com/eks/latest/userguide/pod-identities.html) |

## License

Apache License 2.0. See [LICENSE](../../LICENSE).
