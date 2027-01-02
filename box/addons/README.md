# Addons

[Kubernetes operators](https://kubernetes.io/docs/concepts/extend-kubernetes/operator/) and addons that each do one job.

## These addons are written in Rust

[Rust](https://doc.rust-lang.org/) keeps images at 5 to 15MB and idle memory near 10MB.

## Addon Status

- **Category**: Closest match in the [CNCF Landscape](https://landscape.cncf.io/)
- **Maturity**: Assigned by the maintainer, not by the CNCF
  - **Sandbox**: New, breaking changes are expected
  - **Incubating**: Minor versions can still break
  - **Graduated**: Production ready
  - **Archived**: Not recommended. No more releases, and can be deleted at any time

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

[Apache License 2.0](../../LICENSE)
