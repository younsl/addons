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
| nameOverride | string | `""` | Overrides the chart name used in resource names and the app.kubernetes.io/name label |
| fullnameOverride | string | `""` | Overrides the full generated resource name |
| crds.install | bool | `true` | Whether to install CRDs. Set to false if CRDs are managed externally. |
| crds.keep | bool | `true` | Whether to keep CRDs on chart uninstall. |
| crds.annotations | object | `{}` | Annotations to add to the CRD resources. |
| crds.additionalLabels | object | `{}` | Additional labels to add to the CRD resources. |
| controllers | list | `["node-configuration"]` | Controllers to run: `node-configuration`, `instance-volume-autoscaler`, `persistent-volume-claim-autoscaler`, `unused-volume-scan`. RBAC, the agent, and the storage config follow the enabled ones |
| replicaCount | int | `1` | Number of controller replicas to run. Above 1 requires `leaderElection.enabled`, and the replicas beyond the leader stand by. |
| leaderElection.enabled | bool | `true` | Whether a controller replica acts only while it holds a Lease in the release namespace. One replica keeps it on so that two pods never act at once during a rolling update. |
| leaderElection.leaseDurationSeconds | int | `15` | Seconds a standby waits on a Lease that is not renewed before it takes over. |
| leaderElection.renewDeadlineSeconds | int | `10` | Seconds the leader keeps trying to renew the Lease before it steps down. Must be below `leaseDurationSeconds`. |
| leaderElection.retryPeriodSeconds | int | `2` | Seconds between two attempts to take or renew the Lease. Must be below `renewDeadlineSeconds`. |
| podDisruptionBudget.enabled | bool | `false` | Whether to create a PodDisruptionBudget for the controller pods. Leave it off with one replica, or a node drain waits on it. |
| podDisruptionBudget.minAvailable | int/string | `""` | Controller pods that must stay available during a voluntary disruption, as a count or a percentage. When set it replaces `maxUnavailable`. |
| podDisruptionBudget.maxUnavailable | int/string | `1` | Controller pods that may be unavailable during a voluntary disruption, as a count or a percentage. |
| podDisruptionBudget.unhealthyPodEvictionPolicy | string | `"IfHealthyBudget"` | `IfHealthyBudget` evicts an unhealthy pod only while the budget is met. `AlwaysAllow` always evicts it. Empty leaves it unset. |
| revisionHistoryLimit | int | `5` | Number of old ReplicaSets and DaemonSet revisions to retain for rollback. |
| image.registry | string | `"ghcr.io"` | Container image registry host, prefixed to `repository`. Set empty when `repository` carries the full path. |
| image.repository | string | `"younsl/system-configuration-operator"` | Container image repository path of the controller without registry prefix. The agent has its own image under `agent.image`. |
| image.pullPolicy | string | `"IfNotPresent"` | Image pull policy of the controller pods. |
| image.tag | string | `""` | Image tag. Defaults to `.Chart.AppVersion` if empty. |
| image.digest | string | `""` | Image digest (`sha256:...`). When set, appended to the tag as `tag@digest` and takes precedence. |
| imagePullSecrets | list | `[]` | Image pull secrets of the controller and the agent pods. |
| serviceAccount.create | bool | `true` | Whether to create the controller ServiceAccount. |
| serviceAccount.annotations | object | `{}` | Annotations to add to the controller ServiceAccount, e.g. an IRSA role ARN for the storage controllers. |
| serviceAccount.name | string | `""` | Controller ServiceAccount name. Defaults to the fullname template if empty. |
| serviceAccount.imagePullSecrets | list | `[]` | Image pull secrets attached to the controller ServiceAccount, used by every pod that runs as it. |
| resources.limits.memory | string | `"128Mi"` | Memory limit of the controller. |
| resources.requests.cpu | string | `"10m"` | CPU request of the controller. |
| resources.requests.memory | string | `"64Mi"` | Memory request of the controller. |
| securityContext | object | `{"allowPrivilegeEscalation":false,"capabilities":{"drop":["ALL"]},"readOnlyRootFilesystem":true,"runAsNonRoot":true,"runAsUser":65532}` | Container security context of the controller. |
| priorityClassName | string | `""` | Pod priority class name of the controller. Empty uses the Kubernetes default. |
| dnsPolicy | string | `""` | Pod DNS policy of the controller. Empty uses the Kubernetes default (`ClusterFirst`). |
| dnsConfig | object | `{}` | Pod DNS config of the controller, required when dnsPolicy is `None`. |
| podAnnotations | object | `{}` | Annotations to add to the controller pod. |
| nodeSelector | object | `{}` | Node selector for controller pod scheduling. |
| tolerations | list | `[]` | Tolerations for controller pod scheduling. |
| affinity | object | `{}` | Affinity rules for controller pod scheduling. |
| topologySpreadConstraints | list | `[]` | Topology spread constraints of the controller pods. Spreading the replicas keeps one node or zone loss from taking the leader and every standby at once. |
| extraPodSpec | object | `{}` | Extra Pod spec fields of the controller, e.g. runtimeClassName. Fields the chart already renders are rejected. |
| extraEnv | list | `[]` | Extra environment variables of the controller, e.g. `PROMETHEUS_BEARER_TOKEN` |
| extraEnvFrom | list | `[]` | Extra envFrom sources of the controller |
| logging.level | string | `"info"` | Log level of the controller and the agent pods: trace, debug, info, warn, error. `RUST_LOG` on the pod overrides it. |
| logging.format | string | `"json"` | Log format: json or text |
| agent.image.registry | string | `"ghcr.io"` | Container image registry host of the agent, prefixed to `repository`. Set empty when `repository` carries the full path. |
| agent.image.repository | string | `"younsl/system-configuration-agent"` | Container image repository path of the agent without registry prefix. |
| agent.image.pullPolicy | string | `"IfNotPresent"` | Image pull policy of the agent pods. |
| agent.image.tag | string | `""` | Agent image tag. Defaults to `.Chart.AppVersion` if empty. The agent and the controller are released together, so keep both on the same version. |
| agent.image.digest | string | `""` | Agent image digest (`sha256:...`). When set, appended to the tag as `tag@digest` and takes precedence. |
| agent.serviceAccount.create | bool | `true` | Whether to create the ServiceAccount the agent pods run as. |
| agent.serviceAccount.annotations | object | `{}` | Annotations to add to the agent ServiceAccount. |
| agent.serviceAccount.name | string | `""` | Agent ServiceAccount name. Defaults to the fullname template with an `-agent` suffix if empty. |
| agent.serviceAccount.imagePullSecrets | list | `[]` | Image pull secrets attached to the agent ServiceAccount, used by every pod that runs as it. |
| agent.resources.limits.memory | string | `"64Mi"` | Memory limit of the agent. |
| agent.resources.requests.cpu | string | `"10m"` | CPU request of the agent. |
| agent.resources.requests.memory | string | `"16Mi"` | Memory request of the agent. |
| agent.allowScripts | bool | `false` | Whether rules with a `script` action may run. It makes the agent pod privileged with the host PID namespace and replaces `agent.securityContext`, because a script runs as root in the host root filesystem. Left off, a script rule fails and every other rule still runs. |
| agent.resizePolicy | list | `[{"resourceName":"cpu","restartPolicy":"NotRequired"},{"resourceName":"memory","restartPolicy":"RestartContainer"}]` | In-place resize policy of the agent container. The default resizes CPU without a restart and restarts the container on a memory resize. |
| agent.securityContext | object | `{"allowPrivilegeEscalation":false,"capabilities":{"add":["CHOWN","DAC_OVERRIDE","FOWNER"],"drop":["ALL"]},"privileged":false,"readOnlyRootFilesystem":true,"runAsGroup":0,"runAsNonRoot":false,"runAsUser":0,"seccompProfile":{"type":"RuntimeDefault"}}` | Container security context of the agent, unused when `agent.allowScripts` is on. It writes host files as root, and the three capabilities cover modes and owners of files that belong to other accounts. |
| agent.updateStrategy | object | `{"rollingUpdate":{"maxUnavailable":"10%"},"type":"RollingUpdate"}` | Update strategy of the agent DaemonSet itself, used when the image, these settings, or the set of targeted nodes changes. Rule changes roll out per NodeConfiguration instead. |
| agent.priorityClassName | string | `""` | Pod priority class name of the agent. Empty uses the Kubernetes default. |
| agent.dnsPolicy | string | `""` | Pod DNS policy of the agent. Empty uses the Kubernetes default (`ClusterFirst`). |
| agent.dnsConfig | object | `{}` | Pod DNS config of the agent, required when dnsPolicy is `None`. |
| agent.podAnnotations | object | `{}` | Annotations to add to the agent pods. |
| agent.nodeSelector | object | `{}` | Node selector of the agent pods, on top of the node affinity the controller adds. |
| agent.affinity | object | `{}` | Extra affinity of the agent pods. The controller sets the required node affinity from the targets of the NodeConfiguration resources and replaces one given here. |
| agent.tolerations | list | `[{"operator":"Exists"}]` | Tolerations of the agent pods. The default tolerates every taint so a tainted node is still configured. |
| agent.extraPodSpec | object | `{}` | Extra Pod spec fields of the agent, e.g. runtimeClassName. Fields the chart already renders are rejected. |
| agent.podMonitor.enabled | bool | `false` | Whether the controller creates a Prometheus Operator PodMonitor for the agent pods. It is created with the agent DaemonSet and removed with it, and needs the PodMonitor CRD in the cluster. |
| agent.podMonitor.interval | string | `""` | Scrape interval, e.g. `30s`. Empty uses the default of Prometheus. |
| agent.podMonitor.scrapeTimeout | string | `""` | Scrape timeout, e.g. `10s`. Empty uses the default of Prometheus. |
| agent.podMonitor.additionalLabels | object | `{}` | Labels to add to the PodMonitor, e.g. the `release` label a Prometheus selects monitors by. |
| agent.podMonitor.relabelings | list | `[{"sourceLabels":["__meta_kubernetes_pod_node_name"],"targetLabel":"node"}]` | Relabelings of the scrape target. The default copies the node name onto every series as `node`. |
| agent.podMonitor.metricRelabelings | list | `[]` | Relabelings of the scraped samples. |
| podMonitor.enabled | bool | `false` | Whether to create a Prometheus Operator PodMonitor for the controller pods. Needs the PodMonitor CRD in the cluster. |
| podMonitor.interval | string | `""` | Scrape interval, e.g. `30s`. Empty uses the default of Prometheus. |
| podMonitor.scrapeTimeout | string | `""` | Scrape timeout, e.g. `10s`. Empty uses the default of Prometheus. |
| podMonitor.additionalLabels | object | `{}` | Labels to add to the PodMonitor, e.g. the `release` label a Prometheus selects monitors by. |
| podMonitor.relabelings | list | `[]` | Relabelings of the scrape target. |
| podMonitor.metricRelabelings | list | `[]` | Relabelings of the scraped samples. |
| prometheusRule.enabled | bool | `false` | Create a PrometheusRule. Needs the metrics scraped, see `podMonitor` and `agent.podMonitor`. |
| prometheusRule.namespace | string | `""` | PrometheusRule namespace. Empty uses the release namespace. |
| prometheusRule.additionalLabels | object | `{}` | Extra PrometheusRule labels, e.g. the one Prometheus selects rules by. |
| prometheusRule.annotations | object | `{}` | PrometheusRule annotations. |
| prometheusRule.groups | list | `[]` | Rule groups as written. Empty creates no rule. |
| nodeConfigurations | list | `[]` | NodeConfiguration custom resources to create. One agent pod per node applies all of them, and a change of the rules of one rolls out under its own strategy. |
| instanceVolumeAutoscalers | list | `[]` | InstanceVolumeAutoscalers to render (`name`, `labels`, `annotations`, `spec`). See examples/storage/ |
| persistentVolumeClaimAutoscalers | list | `[]` | PersistentVolumeClaimAutoscalers to render, like the above plus `namespace` |
| storage.region | string | `""` | AWS region. Required by every storage controller |
| storage.reconcileInterval | string | `"5m"` | InstanceVolumeAutoscaler reconcile interval |
| storage.claimReconcileInterval | string | `"1m"` | PersistentVolumeClaimAutoscaler reconcile interval, at least 10s |
| storage.reconcileConcurrency | int | `10` | Max instances reconciled in parallel |
| storage.ssmCommandTimeout | string | `"5m"` | SSM command timeout, at least 30s |
| storage.ssmPollInterval | string | `"1s"` | SSM and volume modification poll interval |
| storage.volumeModifyTimeout | string | `"10m"` | ModifyVolume optimizing-wait timeout |
| storage.dryRun | bool | `false` | Measure and decide only, never modify |
| storage.alertmanager.enabled | bool | `false` | Alert resize outcomes to Alertmanager, requires url |
| storage.alertmanager.url | string | `""` | Alertmanager v2 base URL |
| storage.alertmanager.timeout | string | `"5s"` | Alertmanager POST timeout |
| storage.alertmanager.labels | object | `{}` | Labels added to every alert |
| storage.alertmanager.notifyOn | string | `"success"` | Outcomes to alert: `all`, `success`, or `failure` |
| storage.alertmanager.dashboardUrl | string | `""` | Dashboard link template with {instance_id} and similar, empty disables |
| storage.grafanaAnnotation.enabled | bool | `false` | Annotate resize outcomes in Grafana, requires url and a token |
| storage.grafanaAnnotation.url | string | `"http://grafana.monitoring:3000"` | Grafana base URL |
| storage.grafanaAnnotation.timeout | string | `"5s"` | Grafana POST timeout |
| storage.grafanaAnnotation.tags | list | `["event:ebs-resize"]` | Tags added to every annotation |
| storage.grafanaAnnotation.annotateOn | string | `"all"` | Outcomes to annotate: `all`, `success`, or `failure` |
| storage.grafanaAnnotation.apiToken | string | `""` | Grafana token, stored in a generated Secret. Prefer existingSecret |
| storage.grafanaAnnotation.existingSecret | string | `""` | Existing Secret holding the Grafana token |
| storage.grafanaAnnotation.existingSecretKey | string | `"token"` | Token key in the Secret |
| storage.metrics.url | string | `""` | Prometheus or Mimir base URL. Token auth via `PROMETHEUS_BEARER_TOKEN` in extraEnv |
| storage.metrics.tenantId | string | `""` | Mimir tenant (`X-Scope-OrgID`), empty for Prometheus |
| storage.metrics.labelSelector | object | `{}` | Label matchers added to every query |
| storage.throughputRecommendation | object | `{"applyOnResize":true,"enabled":false,"interval":"30m","lookbackWindow":"7d","metricNodeNameLabel":"node"}` | Node gp3 throughput recommendations as Node annotations |
| storage.throughputRecommendation.enabled | bool | `false` | Enable recommendations, requires metrics.url |
| storage.throughputRecommendation.metricNodeNameLabel | string | `"node"` | Metric label holding the Node name (`node`, or `instance` for a plain node exporter) |
| storage.throughputRecommendation.lookbackWindow | string | `"7d"` | Observation window as a Prometheus duration (7d, 12h) |
| storage.throughputRecommendation.interval | string | `"30m"` | Recommendation interval |
| storage.throughputRecommendation.applyOnResize | bool | `true` | Apply a fresh increase together with a volume growth |
| storage.orphanPvcCleanup | object | `{"alertBefore":"6h","alertEnabled":true,"enabled":false,"excludeNamespaces":["kube-system"],"finalSnapshot":{"enabled":false,"namespace":"velero","snapshotMoveData":false,"storageLocation":"","ttl":"30d","volumeSnapshotLocations":[]},"includeNamespaces":[],"maxDeletionsPerPass":1,"minUnusedAge":"3d","reasons":["no_consumer_pod","statefulset_scaled_down","unbound"],"stateConfigMap":"volume-autoscaler-orphan-pvc"}` | Orphan PVC cleanup: deletes PersistentVolumeClaims the unused volume scan reports, never a PersistentVolume or EBS volume |
| storage.orphanPvcCleanup.enabled | bool | `false` | Enable deletion, requires the `unused-volume-scan` controller |
| storage.orphanPvcCleanup.minUnusedAge | string | `"3d"` | How long a claim stays unused before it is deleted, at least 24h. Units `m`, `h`, `d` |
| storage.orphanPvcCleanup.reasons | list | `["no_consumer_pod","statefulset_scaled_down","unbound"]` | Unused reasons eligible for deletion: `no_consumer_pod`, `statefulset_scaled_down`, `unbound` |
| storage.orphanPvcCleanup.includeNamespaces | list | `[]` | Namespaces in scope, empty means all |
| storage.orphanPvcCleanup.excludeNamespaces | list | `["kube-system"]` | Namespaces never cleaned up |
| storage.orphanPvcCleanup.maxDeletionsPerPass | int | `1` | Max claims deleted per hourly scan, 1 to 100 |
| storage.orphanPvcCleanup.alertEnabled | bool | `true` | Alert upcoming, deleted, and failed deletions to Alertmanager, requires alertmanager.enabled |
| storage.orphanPvcCleanup.alertBefore | string | `"6h"` | Schedule the claim and send the one upcoming alert this long before deletion, at least 1h |
| storage.orphanPvcCleanup.stateConfigMap | string | `"volume-autoscaler-orphan-pvc"` | ConfigMap in the release namespace that holds the unused clock and the deadline of every claim. The controller creates it. The default is the name volume-autoscaler used, so its state carries over |
| storage.orphanPvcCleanup.finalSnapshot | object | `{"enabled":false,"namespace":"velero","snapshotMoveData":false,"storageLocation":"","ttl":"30d","volumeSnapshotLocations":[]}` | Final snapshot: a Velero Backup of each bound claim that must complete before the claim is deleted |
| storage.orphanPvcCleanup.finalSnapshot.enabled | bool | `false` | Take a Velero backup before every deletion, requires Velero with a volume snapshotter |
| storage.orphanPvcCleanup.finalSnapshot.namespace | string | `"velero"` | Namespace Velero watches for Backup objects. The chart creates a Role and RoleBinding in it |
| storage.orphanPvcCleanup.finalSnapshot.ttl | string | `"30d"` | How long Velero keeps the backup and its snapshots, at least 1h. Units `m`, `h`, `d` |
| storage.orphanPvcCleanup.finalSnapshot.storageLocation | string | `""` | BackupStorageLocation name, empty uses the Velero default |
| storage.orphanPvcCleanup.finalSnapshot.volumeSnapshotLocations | list | `[]` | VolumeSnapshotLocation names, empty uses the Velero defaults |
| storage.orphanPvcCleanup.finalSnapshot.snapshotMoveData | bool | `false` | Upload the snapshot data to the backup storage location (CSI snapshot data movement) |
| extraObjects | list | `[]` | Additional Kubernetes resources to create alongside the chart. |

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
