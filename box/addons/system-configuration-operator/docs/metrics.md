# Metrics

The controller and every agent serve Prometheus metrics at `/metrics` on port 8080 (`http`), next to `/healthz` and `/readyz`. Each role registers the build and reconcile metrics and its own: the controller exposes no `node_configuration_agent_*` series, and the agent no `node_configuration_controller_*` one. The storage controllers add the `volume_autoscaler_*` metrics to the controller, see [Storage metrics](storage/metrics.md).

## Overview

| Metric | Type | Labels | Role | Description |
| --- | --- | --- | --- | --- |
| `node_configuration_build_info` | info | `version`, `revision`, `rust_version` | both | Build information |
| `node_configuration_reconcile_total` | counter | `result` | both | Reconciles in the controller, runs in the agent |
| `node_configuration_controller_leader` | gauge | none | controller | 1 while this replica acts |
| `node_configuration_agent_rule_outcomes_total` | counter | `configuration`, `kind`, `outcome` | agent | Rule outcomes on this node |
| `node_configuration_agent_last_run_timestamp_seconds` | gauge | `configuration` | agent | Unix time of the last run |
| `node_configuration_agent_last_run_failed_rules` | gauge | `configuration` | agent | Rules that failed in the last run, ignored failures aside |

No metric carries a node label. An agent reports about the node it runs on, so the node comes from the scrape target, see [Scraping](#scraping).

## Reference

### node_configuration_build_info

Always 1. The labels identify the build that runs in the pod.

| Label | Value |
| --- | --- |
| `version` | Image version, such as `0.1.0` |
| `revision` | Git commit the image was built from |
| `rust_version` | Rust toolchain of the build |

Use it to see which version each pod runs during an upgrade: `count by (version) (node_configuration_build_info)`.

### node_configuration_reconcile_total

Counts finished passes by `result`, which is `success` or `error`.

| Role | One count is | `error` means |
| --- | --- | --- |
| Controller | One reconcile of one NodeConfiguration | A Kubernetes API request failed. The pass is retried after 30 seconds |
| Agent | One run of one binding | The run was aborted or the status could not be written. The run is retried after 60 seconds |

A rule that fails is not an `error` here. The run itself finished, and the failure is counted in `node_configuration_agent_rule_outcomes_total` and `node_configuration_agent_last_run_failed_rules`.

An agent counts a run only when it applies the rules: when the spec of a binding changes and then every `intervalSeconds`. With one binding and the default interval of 300 seconds that is 12 runs per hour.

### node_configuration_controller_leader

1 on the controller replica that acts, 0 on a standby. Each controller Deployment has a leader of its own, the one of the [storage controllers](storage/overview.md) included. Without leader election the single replica always reports 1. An agent always reports 0.

The sum over the pods of one Deployment is 1 in a healthy release. It is 0 for a moment during a handover and stays 0 when no replica can take the Lease.

### node_configuration_agent_rule_outcomes_total

Counts every rule of every run on this node. A rule that touches several paths counts once per path.

| Label | Value |
| --- | --- |
| `configuration` | Name of the NodeConfiguration |
| `kind` | Action of the rule: `fileMode`, `loginShell`, `lineEdit`, `file`, or `script` |
| `outcome` | Result of the rule in that run, see below |

| Outcome | Meaning |
| --- | --- |
| `unchanged` | The node was already in line |
| `changed` | The rule corrected the node |
| `pending` | A dry run found a difference and left it |
| `skipped` | The target does not exist on the node, such as a missing file or account |
| `failed` | The rule could not be applied |

How to read it:

- `changed` on the first run of a node is the hardening being applied. `changed` later on means the node drifted and was corrected. A steady rate points at something else that keeps rewriting the same file.
- `unchanged` grows on every run of a node that is in line. It is the heartbeat of a healthy rule.
- `pending` only appears with `spec.dryRun: true`.
- `skipped` is expected where a target is optional. It does not make a node unready.
- `failed` includes the failures of rules with `failurePolicy: Ignore`, which do not make a node unready either.

The counter keeps what the status of a binding does not. The status holds the last run, and this counter holds every run since the agent started.

### node_configuration_agent_last_run_timestamp_seconds

Unix time at which the agent last ran a configuration on this node. It moves on every run, also when nothing changed, so it tells a working agent from a stuck one. The binding status is written only when it changes and cannot tell that.

A binding that waits for a higher priority of its group does not run, so the value stays where it was until the wait ends.

### node_configuration_agent_last_run_failed_rules

Number of rules that failed in the last run of a configuration on this node. A failure of a rule with `failurePolicy: Ignore` is left out. 0 means the last run applied every rule that must succeed. The value drops back to 0 as soon as a later run succeeds.

## Example output

```console
$ kubectl port-forward -n kube-system ds/system-configuration-operator-agent 8080:8080
$ curl -s localhost:8080/metrics | grep -v '^#'
node_configuration_build_info{version="0.2.0",revision="a5ac1432",rust_version="1.101.0"} 1
node_configuration_reconcile_total{result="success"} 12
node_configuration_agent_rule_outcomes_total{configuration="os-hardening",kind="fileMode",outcome="changed"} 19
node_configuration_agent_rule_outcomes_total{configuration="os-hardening",kind="fileMode",outcome="unchanged"} 209
node_configuration_agent_rule_outcomes_total{configuration="os-hardening",kind="fileMode",outcome="skipped"} 12
node_configuration_agent_last_run_timestamp_seconds{configuration="os-hardening"} 1794546585
node_configuration_agent_last_run_failed_rules{configuration="os-hardening"} 0
node_configuration_controller_leader 0
```

## Scraping

The chart creates no Service. Scrape the pods directly.

### Agent

With the Prometheus Operator, set `agent.podMonitor.enabled` and the controller creates a PodMonitor for the agent pods next to the agent DaemonSet.

```yaml
agent:
  podMonitor:
    enabled: true
    interval: 30s
    additionalLabels:
      release: kube-prometheus-stack
```

- The PodMonitor carries the name of the agent DaemonSet and lives in the release namespace. It is created with the DaemonSet and deleted with it, so it is gone while no NodeConfiguration exists.
- The default `relabelings` copy the node name onto every series as `node`.
- The chart ships it as a template in the agent ConfigMap, and the controller applies that template every minute, which repairs a manual edit. Turning the value off removes the PodMonitor.
- The controller Role gains `create`, `get`, and `patch` on PodMonitors in the release namespace only while the value is on. `delete` on the one PodMonitor is always there, for the cleanup.
- Without the PodMonitor CRD the controller logs `Agent PodMonitor sync failed` as a warning every minute and keeps the agents running.

### Controller

The controller pods are not covered by that PodMonitor. Set `podMonitor.enabled`, and the chart creates one for each controller Deployment, so node configuration and storage have a `job` label of their own.

```yaml
podMonitor:
  enabled: true
  interval: 30s
  additionalLabels:
    release: kube-prometheus-stack
```

For annotation-based discovery set `podAnnotations`, `storageController.podAnnotations`, and `agent.podAnnotations` instead.

## Queries

The queries below assume the `node` label of the agent PodMonitor.

| Question | Expression |
| --- | --- |
| Which nodes have failing rules | `node_configuration_agent_last_run_failed_rules > 0` |
| Seconds since the last run per node | `time() - node_configuration_agent_last_run_timestamp_seconds` |
| What was corrected in the last day, per node | `sum by (node, configuration, kind) (increase(node_configuration_agent_rule_outcomes_total{outcome="changed"}[1d])) > 0` |
| Differences a dry run still sees | `sum by (configuration) (increase(node_configuration_agent_rule_outcomes_total{outcome="pending"}[10m]))` |
| Controller error ratio | `sum(rate(node_configuration_reconcile_total{result="error"}[5m])) / sum(rate(node_configuration_reconcile_total[5m]))` |
| Which pod leads | `node_configuration_controller_leader == 1` |
| Versions in the cluster | `count by (version) (node_configuration_build_info)` |

Rollout state is in the status of the resources, not in a metric. Watch the `Progressing` condition for `ProgressDeadlineExceeded`, see [Rollout](rollout.md#watching-a-rollout).

## Alerts

The chart creates a PrometheusRule from `prometheusRule.groups`, off and empty by default. The values below are a starting point. They need `agent.podMonitor.enabled` and the PrometheusRule CRD in the cluster.

```yaml
prometheusRule:
  enabled: true
  additionalLabels:
    release: kube-prometheus-stack
  groups:
    - name: system-configuration-operator
      rules:
        - alert: NodeConfigurationRulesFailing
          expr: |-
            max by (cluster, namespace, pod, node, configuration) (
              node_configuration_agent_last_run_failed_rules > 0
              and
              time() - node_configuration_agent_last_run_timestamp_seconds < 3600
            )
          for: 15m
          labels:
            severity: warning
          annotations:
            summary: Node configuration rules are failing
            description: '[{{ $externalLabels.cluster }}] {{ $value }} rules of NodeConfiguration {{ $labels.configuration }} fail on node {{ $labels.node }}. Find the reason in the status of its NodeConfigurationBinding and fix the rule or the node.'
        - alert: NodeConfigurationAgentStalled
          expr: |-
            time() - max by (cluster, namespace, pod, node) (node_configuration_agent_last_run_timestamp_seconds) > 3600
          for: 15m
          labels:
            severity: warning
          annotations:
            summary: Node configuration agent stopped running
            description: '[{{ $externalLabels.cluster }}] The agent {{ $labels.pod }} on node {{ $labels.node }} last ran {{ $value | humanizeDuration }} ago, so drift is not corrected. Check the agent logs and restart the Pod if it hangs.'
        - alert: NodeConfigurationReconcileErrors
          expr: |-
            sum by (cluster, namespace, pod) (increase(node_configuration_reconcile_total{result="error"}[15m])) > 5
          for: 15m
          labels:
            severity: warning
          annotations:
            summary: Node configuration reconciles are failing
            description: '[{{ $externalLabels.cluster }}] Reconciles of {{ $labels.pod }} keep failing. Check its logs, then its RBAC and the API server.'
        - alert: NodeConfigurationControllerNoLeader
          expr: |-
            sum by (cluster, namespace, job) (node_configuration_controller_leader{job!~".*-agent"}) < 1
          for: 10m
          labels:
            severity: warning
          annotations:
            summary: A controller has no leader
            description: '[{{ $externalLabels.cluster }}] No replica of {{ $labels.job }} holds the leader Lease, so its resources are not reconciled. Check the controller Pods and the Lease.'
```

| Alert | Severity | Fires when |
| --- | --- | --- |
| `NodeConfigurationRulesFailing` | warning | Rules of a configuration fail on a node for 15 minutes |
| `NodeConfigurationAgentStalled` | warning | An agent ran no configuration for an hour |
| `NodeConfigurationReconcileErrors` | warning | Reconciles of a controller or agent pod keep failing |
| `NodeConfigurationControllerNoLeader` | warning | A controller Deployment has no leader for 10 minutes |

- With `intervalSeconds` above 1800, raise the 3600 second threshold of `NodeConfigurationAgentStalled`.
- `NodeConfigurationControllerNoLeader` needs the controllers scraped too, see [Controller](#controller). It stays silent without it. It leaves the agents out by their `job`, because they always report 0.
- For repeated drift, add a rule on `increase(node_configuration_agent_rule_outcomes_total{outcome="changed"}[1h])`. How much drift is normal depends on the node, so the example leaves it out.

## Conclusion

Three agent metrics answer the daily questions: is every node in line, did something drift, and is every agent still running. The controller adds who leads and whether its reconciles succeed. Rollout progress stays in the status of the resources, so pair these metrics with the `Progressing` condition.
