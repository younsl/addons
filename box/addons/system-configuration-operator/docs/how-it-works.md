# How it works

The node controller decides which node applies which revision, and one agent pod per node applies it.

<p align="center"><a href="assets/architecture.svg"><img src="assets/architecture.png" alt="system-configuration-operator architecture" width="760"></a></p>

See [Architecture](architecture.md) for the [storage controllers](storage/overview.md).

## Objects

| Object | Written by | Role |
| --- | --- | --- |
| NodeConfiguration | You | The rules, the target, and the rollout strategy |
| NodeConfigurationBinding | Controller (spec), agent (status) | One revision of one NodeConfiguration on one node, with a copy of the rules |
| Agent DaemonSet | Controller | One agent pod per targeted node |

## Controller

- Selects nodes by label: `eks.amazonaws.com/nodegroup` must exist (or match `spec.target.nodeGroups`), `karpenter.sh/nodepool` must not exist, and `spec.target.nodeSelector` must match. `spec.target.excludeNodes` leaves nodes out.
- Creates the missing bindings, so a new node is configured as soon as it joins.
- Moves bindings to a new revision within `maxUnavailable`, see [Rollout](rollout.md), and can [cordon](rollout.md#cordon) a moving node.

## Binding lifecycle

| Event | What removes the binding |
| --- | --- |
| The node is deleted | The Kubernetes garbage collector, even while no controller runs |
| The node is replaced under the same name | The garbage collector or the controller. The new node gets a fresh binding |
| The node leaves the target | The controller, on its next pass |
| The NodeConfiguration is deleted | The controller, which also gives back its cordons |

The Node is the only ownerReference. A binding names its NodeConfiguration in `spec.configuration` and in the `system-configuration-operator.sh/configuration` label.

## Agent DaemonSet

The controller creates it from a template in a ConfigMap, which it reads again every minute. That also repairs a manual edit.

- The node affinity follows the targets. A change restarts the agent pods under `agent.updateStrategy`.
- With no NodeConfiguration left, the DaemonSet is deleted. Uninstalling the chart removes it too.
- With `agent.podMonitor.enabled` a PodMonitor is created and deleted with it, see [Scraping](metrics.md#scraping).

## Agent

- Runs a binding when its spec changes and then every `intervalSeconds`. Bindings run one at a time, and rules in list order. A failed rule does not stop the ones after it.
- Holds a grouped binding back until every higher priority of the group is configured on the node. It reports `waiting for <name>` and checks again after 15 seconds.
- Retries a binding with a failed rule after 60 seconds, unless the failure is ignored, see [Failure policy](rules.md#failure-policy).

## Host access

The agent changes the files of the host directly under its `/host` mount. It needs no SSM, SSH, or AWS permission, and its image holds no shell. Only the `script` action, with `agent.allowScripts` on, runs through the shell of the node.

See [Writes](rules.md#writes) and [Symbolic links](rules.md#symbolic-links) for how files are changed.

## Status

The NodeConfiguration status aggregates what every agent reported.

| Field | Meaning |
| --- | --- |
| `failedNodes` | Nodes whose last run failed at least one rule, ignored failures aside |
| `rules` | Per rule, how many nodes on the current revision reported each [outcome](rules.md#outcomes) |
| `failures` | Nodes that are not configured and why, at most ten |

A rule that touches several paths counts once per node, under the outcome that matters most. A steady `changed` count means something else keeps rewriting the node.

The binding (`kubectl get nodeconfigurationbindings`) holds the last result in `status.rules`, and the last correction in separate fields.

| Binding field | Meaning |
| --- | --- |
| `status.lastChangeTime`, `status.lastChangedRules` | When the node was last corrected, and by which rules |
| `status.rules[].lastChangeTime`, `status.rules[].lastChange` | When this rule last did, and what it changed |

| Ready | Reason | Meaning |
| --- | --- | --- |
| True | Configured | Every node passed its last run on the current revision |
| True | NoMatchingNodes | No managed node group node matches the target |
| False | NodesPending | Some nodes are on an older revision, have not run yet, or have a failed rule |
| False | InvalidSpec | A check the schema cannot express failed. Nodes keep the last valid one |

The `Progressing` condition is described in [Rollout](rollout.md).

## Limits

- Declarative actions do not restart or reload services. For sshd, new settings apply after its next restart, or add a `script` rule that reloads it.
- Two resources that manage the same file on a node overwrite each other on every run.
- Removing a rule does not undo it. The node keeps the last state until it is replaced.
- A selected node where no agent pod can run (`agent.nodeSelector`, or no free pod slot) never reports, which holds the rollout.
- An excluded node still runs an idle agent pod when the rest of the target selects it.

## Conclusion

The controller assigns, the agent applies, and one binding per node ties the two together.
