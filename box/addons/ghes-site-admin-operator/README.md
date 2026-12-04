# ghes-site-admin-operator

[![Rust](https://img.shields.io/badge/rust-1.100.1-black?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GitHub Container Registry](https://img.shields.io/badge/ghcr.io-ghes--site--admin--operator-black?style=flat-square&logo=docker&logoColor=white)](https://github.com/younsl/addons/pkgs/container/ghes-site-admin-operator)
[![Helm Chart](https://img.shields.io/badge/ghcr.io-charts%2Fghes--site--admin--operator-black?style=flat-square&logo=helm&logoColor=white)](https://github.com/younsl/addons/pkgs/container/charts%2Fghes-site-admin-operator)
[![GitHub license](https://img.shields.io/github/license/younsl/addons?style=flat-square&color=black)](https://github.com/younsl/addons/blob/main/LICENSE)

[Kubernetes operator](https://kubernetes.io/docs/concepts/extend-kubernetes/operator/) that manages [GitHub Enterprise Server](https://docs.github.com/en/enterprise-server) teams and organization roles from custom resources. A Team resource creates a team and keeps its maintainers and members equal to the spec. An Organization resource sets owner and member roles and grants organization roles such as security manager.

![ghes-site-admin-operator architecture](docs/assets/architecture.svg)

## Features

- Team creation, rename, privacy, notification setting, and parent team
- Authoritative team membership: listed logins are added or re-roled, unlisted ones are removed
- Organization owner and member roles, with demotion limited to owners the resource promoted itself
- Organization role grants (security manager or a custom role) to users and teams
- Users that have no account yet are skipped, not failed, and added on the first pass after their first SSO sign-in
- Startup preflight that checks GHES connectivity and the token before reconciling
- Periodic resync that undoes changes made on GitHub
- Validation in the CRD schema and CEL, no admission webhook
- Static binary on a scratch image for linux/amd64 and linux/arm64

## Quick Start

The chart is distributed as an [OCI artifact](https://helm.sh/docs/topics/registries/) on GitHub Container Registry. The token belongs to an organization owner or site administrator and needs the admin:org scope.

```bash
helm upgrade --install ghes-site-admin-operator oci://ghcr.io/younsl/charts/ghes-site-admin-operator \
  --namespace ghes-site-admin-operator --create-namespace \
  --set ghes.url=https://github.example.com \
  --set ghes.existingSecret=ghes-site-admin-token
```

```yaml
apiVersion: ghes-site-admin-operator.sh/v1alpha1
kind: Team
metadata:
  name: platform
spec:
  organization: acme
  name: Platform
  maintainers: ["alice"]
  members: ["bob", "carol"]
```

More examples are in [examples/](examples).

## Documentation

- [How it works](docs/how-it-works.md): resync, users without an account, conflicts, status reasons
- [Preflight](docs/preflight.md): startup connectivity and token check
- [Team](docs/team.md): team settings, membership, and deletion
- [Organization](docs/organization.md): owners, members, and organization roles such as security manager
- [Configuration](docs/configuration.md): flags and environment variables
- [Metrics](docs/metrics.md): Prometheus metrics and labels
- [Development](docs/development.md): make targets
- [Helm chart values](charts/ghes-site-admin-operator)

## License

This project is licensed under the Apache License 2.0. See the [LICENSE](../../../LICENSE) file for details.

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.5](https://www.anthropic.com/claude/opus) (High effort).
