# ghes-site-admin-operator

[![Maturity](https://img.shields.io/badge/maturity-archived-black?style=flat-square&logo=semver&logoColor=white)](../README.md#maturity)
[![Rust](https://img.shields.io/badge/rust-1.101.0-black?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GitHub Container Registry](https://img.shields.io/badge/ghcr.io-ghes--site--admin--operator-black?style=flat-square&logo=docker&logoColor=white)](https://github.com/younsl/addons/pkgs/container/ghes-site-admin-operator)
[![Helm Chart](https://img.shields.io/badge/ghcr.io-charts%2Fghes--site--admin--operator-black?style=flat-square&logo=helm&logoColor=white)](https://github.com/younsl/addons/pkgs/container/charts%2Fghes-site-admin-operator)
[![GitHub license](https://img.shields.io/github/license/younsl/addons?style=flat-square&color=black)](https://github.com/younsl/addons/blob/main/LICENSE)

## End of Support

> [!CAUTION]
> **This project will be deleted on January 4, 2027 at 16:00 KST, including its source code and all of its ghcr.io artifacts.** See [End of support](docs/end-of-support.md) for what is deleted and how to prepare.

## Overview

[Kubernetes operator](https://kubernetes.io/docs/concepts/extend-kubernetes/operator/) that manages [GitHub Enterprise Server](https://docs.github.com/en/enterprise-server) teams, organization roles, GitLab push mirrors, and actions synced from GitHub.com from custom resources. A Team resource creates a team and keeps its maintainers and members equal to the spec. An Organization resource sets owner and member roles and grants organization roles such as security manager. A PushMirror resource migrates a GitLab group with its subgroups, or every group, into a GHES organization with one repository of the same name per project. An ActionsSync resource copies action repositories from GitHub.com into GHES with every branch and tag, the way the actions-sync tool does.

![ghes-site-admin-operator architecture](docs/assets/architecture.svg)

![GHES enterprise, organization, and repository layers each resource owns](docs/assets/resource-model.svg)

## Features

- Team creation, rename, privacy, notification setting, and parent team
- Authoritative team membership: listed logins are added or re-roled, unlisted ones are removed
- Organization owner and member roles, with demotion limited to owners the resource promoted itself
- Organization role grants (security manager or a custom role) to users and teams
- GitLab migration through [push mirrors](https://docs.gitlab.com/user/project/repository/mirror/push/): a GHES repository and a push mirror for every project of one group and its subgroups, or of every group, with the repository named after the project path
- Action repositories copied from GitHub.com with every branch and tag, creating the organization and repository when missing, over Git protocol v2 with the pack streamed straight into GHES
- Users that have no account yet are skipped, not failed, and added on the first pass after their first SSO sign-in
- Startup preflight in order, GitLab reachability and token scopes first, then GHES, before any controller starts
- Periodic resync that undoes changes made on GitHub
- Validation in the CRD schema and CEL, no admission webhook
- Static binary on a scratch image for linux/amd64 and linux/arm64

## Quick Start

The chart is distributed as an [OCI artifact](https://helm.sh/docs/topics/registries/) on GitHub Container Registry. The token belongs to an organization owner or site administrator and needs the admin:org scope.

```bash
helm upgrade --install ghes-site-admin-operator oci://ghcr.io/younsl/charts/ghes-site-admin-operator \
  --namespace github-system --create-namespace \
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

- [End of support](docs/end-of-support.md): deletion date, what is deleted, and how to prepare
- [How it works](docs/how-it-works.md): resync, users without an account, conflicts, status reasons
- [Preflight](docs/preflight.md): GitLab then GHES reachability and permission checks at startup
- [Team](docs/team.md): team settings, membership, and deletion
- [Organization](docs/organization.md): owners, members, and organization roles such as security manager
- [PushMirror](docs/push-mirror.md): GitLab group to GHES organization migration through push mirrors
- [ActionsSync](docs/actions-sync.md): action repositories copied from GitHub.com into GHES
- [Console](docs/console.md): web console of sync status, team hierarchy, and manual sync
- [Configuration](docs/configuration.md): flags and environment variables
- [Metrics](docs/metrics.md): Prometheus metrics and labels
- [Development](docs/development.md): make targets
- [Helm chart values](charts/ghes-site-admin-operator)

## License

This project is licensed under the Apache License 2.0. See the [LICENSE](../../../LICENSE) file for details.

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.6](https://www.anthropic.com/claude/opus) (High effort).
