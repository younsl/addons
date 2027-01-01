# system-configuration-operator

![Version: 0.1.0](https://img.shields.io/badge/Version-0.1.0-informational?style=flat-square) ![Type: application](https://img.shields.io/badge/Type-application-informational?style=flat-square) ![AppVersion: 0.1.0](https://img.shields.io/badge/AppVersion-0.1.0-informational?style=flat-square)

Keeps the OS configuration of EKS managed node group nodes and the size of EC2 root volumes and PersistentVolumeClaims in line with custom resources

**Homepage:** <https://github.com/younsl/addons>

## Installation

### List available versions

This chart is distributed via OCI registry, so you need to use [crane](https://github.com/google/go-containerregistry/blob/main/cmd/crane/README.md) instead of `helm search repo` to discover available versions:

```console
crane ls ghcr.io/younsl/charts/system-configuration-operator
```

If you need to install crane on macOS, you can easily install it using [Homebrew](https://brew.sh/), the package manager.

```bash
brew install crane
```

### Install the chart

Install the chart with the release name `system-configuration-operator`:

```console
helm install system-configuration-operator oci://ghcr.io/younsl/charts/system-configuration-operator
```

Install with custom values:

```console
helm install system-configuration-operator oci://ghcr.io/younsl/charts/system-configuration-operator -f values.yaml
```

Install a specific version:

```console
helm install system-configuration-operator oci://ghcr.io/younsl/charts/system-configuration-operator --version 0.1.0
```

### Install from local chart

Download system-configuration-operator chart and install from local directory:

```console
helm pull oci://ghcr.io/younsl/charts/system-configuration-operator --untar --version 0.1.0
helm install system-configuration-operator ./system-configuration-operator
```

The `--untar` option downloads and unpacks the chart files into a directory for easy viewing and editing.

## Upgrade

```console
helm upgrade system-configuration-operator oci://ghcr.io/younsl/charts/system-configuration-operator
```

## Uninstall

```console
helm uninstall system-configuration-operator
```

## Configuration

The following table lists the configurable parameters and their default values.

## Values

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| nameOverride | string | `""` | Chart name override |
| fullnameOverride | string | `""` | Full name override |
| crds.install | bool | `true` | Install the CRDs |
| crds.keep | bool | `true` | Keep the CRDs on uninstall |
| crds.annotations | object | `{}` | Annotations |
| crds.additionalLabels | object | `{}` | Labels |
| controllers | list | `["node-configuration","instance-volume-autoscaler","persistent-volume-claim-autoscaler","unused-volume-scan"]` | Controllers to run, all by default |
| leaderElection.enabled | bool | `true` | Act only while holding a Lease |
| leaderElection.leaseDurationSeconds | int | `15` | Seconds until an expired Lease is taken over |
| leaderElection.renewDeadlineSeconds | int | `10` | Seconds to retry a renewal, below the duration |
| leaderElection.retryPeriodSeconds | int | `2` | Seconds between attempts, below the deadline |
| revisionHistoryLimit | int | `5` | Old revisions to keep |
| imagePullSecrets | list | `[]` | Pull secrets of every pod |
| logging.level | string | `"info"` | `trace`, `debug`, `info`, `warn`, or `error` |
| logging.format | string | `"json"` | `json` or `text` |
| podMonitor.enabled | bool | `false` | Create one per controller Deployment |
| podMonitor.interval | string | `""` | Scrape interval |
| podMonitor.scrapeTimeout | string | `""` | Scrape timeout |
| podMonitor.additionalLabels | object | `{}` | Labels |
| podMonitor.relabelings | list | `[]` | Target relabelings |
| podMonitor.metricRelabelings | list | `[]` | Sample relabelings |
| prometheusRule.enabled | bool | `false` | Create a PrometheusRule |
| prometheusRule.namespace | string | `""` | Defaults to the release namespace |
| prometheusRule.additionalLabels | object | `{}` | Labels |
| prometheusRule.annotations | object | `{}` | Annotations |
| prometheusRule.groups | list | `[]` | Rule groups |
| extraObjects | list | `[]` | Extra Kubernetes resources |
| replicaCount | int | `1` | Replicas, above 1 requires leader election |
| podDisruptionBudget.enabled | bool | `false` | Create a PodDisruptionBudget, for 2 or more replicas |
| podDisruptionBudget.minAvailable | int/string | `""` | Count or percentage, replaces `maxUnavailable` |
| podDisruptionBudget.maxUnavailable | int/string | `1` | Count or percentage |
| podDisruptionBudget.unhealthyPodEvictionPolicy | string | `"IfHealthyBudget"` | `IfHealthyBudget` or `AlwaysAllow` |
| image.registry | string | `"ghcr.io"` | Registry host |
| image.repository | string | `"younsl/system-configuration-operator"` | Image repository |
| image.pullPolicy | string | `"IfNotPresent"` | Pull policy |
| image.tag | string | `""` | Defaults to `appVersion` |
| image.digest | string | `""` | Digest, wins over the tag |
| serviceAccount.create | bool | `true` | Create it |
| serviceAccount.annotations | object | `{}` | Annotations |
| serviceAccount.name | string | `""` | Defaults to the fullname |
| serviceAccount.imagePullSecrets | list | `[]` | Pull secrets |
| resources.limits.memory | string | `"128Mi"` | Memory limit |
| resources.requests.cpu | string | `"10m"` | CPU request |
| resources.requests.memory | string | `"64Mi"` | Memory request |
| securityContext | object | `{"allowPrivilegeEscalation":false,"capabilities":{"drop":["ALL"]},"readOnlyRootFilesystem":true,"runAsNonRoot":true,"runAsUser":65532}` | Security context |
| priorityClassName | string | `""` | Priority class |
| dnsPolicy | string | `""` | DNS policy |
| dnsConfig | object | `{}` | DNS config |
| podAnnotations | object | `{}` | Pod annotations |
| nodeSelector | object | `{}` | Node selector |
| tolerations | list | `[]` | Tolerations |
| affinity | object | `{}` | Affinity |
| topologySpreadConstraints | list | `[]` | Topology spread constraints |
| extraPodSpec | object | `{}` | Extra Pod spec fields |
| extraEnv | list | `[]` | Extra environment variables |
| extraEnvFrom | list | `[]` | Extra envFrom sources |
| agent.image.registry | string | `"ghcr.io"` | Registry host |
| agent.image.repository | string | `"younsl/system-configuration-agent"` | Image repository |
| agent.image.pullPolicy | string | `"IfNotPresent"` | Pull policy |
| agent.image.tag | string | `""` | Defaults to `appVersion` |
| agent.image.digest | string | `""` | Digest, wins over the tag |
| agent.serviceAccount.create | bool | `true` | Create it |
| agent.serviceAccount.annotations | object | `{}` | Annotations |
| agent.serviceAccount.name | string | `""` | Defaults to `<fullname>-agent` |
| agent.serviceAccount.imagePullSecrets | list | `[]` | Pull secrets |
| agent.resources.limits.memory | string | `"64Mi"` | Memory limit |
| agent.resources.requests.cpu | string | `"10m"` | CPU request |
| agent.resources.requests.memory | string | `"16Mi"` | Memory request |
| agent.allowScripts | bool | `false` | Allow `script` rules, makes the agent privileged |
| agent.resizePolicy | list | `[{"resourceName":"cpu","restartPolicy":"NotRequired"},{"resourceName":"memory","restartPolicy":"RestartContainer"}]` | In-place resize policy |
| agent.securityContext | object | `{"allowPrivilegeEscalation":false,"capabilities":{"add":["CHOWN","DAC_OVERRIDE","FOWNER"],"drop":["ALL"]},"privileged":false,"readOnlyRootFilesystem":true,"runAsGroup":0,"runAsNonRoot":false,"runAsUser":0,"seccompProfile":{"type":"RuntimeDefault"}}` | Security context, unused with `allowScripts` |
| agent.updateStrategy | object | `{"rollingUpdate":{"maxUnavailable":"10%"},"type":"RollingUpdate"}` | DaemonSet update strategy |
| agent.priorityClassName | string | `""` | Priority class |
| agent.dnsPolicy | string | `""` | DNS policy |
| agent.dnsConfig | object | `{}` | DNS config |
| agent.podAnnotations | object | `{}` | Pod annotations |
| agent.nodeSelector | object | `{}` | Node selector |
| agent.affinity | object | `{}` | Affinity, except the node affinity |
| agent.tolerations | list | `[{"operator":"Exists"}]` | Tolerations |
| agent.extraPodSpec | object | `{}` | Extra Pod spec fields |
| agent.podMonitor.enabled | bool | `false` | Create one with the DaemonSet |
| agent.podMonitor.interval | string | `""` | Scrape interval |
| agent.podMonitor.scrapeTimeout | string | `""` | Scrape timeout |
| agent.podMonitor.additionalLabels | object | `{}` | Labels |
| agent.podMonitor.relabelings | list | `[{"sourceLabels":["__meta_kubernetes_pod_node_name"],"targetLabel":"node"}]` | Target relabelings |
| agent.podMonitor.metricRelabelings | list | `[]` | Sample relabelings |
| nodeConfigurations | list | `[]` | NodeConfigurations to create |
| storageController.image.registry | string | `"ghcr.io"` | Registry host |
| storageController.image.repository | string | `"younsl/system-configuration-storage"` | Image repository |
| storageController.image.pullPolicy | string | `"IfNotPresent"` | Pull policy |
| storageController.image.tag | string | `""` | Defaults to `appVersion` |
| storageController.image.digest | string | `""` | Digest, wins over the tag |
| storageController.replicaCount | int | `1` | Replicas, above 1 requires leader election |
| storageController.podDisruptionBudget.enabled | bool | `false` | Create a PodDisruptionBudget, for 2 or more replicas |
| storageController.podDisruptionBudget.minAvailable | int/string | `""` | Count or percentage, replaces `maxUnavailable` |
| storageController.podDisruptionBudget.maxUnavailable | int/string | `1` | Count or percentage |
| storageController.podDisruptionBudget.unhealthyPodEvictionPolicy | string | `"IfHealthyBudget"` | `IfHealthyBudget` or `AlwaysAllow` |
| storageController.serviceAccount.create | bool | `true` | Create it |
| storageController.serviceAccount.annotations | object | `{}` | Annotations, e.g. an IRSA role ARN |
| storageController.serviceAccount.name | string | `""` | Defaults to `<fullname>-storage` |
| storageController.serviceAccount.imagePullSecrets | list | `[]` | Pull secrets |
| storageController.resources.limits.memory | string | `"128Mi"` | Memory limit |
| storageController.resources.requests.cpu | string | `"25m"` | CPU request |
| storageController.resources.requests.memory | string | `"64Mi"` | Memory request |
| storageController.securityContext | object | `{"allowPrivilegeEscalation":false,"capabilities":{"drop":["ALL"]},"readOnlyRootFilesystem":true,"runAsNonRoot":true,"runAsUser":65532}` | Security context |
| storageController.priorityClassName | string | `""` | Priority class |
| storageController.dnsPolicy | string | `""` | DNS policy |
| storageController.dnsConfig | object | `{}` | DNS config |
| storageController.podAnnotations | object | `{}` | Pod annotations |
| storageController.nodeSelector | object | `{}` | Node selector |
| storageController.tolerations | list | `[]` | Tolerations |
| storageController.affinity | object | `{}` | Affinity |
| storageController.topologySpreadConstraints | list | `[]` | Topology spread constraints |
| storageController.extraPodSpec | object | `{}` | Extra Pod spec fields |
| storageController.extraEnv | list | `[]` | Extra environment variables, e.g. `PROMETHEUS_BEARER_TOKEN` |
| storageController.extraEnvFrom | list | `[]` | Extra envFrom sources |
| storage.region | string | `""` | AWS region, defaults to `AWS_REGION` of the pod, then the instance metadata |
| storage.reconcileInterval | string | `"5m"` | InstanceVolumeAutoscaler interval |
| storage.claimReconcileInterval | string | `"1m"` | PersistentVolumeClaimAutoscaler interval, at least 10s |
| storage.reconcileConcurrency | int | `10` | Instances reconciled in parallel |
| storage.ssmCommandTimeout | string | `"5m"` | SSM command timeout, at least 30s |
| storage.ssmPollInterval | string | `"1s"` | SSM and volume poll interval |
| storage.volumeModifyTimeout | string | `"10m"` | ModifyVolume wait timeout |
| storage.dryRun | bool | `false` | Decide only, never modify |
| storage.alertmanager.enabled | bool | `false` | Alert resize outcomes |
| storage.alertmanager.url | string | `""` | Alertmanager v2 base URL |
| storage.alertmanager.timeout | string | `"5s"` | POST timeout |
| storage.alertmanager.labels | object | `{}` | Labels of every alert |
| storage.alertmanager.notifyOn | string | `"success"` | `all`, `success`, or `failure` |
| storage.alertmanager.dashboardUrl | string | `""` | Dashboard link template |
| storage.grafanaAnnotation.enabled | bool | `false` | Annotate resize outcomes, requires a token |
| storage.grafanaAnnotation.url | string | `"http://grafana.monitoring:3000"` | Grafana base URL |
| storage.grafanaAnnotation.timeout | string | `"5s"` | POST timeout |
| storage.grafanaAnnotation.tags | list | `["event:ebs-resize"]` | Tags of every annotation |
| storage.grafanaAnnotation.annotateOn | string | `"all"` | `all`, `success`, or `failure` |
| storage.grafanaAnnotation.apiToken | string | `""` | Token, prefer `existingSecret` |
| storage.grafanaAnnotation.existingSecret | string | `""` | Secret with the token |
| storage.grafanaAnnotation.existingSecretKey | string | `"token"` | Key in the Secret |
| storage.metrics.url | string | `""` | Prometheus or Mimir base URL, needed to resize claims |
| storage.metrics.tenantId | string | `""` | Mimir tenant (`X-Scope-OrgID`) |
| storage.metrics.labelSelector | object | `{}` | Label matchers of every query |
| storage.throughputRecommendation.enabled | bool | `false` | Recommend gp3 throughput, requires `metrics.url` |
| storage.throughputRecommendation.metricNodeNameLabel | string | `"node"` | Metric label with the Node name |
| storage.throughputRecommendation.lookbackWindow | string | `"7d"` | Observation window |
| storage.throughputRecommendation.interval | string | `"30m"` | Recommendation interval |
| storage.throughputRecommendation.applyOnResize | bool | `true` | Apply an increase with a volume growth |
| storage.orphanPvcCleanup.enabled | bool | `false` | Delete unused claims, requires `unused-volume-scan` |
| storage.orphanPvcCleanup.minUnusedAge | string | `"3d"` | Unused time before deletion, at least 24h |
| storage.orphanPvcCleanup.reasons | list | `["no_consumer_pod","statefulset_scaled_down","unbound"]` | Unused reasons eligible for deletion |
| storage.orphanPvcCleanup.includeNamespaces | list | `[]` | Namespaces in scope, empty means all |
| storage.orphanPvcCleanup.excludeNamespaces | list | `["kube-system"]` | Namespaces never cleaned up |
| storage.orphanPvcCleanup.maxDeletionsPerPass | int | `1` | Deletions per hourly scan, 1 to 100 |
| storage.orphanPvcCleanup.alertEnabled | bool | `true` | Alert deletions, requires `alertmanager.enabled` |
| storage.orphanPvcCleanup.alertBefore | string | `"6h"` | Lead time of the alert, at least 1h |
| storage.orphanPvcCleanup.stateConfigMap | string | `"volume-autoscaler-orphan-pvc"` | ConfigMap of the cleanup state |
| storage.orphanPvcCleanup.finalSnapshot.enabled | bool | `false` | Velero backup before every deletion |
| storage.orphanPvcCleanup.finalSnapshot.namespace | string | `"velero"` | Velero namespace |
| storage.orphanPvcCleanup.finalSnapshot.ttl | string | `"30d"` | Backup retention, at least 1h |
| storage.orphanPvcCleanup.finalSnapshot.storageLocation | string | `""` | BackupStorageLocation |
| storage.orphanPvcCleanup.finalSnapshot.volumeSnapshotLocations | list | `[]` | VolumeSnapshotLocations |
| storage.orphanPvcCleanup.finalSnapshot.snapshotMoveData | bool | `false` | Move snapshot data |
| instanceVolumeAutoscalers | list | `[]` | InstanceVolumeAutoscalers to create |
| persistentVolumeClaimAutoscalers | list | `[]` | PersistentVolumeClaimAutoscalers to create |

## Source Code

* <https://github.com/younsl/addons/tree/main/box/addons/system-configuration-operator>

## Maintainers

| Name | Email | URL |
| ---- | ------ | --- |
| younsl | <cysl@kakao.com> | <https://github.com/younsl> |

## License

This chart is licensed under the Apache License 2.0. See the [LICENSE](https://github.com/younsl/addons/blob/main/LICENSE) file for details.

## Contributing

This repository does not accept external contributions. Pull requests and issues are disabled.

----------------------------------------------
Autogenerated from chart metadata using [helm-docs v1.16.1](https://github.com/norwoodj/helm-docs/releases/v1.16.1)
