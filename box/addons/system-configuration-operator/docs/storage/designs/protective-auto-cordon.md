# Protective auto-cordon

| Status | Category | Since |
| --- | --- | --- |
| implemented (always on for EKS nodes, no switch) | reliability | 0.1.0 |

The scheduler keeps placing Pods on a Node whose root disk is filling up, even when the volume cannot grow. This design cordons such a Node while its disk is over the resize threshold and lifts the cordon once the disk has room again.

![Decision flow](../../assets/storage/protective-auto-cordon.svg)

## The problem

A resize takes minutes, and two guards can stop it entirely: the 6-hour minimum modification cooldown and `maxCapacity`. On an EKS node the root filesystem holds the image store, container writable layers, emptyDir volumes, and logs, so every new Pod writes to the disk that is running out. The kubelet reacts only at its eviction threshold (`nodefs.available<10%` and `imagefs.available<15%` by default), and then it evicts running Pods. The protective cordon acts earlier, at the threshold the operator already chose, and touches nothing that runs.

## Why cordon

- **A cordon, not a drain.** Growing the volume is the fix. A drain evicts running Pods and turns a capacity warning into a disruption.
- **A cordon, not a custom taint.** Every tool understands `spec.unschedulable`: `kubectl get nodes` shows `SchedulingDisabled` and `kubectl uncordon` reverses it. A custom taint stays invisible in the Node list.
- **DaemonSets keep working.** Their Pods tolerate the `node.kubernetes.io/unschedulable:NoSchedule` taint by default.

## Ownership: the annotation mark

Operators, drains, Karpenter, and other controllers cordon Nodes too, and the addon must never lift a cordon it did not apply. So it marks its own:

- **Cordon** sets `spec.unschedulable: true` and the `volume-autoscaler.sh/protective-cordon` annotation (the RFC 3339 time of the cordon) in one merge patch.
- **Release** removes both in one merge patch, only on a Node that carries the mark.
- **Already unschedulable without the mark**: someone else's cordon. The addon never marks it and never uncordons it.
- **Marked but already schedulable**: uncordoned by hand. The addon drops the mark and records no Event.

The mark lives on the Node and not in process memory, so a new leader releases what the previous one cordoned. Decisions use the Node list from the start of the pass without a `resourceVersion` precondition, which the kubelet's constant status writes would break. One narrow race remains: an operator who cordons an already held Node between the list and the release has that cordon lifted too.

### The `ProtectiveCordon` condition

The mark is mirrored as a Node condition of type `ProtectiveCordon`, which shows next to `Ready` in `kubectl describe node` and is written only by this addon. The scheduler ignores custom conditions, so it cannot replace the cordon.

| Status | Reason | When |
| --- | --- | --- |
| `True` | `ProtectiveCordonApplied` | The addon holds the cordon |
| `False` | `ProtectiveCordonReleased` | Schedulable again with usage back under the threshold, by the addon or by hand |
| `False` | `ProtectiveCordonMarkRemoved` | Someone else removed the mark, typically to take over the cordon for maintenance |
| `False` | `ProtectiveCordonNotNeeded` | First measurement under the threshold of a Node that never had the condition |
| absent | | Not measured yet, or at or above the threshold and not held by the addon |

Messages are fixed per reason and carry no usage figures, which live in the Events and the usage metric. The annotation stays the source of truth: after every decision the addon writes the condition only when it is missing or disagrees, so a failed write is retried on the next pass. The write is a strategic merge patch on `nodes/status`, which leaves the kubelet's own conditions alone.

## Lifecycle within a pass

- **List.** Once per pass, in pages of 500, keyed by the instance ID from `spec.providerID`. Nodes that are not EC2-backed (Fargate) are dropped.
- **Cordon.** Right after the threshold check and before the max-size, cooldown, and dry-run gates of the resize, so it also covers every case where the volume cannot grow.
- **Release.** On any pass with usage under the threshold, and right after a resize whose verification measures it. A resize that leaves usage at or above the threshold keeps the cordon on. A failed verification leaves the decision to the next pass.
- **Condition.** Right after each cordon or release decision.

### One threshold, no hysteresis

Cordon and release share the autoscaler's `averageUtilization` target, since a second threshold would be a knob with no clear default. Growing 10% takes 80% usage to about 73%, so a completed resize does not flap. A disk hovering at the threshold with the resize blocked can flap, at the cost of one Event and one counter increment per pass.

## Scope

- **EKS nodes only, always on**, for every measured instance that maps to a Node. Standalone EC2 has no Node.
- **Disabled autoscalers** (`selectPolicy: Disabled`) are never measured, so their Nodes are neither cordoned nor released until the autoscaler is enabled again.
- **Dry run** logs what would be cordoned or released and changes nothing.

## Failure behavior

The resize never waits on a Node:

| Failure | Counted as | Result |
| --- | --- | --- |
| Node list | `error_total{stage="protective_cordon"}` | This pass makes no cordon decisions |
| Cordon | `protective_cordon_total{action="cordon",result="failure"}` | The Node stays open to new Pods, the resize proceeds |
| Release | `result="failure"` | Retried on the next pass, the mark is still there |
| Condition write | `error_total{stage="protective_cordon"}` | The cordon is unaffected, retried on the next pass |
| Outside a cluster | | Feature off, error log at startup |

## Observability

- `volume_autoscaler_protective_cordon_total{action,result}`: `cordon` or `uncordon`, `success` or `failure`. Alert on any `failure`: a failed cordon leaves a filling disk open, a failed release keeps a healthy Node closed.
- Node Events: `ProtectiveCordonApplied` (Warning) and `ProtectiveCordonReleased` (Normal), each with the usage behind it. They expire after an hour by default, while the condition shows the current state in `kubectl describe node`.
- Logs: every decision at info with the instance, policy, Node, usage, and threshold.
- Startup: one line says whether it is enabled, a second reports the Nodes detected, held by the addon, cordoned by others, and out of sync. It runs on every replica before leader election, so a missing grant shows early.
- A Node stuck cordoned usually shows next to `skip_total{reason="max_size"}` for the same instance. `kube_node_spec_unschedulable` from kube-state-metrics confirms it.

## Permissions

No IAM permission is added. The ClusterRole needs `get`, `list`, and `patch` on `nodes` for the cordon and the mark, and `patch` on `nodes/status` for the condition, a separate subresource that the `nodes` grant does not cover. Node Events reuse the existing `events` grant.

## What this deliberately does not do

- **No eviction or drain.** Reclaiming space from running Pods is the kubelet's job.
- **No cap on cordoned Nodes.** Pending Pods make Karpenter or the cluster autoscaler provision fresh Nodes, and a cap would leave arbitrary Nodes exposed.
- **No separate cordon threshold**, see [One threshold, no hysteresis](#one-threshold-no-hysteresis).
- **No switch.** The former `autoProtectiveCordon` key is gone. A Node with a filling disk should never take new Pods.
- **No release once a Node is no longer measured.** Lift a remaining protective cordon with `kubectl uncordon`.

## Conclusion

The cordon keeps new Pods off a filling disk while the volume grows or is blocked from growing, and the `volume-autoscaler.sh/protective-cordon` annotation makes sure the addon lifts only its own cordons. A failure never blocks the resize, so alert on any `protective_cordon_total{result="failure"}`.
