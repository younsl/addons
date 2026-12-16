# ghes-site-admin-operator

![Version: 0.3.0](https://img.shields.io/badge/Version-0.3.0-informational?style=flat-square) ![Type: application](https://img.shields.io/badge/Type-application-informational?style=flat-square) ![AppVersion: 0.3.0](https://img.shields.io/badge/AppVersion-0.3.0-informational?style=flat-square)

Manages GitHub Enterprise Server teams, organization roles, GitLab push mirrors, and actions synced from GitHub.com from Kubernetes custom resources

**Homepage:** <https://github.com/younsl/addons>

## Installation

### List available versions

This chart is distributed via OCI registry, so you need to use [crane](https://github.com/google/go-containerregistry/blob/main/cmd/crane/README.md) instead of `helm search repo` to discover available versions:

```console
crane ls ghcr.io/younsl/charts/ghes-site-admin-operator
```

If you need to install crane on macOS, you can easily install it using [Homebrew](https://brew.sh/), the package manager.

```bash
brew install crane
```

### Install the chart

Install the chart with the release name `ghes-site-admin-operator` into the `github-system` namespace:

```console
helm install ghes-site-admin-operator oci://ghcr.io/younsl/charts/ghes-site-admin-operator --namespace github-system --create-namespace
```

Install with custom values:

```console
helm install ghes-site-admin-operator oci://ghcr.io/younsl/charts/ghes-site-admin-operator --namespace github-system --create-namespace -f values.yaml
```

Install a specific version:

```console
helm install ghes-site-admin-operator oci://ghcr.io/younsl/charts/ghes-site-admin-operator --namespace github-system --create-namespace --version 0.3.0
```

### Install from local chart

Download ghes-site-admin-operator chart and install from local directory:

```console
helm pull oci://ghcr.io/younsl/charts/ghes-site-admin-operator --untar --version 0.3.0
helm install ghes-site-admin-operator ./ghes-site-admin-operator --namespace github-system --create-namespace
```

The `--untar` option downloads and unpacks the chart files into a directory for easy viewing and editing.

## Upgrade

```console
helm upgrade ghes-site-admin-operator oci://ghcr.io/younsl/charts/ghes-site-admin-operator --namespace github-system
```

## Uninstall

```console
helm uninstall ghes-site-admin-operator --namespace github-system
```

## Configuration

The following table lists the configurable parameters and their default values.

## Values

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| nameOverride | string | `""` | Overrides the chart name |
| fullnameOverride | string | `""` | Overrides the full resource name |
| crds.install | bool | `true` | Install the Team, Organization, PushMirror, and ActionsSync CRDs |
| crds.keep | bool | `true` | Keep the CRDs on uninstall |
| crds.annotations | object | `{}` | CRD annotations |
| crds.additionalLabels | object | `{}` | Extra CRD labels |
| revisionHistoryLimit | int | `5` | Old ReplicaSets to retain |
| image.registry | string | `"ghcr.io"` | Image registry. Empty when `repository` is a full path |
| image.repository | string | `"younsl/ghes-site-admin-operator"` | Image repository |
| image.pullPolicy | string | `"IfNotPresent"` | Image pull policy |
| image.tag | string | `""` | Image tag. Defaults to `.Chart.AppVersion` |
| image.digest | string | `""` | Image digest (`sha256:...`). Overrides the tag |
| imagePullSecrets | list | `[]` | Pod image pull secrets |
| serviceAccount.create | bool | `true` | Create a ServiceAccount |
| serviceAccount.annotations | object | `{}` | ServiceAccount annotations |
| serviceAccount.name | string | `""` | ServiceAccount name. Defaults to the fullname |
| serviceAccount.imagePullSecrets | list | `[]` | ServiceAccount image pull secrets |
| ghes.url | string | `""` | GHES base URL, such as `https://github.example.com`. Required |
| ghes.token | string | `""` | Org owner or site admin token with `admin:org`. Prefer existingSecret |
| ghes.existingSecret | string | `""` | Existing Secret holding the token. Overrides token |
| ghes.existingSecretKey | string | `"token"` | Token key in the Secret |
| ghes.secretAnnotations | object | `{}` | Annotations on the generated token Secret |
| ghes.caBundle.configMapName | string | `""` | ConfigMap with an extra PEM CA bundle for GHES |
| ghes.caBundle.key | string | `"ca.crt"` | PEM bundle key in the ConfigMap |
| ghes.mirror.existingSecret | string | `""` | Existing Secret with the token GitLab pushes to GHES with (`repo` and `workflow` scopes). Required with gitlab.url |
| ghes.mirror.existingSecretKey | string | `"token"` | Mirror token key in the Secret |
| gitlab.url | string | `""` | GitLab base URL, such as `https://gitlab.example.com`. Empty leaves PushMirror resources NotConfigured |
| gitlab.existingSecret | string | `""` | Existing Secret with a GitLab token (`api` scope, Maintainer on mirrored projects). Required with url |
| gitlab.existingSecretKey | string | `"token"` | GitLab token key in the Secret |
| gitlab.caBundle.configMapName | string | `""` | ConfigMap with an extra PEM CA bundle for GitLab |
| gitlab.caBundle.key | string | `"ca.crt"` | PEM bundle key in the ConfigMap |
| actionsSync.sourceUrl | string | `"https://github.com"` | Web root of the Git server ActionsSync copies from |
| actionsSync.existingSecret | string | `""` | Existing Secret with a source token, to read private repositories or avoid anonymous limits. Empty reads anonymously |
| actionsSync.existingSecretKey | string | `"token"` | Source token key in the Secret |
| operator.resyncIntervalSeconds | int | `300` | Team and Organization resync interval in seconds. At least 30. PushMirror and ActionsSync set spec.resyncIntervalSeconds |
| operator.waitingResyncIntervalSeconds | int | `60` | Resync interval in seconds while users await their first SSO sign-in. At least 10 |
| operator.requestTimeoutSeconds | int | `30` | GitHub API request timeout in seconds |
| logging.level | string | `"info"` | Log level. `RUST_LOG` overrides it |
| logging.format | string | `"json"` | Log format: json or text |
| resources.limits.memory | string | `"64Mi"` | Memory limit |
| resources.requests.cpu | string | `"10m"` | CPU request |
| resources.requests.memory | string | `"32Mi"` | Memory request |
| resizePolicy | list | `[{"resourceName":"cpu","restartPolicy":"NotRequired"},{"resourceName":"memory","restartPolicy":"RestartContainer"}]` | In-place resize policies |
| securityContext | object | `{"allowPrivilegeEscalation":false,"capabilities":{"drop":["ALL"]},"readOnlyRootFilesystem":true,"runAsGroup":65532,"runAsNonRoot":true,"runAsUser":65532,"seccompProfile":{"type":"RuntimeDefault"}}` | Container security context |
| podAnnotations | object | `{}` | Pod annotations |
| podLabels | object | `{}` | Pod labels |
| service.port | int | `8080` | Service port for `/metrics` |
| serviceMonitor.enabled | bool | `false` | Create a ServiceMonitor. Requires the monitoring.coreos.com/v1 CRD |
| serviceMonitor.interval | string | `"30s"` | Scrape interval |
| serviceMonitor.scrapeTimeout | string | `""` | Scrape timeout. Empty uses the Prometheus default |
| serviceMonitor.additionalLabels | object | `{}` | Extra ServiceMonitor labels |
| priorityClassName | string | `""` | Pod priority class name |
| dnsPolicy | string | `""` | Pod DNS policy: `ClusterFirst`, `ClusterFirstWithHostNet`, `Default`, or `None` |
| dnsConfig | object | `{}` | Pod DNS config. Required when dnsPolicy is `None` |
| nodeSelector | object | `{}` | Node selector |
| tolerations | list | `[]` | Tolerations |
| affinity | object | `{}` | Affinity rules |
| extraObjects | list | `[]` | Extra manifests, such as Team, Organization, ActionsSync, or ExternalSecret resources |

## Source Code

* <https://github.com/younsl/addons/tree/main/box/addons/ghes-site-admin-operator>

## Maintainers

| Name | Email | Url |
| ---- | ------ | --- |
| younsl | <cysl@kakao.com> | <https://github.com/younsl> |

## License

This chart is licensed under the Apache License 2.0. See the [LICENSE](https://github.com/younsl/addons/blob/main/LICENSE) file for details.

## Contributing

This repository does not accept external contributions. Pull requests and issues are disabled.

----------------------------------------------
Autogenerated from chart metadata using [helm-docs v1.14.2](https://github.com/norwoodj/helm-docs/releases/v1.14.2)
