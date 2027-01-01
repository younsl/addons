# Protective auto-cordon

The addon cordons a Node whose root disk is filling up, so no new Pods land on it, and lifts the cordon once the disk has room again.

## Activation

It is always on, with no switch, for every EKS node an InstanceVolumeAutoscaler targets. Standalone EC2 instances are never affected. The chart always grants `get`, `list`, and `patch` on `nodes` and `patch` on `nodes/status`.

The former `autoProtectiveCordon` key is gone, and a config that still sets it fails to load.

### Startup logs

`Protective cordon enabled` and `Protective cordon monitoring started` tell whether it is active and what it found:

| Field | Meaning |
| --- | --- |
| `enabled` | `false` with a `reason` when there is no in-cluster access |
| `nodes_detected` | EC2-backed Nodes an instance can map to |
| `held_by_addon`, `held_nodes` | Nodes the addon still holds from a previous run |
| `cordoned_by_others` | Nodes someone else cordoned, which the addon leaves alone |
| `condition_out_of_sync` | Nodes whose `ProtectiveCordon` condition is missing or disagrees with the mark |

A failed startup list logs an error, usually a missing `nodes` grant. Every pass lists again.

## Behavior

The threshold is the `averageUtilization` target of the autoscaler.

<p align="center"><a href="../assets/storage/cordon-cycle.svg"><img src="../assets/storage/cordon-cycle.png" alt="A full root disk takes no new Pods until it has room again" width="760"></a></p>

- **Cordon**: sets `spec.unschedulable: true` and the `volume-autoscaler.sh/protective-cordon` annotation (the cordon time). It comes before the resize, so it also covers the cooldown and the maximum size, when the volume cannot grow in time.
- **Ownership**: only a cordon with the annotation is ever lifted. A Node someone uncordoned by hand just has the annotation dropped.
- **Scope**: running Pods are never evicted. An autoscaler with `selectPolicy: Disabled` is never measured, so its Nodes are neither cordoned nor uncordoned.
- **Dry run**: `dryRun: true` logs what would change and changes nothing.

## Node condition

The `ProtectiveCordon` condition shows in `kubectl describe node`:

| Status | Reason | Meaning |
| --- | --- | --- |
| `True` | `ProtectiveCordonApplied` | The addon holds the cordon |
| `False` | `ProtectiveCordonReleased` | Schedulable again, with usage back under the threshold |
| `False` | `ProtectiveCordonMarkRemoved` | Someone else removed the annotation |
| `False` | `ProtectiveCordonNotNeeded` | Never cordoned, measured under the threshold |

A Node without the condition has not been measured yet (a `paused` policy, a failed measurement, or a new Node), or is over the threshold and the addon could not cordon it.

List every Node the addon currently holds:

```console
$ kubectl get nodes -o jsonpath='{range .items[?(@.status.conditions[?(@.type=="ProtectiveCordon")].status=="True")]}{.metadata.name}{"\n"}{end}'
```

The condition is written only when it changes, so `lastHeartbeatTime` is the time of the last change. The kubelet's conditions are never touched.

## Kubernetes Events

`ProtectiveCordonApplied` (Warning) and `ProtectiveCordonReleased` (Normal) name the usage and the threshold. They are stored in the `default` namespace:

```console
$ kubectl get events -n default --field-selector reason=ProtectiveCordonApplied
```

## Metrics

Every attempt counts in `volume_autoscaler_protective_cordon_total{action,result}`, see [metrics.md](metrics.md#volume_autoscaler_protective_cordon_total).

## Lifting a cordon by hand

Run `kubectl uncordon <node>`. The addon drops its annotation on the next pass that measures usage under the threshold. After removing the autoscaler that targets a Node, uncordon it by hand if the addon still holds it, because it is no longer measured.

## Design

See [designs/protective-auto-cordon.md](designs/protective-auto-cordon.md) for why it cordons instead of tainting or draining, and for its failure behavior.

## Conclusion

Watch the `ProtectiveCordon` condition and the Node Events, and uncordon by hand after removing an autoscaler.
