# Metrics

The controller and every agent serve Prometheus metrics at `/metrics` on port 8080 (`http`), next to `/healthz` and `/readyz`. For `volume_autoscaler_*`, see [Storage metrics](storage/metrics.md).

## Overview

| Metric | Type | Labels | Role |
| --- | --- | --- | --- |
| `node_configuration_build_info` | info | `version`, `revision`, `rust_version` | both |
| `node_configuration_reconcile_total` | counter | `result` | both |
| `node_configuration_controller_leader` | gauge | none | controller |
| `node_configuration_controller_desired_nodes` | gauge | `configuration` | controller |
| `node_configuration_controller_updated_nodes` | gauge | `configuration` | controller |
| `node_configuration_controller_configured_nodes` | gauge | `configuration` | controller |
| `node_configuration_controller_available_nodes` | gauge | `configuration` | controller |
| `node_configuration_controller_failed_nodes` | gauge | `configuration` | controller |
| `node_configuration_controller_rollout_state` | gauge | `configuration`, `reason` | controller |
| `node_configuration_controller_convergence_seconds` | histogram | none | controller |
| `node_configuration_controller_agent_sync_total` | counter | `kind`, `result` | controller |
| `node_configuration_controller_agent_sync_last_success_timestamp_seconds` | gauge | `kind` | controller |
| `node_configuration_agent_rule_outcomes_total` | counter | `configuration`, `kind`, `outcome` | agent |
| `node_configuration_agent_last_run_timestamp_seconds` | gauge | `configuration` | agent |
| `node_configuration_agent_last_run_failed_rules` | gauge | `configuration` | agent |

The node comes from the scrape target, see [Scraping](#scraping).

## Reference

### node_configuration_build_info

Always 1. The labels identify the running build.

### node_configuration_reconcile_total

Finished passes, with `result` as `success` or `error`. A failed rule is not an `error` here.

- Controller: one reconcile of one NodeConfiguration. A failed Kubernetes API request is an error, retried after 30 seconds.
- Agent: one run of one binding, every `intervalSeconds`. An aborted run or unwritten status is an error, retried after 60 seconds.

### node_configuration_controller_leader

1 on the replica that acts or without leader election, 0 on a standby or an agent. A healthy Deployment sums to 1.

### Rollout metrics

> Available since app version 0.2.0.

The node gauges and `rollout_state` are read from the status of each NodeConfiguration on every scrape, so they equal what `kubectl` shows and go away with the resource. Only the leader exposes them.

| Metric | Meaning |
| --- | --- |
| `desired_nodes` | Nodes the configuration targets |
| `updated_nodes` | Nodes assigned the current revision |
| `configured_nodes` | Nodes whose last run applied their revision without a failed rule |
| `available_nodes` | Configured nodes that stayed so for `minReadySeconds` |
| `failed_nodes` | Nodes whose last run failed at least one rule |
| `rollout_state` | 1 for the current `Progressing` reason, 0 for every other one. See the [reasons](rollout.md#watching-a-rollout) |

`convergence_seconds` is the time from a configuration that stops being Ready until every node is configured again. A new revision, a new node, and a failed rule all start it, and a pause counts. It is recorded once at the end, so a rollout that never finishes shows up in `rollout_state` only.

### Agent sync metrics

> Available since app version 0.2.0.

Every 60 seconds and on a change of targets, the controller brings the agent DaemonSet and then its PodMonitor in line with the chart template. `kind` is `DaemonSet` or `PodMonitor`.

| Result | Meaning |
| --- | --- |
| `success` | In line with the template, also when nothing changed or there is nothing to run |
| `error` | The request failed, for example on RBAC, a timeout, or a missing PodMonitor CRD |
| `rejected` | The template or the object is invalid (HTTP 400 and 422 included), so a retry cannot pass |

A failed DaemonSet sync skips the PodMonitor. `agent_sync_last_success_timestamp_seconds` moves on every success and is absent before the first one.

### node_configuration_agent_rule_outcomes_total

Rule outcomes on this node since the agent started, once per path. `kind` is `fileMode`, `loginShell`, `lineEdit`, `file`, or `script`.

| Outcome | Meaning |
| --- | --- |
| `unchanged` | The node was already in line |
| `changed` | The rule corrected the node. After the first run this is drift |
| `pending` | A dry run (`spec.dryRun: true`) found a difference |
| `skipped` | The target does not exist. The node stays ready |
| `failed` | The rule could not be applied, `failurePolicy: Ignore` included |

### node_configuration_agent_last_run_timestamp_seconds

Unix time of the last run, also when nothing changed. It does not move while a binding waits for a higher priority of its group.

### node_configuration_agent_last_run_failed_rules

Rules that failed in the last run, without those with `failurePolicy: Ignore`.

## Example output

```console
$ kubectl port-forward -n kube-system ds/system-configuration-operator-agent 8080:8080
$ curl -s localhost:8080/metrics
node_configuration_agent_rule_outcomes_total{configuration="os-hardening",kind="fileMode",outcome="changed"} 19
```

## Scraping

The chart creates no Service.

### Agent

Set `agent.podMonitor.enabled`, and the controller creates a PodMonitor.

```yaml
agent:
  podMonitor:
    enabled: true
    interval: 30s
    additionalLabels:
      release: kube-prometheus-stack
```

- It is gone while no NodeConfiguration exists.
- The default `relabelings` add the node name as `node`.
- Without the PodMonitor CRD the controller logs `Agent PodMonitor sync failed`.
- The controller Role holds `create`, `get`, and `patch` on PodMonitors only while the value is on, and `delete` on this one always.

### Controller

Set `podMonitor.enabled`, with the same keys, for a PodMonitor per controller Deployment. For annotation-based discovery set `podAnnotations`, `storageController.podAnnotations`, and `agent.podAnnotations` instead.

## Queries

Corrected in the last day, per node: `sum by (node, configuration, kind) (increase(node_configuration_agent_rule_outcomes_total{outcome="changed"}[1d])) > 0`

Nodes still waiting for the current revision: `node_configuration_controller_desired_nodes - node_configuration_controller_updated_nodes > 0`

Convergence time, 90th percentile of the last week: `histogram_quantile(0.9, sum by (le) (increase(node_configuration_controller_convergence_seconds_bucket[7d])))`

## Alerts

The chart creates a PrometheusRule from `prometheusRule.groups`, off and empty by default. These need `agent.podMonitor.enabled`, `podMonitor.enabled`, and the PrometheusRule CRD.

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
        - alert: NodeConfigurationRolloutStuck
          expr: |-
            max by (cluster, namespace, configuration, reason) (
              node_configuration_controller_rollout_state{reason=~"ProgressDeadlineExceeded|InvalidSpec"}
            ) == 1
          for: 5m
          labels:
            severity: warning
          annotations:
            summary: A node configuration rollout is stuck
            description: '[{{ $externalLabels.cluster }}] The rollout of NodeConfiguration {{ $labels.configuration }} stopped with {{ $labels.reason }}, so nodes stay on an older revision. Find the reason in its status and fix or revert the spec.'
        - alert: NodeConfigurationAgentSyncFailing
          expr: |-
            sum by (cluster, namespace, kind) (increase(node_configuration_controller_agent_sync_total{result!="success"}[15m])) > 5
          for: 10m
          labels:
            severity: warning
          annotations:
            summary: The node configuration agent is not deployed as configured
            description: '[{{ $externalLabels.cluster }}] The controller cannot sync the agent {{ $labels.kind }}, so agents or their metrics may be missing. Check the controller logs, then its RBAC, the PodMonitor CRD, and the agent values of the chart.'
```

- With `intervalSeconds` above 1800, raise the 3600 second threshold of `NodeConfigurationAgentStalled`.
- The `NodeConfigurationController`, `NodeConfigurationRollout`, and `NodeConfigurationAgentSync` alerts read the [controller PodMonitors](#controller). Without the agent PodMonitor the agent alerts stay silent, and only `NodeConfigurationAgentSyncFailing` reports that its sync failed.

## Conclusion

Watch the agents for failed rules, drift, and stalled runs, and the controller for stuck rollouts and failed agent syncs.
