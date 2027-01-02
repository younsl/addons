# Rollout

Each NodeConfiguration rolls a change out under its own strategy.

## Revisions

A revision is a 10-character hash of `rules`, `intervalSeconds`, `dryRun`, `group`, and `priority`, shown in `status.revision`. A rollout writes it into the binding of each node. Only a change of the targets restarts the agents.

## Strategy fields

| Field | Default | Description |
| --- | --- | --- |
| `spec.strategy.type` | `RollingUpdate` | `RollingUpdate` or `OnDelete` |
| `spec.strategy.rollingUpdate.maxUnavailable` | `1` | Nodes that may be unavailable, as a count or a percentage that rounds up |
| `spec.strategy.rollingUpdate.cordon` | `false` | See [Cordon](#cordon) |
| `spec.minReadySeconds` | `0` | Seconds a node must stay configured before it counts as available |
| `spec.paused` | `false` | Holds a new revision back |
| `spec.progressDeadlineSeconds` | `600` | Seconds without progress before the rollout is reported as stalled |

## How the budget is spent

A node is available when its last run applied the assigned revision with no failed rule, for at least `minReadySeconds`. A failure with `failurePolicy: Ignore` does not count.

<p align="center"><a href="assets/rollout.svg"><img src="assets/rollout.png" alt="A failed rule stops the rollout where it is" width="760"></a></p>

- A node that is already unavailable moves first and costs no budget.
- A node that joins gets the current revision and counts as unavailable until its first run.
- The operator does not roll back by itself. Revert the spec, and the stuck node moves back first.

## Cordon

With `cordon: true` the controller cordons a node right before it moves, and uncordons it once it is available again. Running Pods stay.

- Only a move to a new revision cordons, not an interval run, a first run, or a dry run.
- A node that fails a rule stays cordoned until a later run or a reverted spec configures it.
- A node that was already cordoned is left as it is and is not uncordoned afterwards.
- The last of several NodeConfigurations to finish uncordons the node. The `node-configuration-operator.sh/cordoned-by` annotation lists the holders.
- Uncordoning by hand during a rollout is respected for that revision.
- Cordoning by hand while the controller holds its cordon is not kept. Cordon the node again after the rollout.

Every `Cordon` and `Uncordon` is an Event on the Node with its cause (`kubectl events --for node/<node>`). A node is also uncordoned when it leaves the target, when `cordon` is turned off, the strategy changes, or `dryRun` is turned on, and when the NodeConfiguration is deleted.

## Pause and resume

With `spec.paused: true` no binding is moved. Set it back to false to roll the final revision out once. A node that joins meanwhile gets the revision the others hold.

```bash
kubectl patch nodeconfiguration os-hardening --type merge -p '{"spec":{"paused":true}}'
```

## OnDelete

With `type: OnDelete` a node moves only when you delete its binding.

```bash
kubectl delete nodeconfigurationbinding os-hardening.<node>
```

## Watching a rollout

`kubectl get nodeconfigurations` counts the nodes that hold the current revision (Updated) and that passed the one they hold (Configured). Rollout is the `Progressing` reason:

| Progressing | Reason | Meaning |
| --- | --- | --- |
| True | RolloutComplete | The current revision is on every node |
| True | RollingOut | Nodes are being moved |
| True | WaitingForBindingDeletion | `OnDelete` and some nodes are on an older revision |
| Unknown | RolloutPaused | `spec.paused` holds a new revision back |
| False | ProgressDeadlineExceeded | No progress within the deadline |
| False | InvalidSpec | The spec failed a check and no node was moved |

The same reasons are a metric to alert on, see [Rollout metrics](metrics.md#rollout-metrics).

`status.rules` and `status.failures` say which rule failed and where, see [Status](how-it-works.md#status). Node by node:

```bash
kubectl get nodeconfigurationbindings -l system-configuration-operator.sh/configuration=os-hardening
```

## Agent upgrades

A new image restarts the agents under `agent.updateStrategy` and starts no rollout.

## Conclusion

A failed rule stops a change where it is. Revert or fix the spec to move on.
