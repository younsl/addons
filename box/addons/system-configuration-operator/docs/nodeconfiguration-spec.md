# NodeConfiguration spec

NodeConfiguration (`nc`) is cluster-scoped, in the API group `node.system-configuration-operator.sh/v1alpha1`. The name holds at most 63 characters.

## Fields

| Field | Default | Description |
| --- | --- | --- |
| `spec.target.nodeGroups` | all | Managed node group names |
| `spec.target.nodeSelector` | none | Node labels a node must also carry |
| `spec.target.excludeNodes` | none | Node names to leave out |
| `spec.group` | none | Set of resources that apply in order on a node |
| `spec.priority` | `0` | Order inside the group, highest first |
| `spec.dryRun` | `false` | Reports what a run would change without writing |
| `spec.intervalSeconds` | `300` | Seconds between two runs on a node, 30 to 86400 |
| `spec.strategy`, `spec.minReadySeconds`, `spec.paused`, `spec.progressDeadlineSeconds` | | See [Strategy fields](rollout.md#strategy-fields) |
| `spec.rules` | required | Named rules, see [Rules](rules.md) |

Karpenter nodes are never selected.

## Groups and priority

A resource runs on a node only after every higher priority of its `spec.group` is configured there. A failed rule therefore holds the later ones back on that node, unless its `failurePolicy` is `Ignore`. Equal priorities do not wait for each other.

```yaml
metadata:
  name: ssh-hardening
spec:
  group: os-vulnerability-hardening
  priority: 100
```

Each resource still rolls out under its own strategy. A waiting binding reports `waiting for <name>` and counts as unavailable.

## Dry run

Each difference is reported as `pending`. The node counts as configured, so a dry run reaches every node and holds no group back. Setting it back to false is a new revision.

## Coming from an SSM script

| Script | NodeConfiguration |
| --- | --- |
| Instance Name tag pattern | `spec.target.nodeGroups` or `spec.target.nodeSelector` |
| Batch of 50 instances | `strategy.rollingUpdate.maxUnavailable` |
| Success and failure counts | `kubectl get nc`, `kubectl get ncb` |

## Rules

At most 256 rules, each with a `name` and exactly one action, see [Rules](rules.md).

## Validation

The CRD schema rejects a malformed spec. An invalid regular expression or `maxUnavailable`, and rules larger than 900 KiB, surface in the `Ready` and `Progressing` conditions as `InvalidSpec`.

## Conclusion

Try a change with `dryRun` before it writes to a node.
