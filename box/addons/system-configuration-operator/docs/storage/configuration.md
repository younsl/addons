# Configuration

Every config file key and its default. What is resized, and how, is declared in autoscaler resources instead, see [Resize settings](#resize-settings). Which controllers run is a flag, see [CLI](cli.md).

The chart renders the `storage` value into `/etc/system-configuration-operator/storage.yaml` (override the path with `STORAGE_CONFIG_FILE`). An omitted key takes its default.

```yaml
region: "" # AWS_REGION, then the instance metadata
reconcileInterval: 5m
claimReconcileInterval: 1m # at least 10s
reconcileConcurrency: 10 # instances in parallel
ssmCommandTimeout: 5m # at least 30s
ssmPollInterval: 1s # SSM and volume modification polls
volumeModifyTimeout: 10m # wait for optimizing
dryRun: false # measure and decide only
alertmanager:
  enabled: false # requires url
  url: ""
  timeout: 5s
  labels: {} # added to every alert
  notifyOn: success # all, success, failure
  dashboardUrl: "" # Slack link: {instance_id}, {volume_id}, {device}, {instance_name}
grafanaAnnotation:
  enabled: false # requires url and GRAFANA_API_TOKEN
  url: http://grafana.monitoring:3000
  timeout: 5s
  tags: [event:ebs-resize]
  annotateOn: all # all, success, failure
metrics: # for claims and throughput
  url: "" # Prometheus or Mimir
  tenantId: "" # X-Scope-OrgID
  labelSelector: {} # added to every query, e.g. cluster: prd
throughputRecommendation:
  enabled: false # requires metrics.url
  metricNodeNameLabel: node # "instance" for a plain node exporter scrape
  lookbackWindow: 7d
  interval: 30m
  applyOnResize: true # false is advisory-only
orphanPvcCleanup: # deletes unused claims, never a volume
  enabled: false # requires unused-volume-scan
  minUnusedAge: 7d # at least 24h, the chart sets 3d
  reasons: [no_consumer_pod, statefulset_scaled_down, unbound]
  includeNamespaces: [] # empty is every namespace
  excludeNamespaces: [kube-system] # wins over include
  maxDeletionsPerPass: 1 # 1 to 100 per hourly scan
  alertEnabled: true # requires alertmanager.enabled
  alertBefore: 6h # notice before deletion, at least 1h
  stateConfigMap: volume-autoscaler-orphan-pvc
  finalSnapshot: # Velero backup before each deletion
    enabled: false # requires Velero with a volume snapshotter
    namespace: velero
    ttl: 30d # at least 1h
    storageLocation: "" # empty is the Velero default
    volumeSnapshotLocations: [] # same
    snapshotMoveData: false # upload to the backup storage location
```

Credentials come from the environment, never from this file: `GRAFANA_API_TOKEN` (see [Providing the token](grafana-annotations.md#providing-the-token)), and `PROMETHEUS_BEARER_TOKEN` for a token-protected `metrics.url`, injected from a Secret with `storageController.extraEnv`. The Pod identity (`POD_NAME`, `POD_NAMESPACE`, `POD_UID`) comes from the downward API.

Leader election and logging are the chart values `leaderElection` and `logging`. The retired `leaderElect`, `leaseName`, `logLevel`, `logFormat`, `healthPort`, and `metricsPort` keys are ignored with a warning. Other recommender values are [fixed policy](designs/ebs-throughput-recommendation.md#what-is-no-longer-configurable).

## Durations

Whole numbers with `s`, `m`, `h`, or `d`, combined in descending order such as `1d12h`. `ms`, `us`, and `ns` also parse, fractions do not. `lookbackWindow` is a Prometheus duration (`7d`, `12h`).

## Invalid values

An invalid value is corrected and logged at WARN, and `system-configuration-storage validate` prints it as `warning:`.

| Problem | What happens |
|---------|--------------|
| Unparseable value (`1.5d`, an unknown `notifyOn`) | Takes its default |
| Out of range (`minUnusedAge: 12h`) | Clamped to the nearest valid value |
| A feature missing what it needs (`alertmanager.enabled` without `url`) | The feature is turned off |
| Unknown or retired key | Ignored |
| Unknown `orphanPvcCleanup.reasons` entry | Dropped. An empty result means every reason |
| Malformed YAML, or a wrong type (`dryRun: maybe`) | Startup fails |

The chart's `values.schema.json` still rejects invalid values at install time.

## Resize settings

Set in [InstanceVolumeAutoscaler](instance-volume-autoscaler.md) and [PersistentVolumeClaimAutoscaler](persistent-volume-claim-autoscaler.md) resources. The retired `defaultPolicy`, `policies`, `tagFilters`, and `excludeEKSNodes` keys are ignored with a warning.

## Conclusion

One YAML file holds every setting. A bad value is corrected and logged, so run `validate` or check the log.
