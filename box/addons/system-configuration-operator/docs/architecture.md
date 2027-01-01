# Architecture

system-configuration-operator (SCO) is a set of controllers that each do one job. The code of every controller is compiled into a single binary and container image, and the `--controllers` flag decides which ones a process runs. The agent that changes the nodes is a second, smaller image.

The chart runs these parts as separate workloads, split by responsibility. Node configuration has a Deployment and an agent DaemonSet, and storage has a Deployment of its own. They share an image but no permission, no leader, and no configuration.

<p align="center"><img src="assets/workloads.png" alt="Two Deployments run one image under separate identities" width="760"></p>

Diagram source: [workloads.svg](assets/workloads.svg)

This page describes the components, where they keep their state, and the path a change takes through them. To choose what runs, refer to [Choose the controllers](installation.md#choose-the-controllers).

## Components

| Component | Workload | Controllers | Calls |
| --- | --- | --- | --- |
| [Node controller](#node-controller) | Deployment | `node-configuration` | Kubernetes API |
| [Agent](#agent) | DaemonSet | none | Kubernetes API, host filesystem |
| [Storage controller](#storage-controller) | Deployment | `instance-volume-autoscaler`, `persistent-volume-claim-autoscaler`, `unused-volume-scan` | Kubernetes API, EC2, SSM, metrics backend |

Every component serves `/healthz`, `/readyz`, and `/metrics` on port 8080.

### Node controller

The **node controller** decides which node applies which revision of a NodeConfiguration. It never touches a node itself. It writes one binding per node, and moves the bindings to a new revision within the budget of the rollout.

It also owns the agent DaemonSet. The chart ships only a template in a ConfigMap, and the controller creates the DaemonSet with a node affinity computed from the targets. An agent therefore runs only where a NodeConfiguration applies, and no agent runs while none exists.

### Agent

The **agent** applies the rules on the node it runs on. It watches the bindings of its own node, compares every rule with the host filesystem mounted at `/host`, and writes only on a difference. It reports the result in the status of the binding.

The agent makes no decision about a rollout. It keeps applying the last binding it was given, so drift is still corrected while the node controller is down.

### Storage controller

The **storage controller** grows volumes before they fill up. It runs up to three independent loops in one process.

| Loop | Interval | Responsibility |
| --- | --- | --- |
| `instance-volume-autoscaler` | 5 minutes | Grows EC2 root volumes and extends their filesystem |
| `persistent-volume-claim-autoscaler` | 1 minute | Raises the storage request of PersistentVolumeClaims |
| `unused-volume-scan` | 1 hour | Marks claims and volumes no workload uses, and deletes claims only when cleanup is on |

The first two intervals are the defaults of `storage.reconcileInterval` and `storage.claimReconcileInterval`. The loops need no agent. Only the first one needs AWS permissions.

## State

SCO has no database. All state lives in Kubernetes objects, and a restarted component continues from what it reads there.

| State | Kept in |
| --- | --- |
| What you want | NodeConfiguration, InstanceVolumeAutoscaler, PersistentVolumeClaimAutoscaler |
| What a node was given, and its result | NodeConfigurationBinding |
| Who leads | One Lease per Deployment |
| How long a claim has been unused | Annotations of the object, and a ConfigMap when cleanup is on |
| When a root volume last grew | The modification history of EC2 |

### Binding format

A NodeConfigurationBinding connects the two halves of node configuration. The controller writes the spec, and the agent writes the status.

```yaml
apiVersion: node.system-configuration-operator.sh/v1alpha1
kind: NodeConfigurationBinding
metadata:
  name: os-hardening.ip-10-0-1-10.ap-northeast-2.compute.internal
  ownerReferences:
    - kind: Node
spec:
  configuration: os-hardening
  nodeName: ip-10-0-1-10.ap-northeast-2.compute.internal
  revision: 5f1c0a9e2b
  rules: []
status:
  observedRevision: 5f1c0a9e2b
  ready: true
```

- `revision` is a hash of everything the agent runs. A new hash starts a rollout.
- `rules` is a full copy, shown empty here. A node keeps its revision while others already move to the next one.
- The Node is the owner, so Kubernetes removes the binding together with the node.

## Node configuration path

<p align="center"><img src="assets/kubernetes-architecture.png" alt="Node configuration on Kubernetes" width="760"></p>

Diagram source: [kubernetes-architecture.svg](assets/kubernetes-architecture.svg)

On a high level, the path of a NodeConfiguration works as follows:

1. The API server validates the NodeConfiguration against the CRD schema.
1. The node controller computes the revision and selects the managed node group nodes of the target.
1. The node controller creates or updates the agent DaemonSet for those nodes.
1. The node controller writes the revision into the bindings, as many at a time as `maxUnavailable` allows.
1. The agent sees its binding change and runs the rules in list order.
1. The agent writes the outcome of every rule into the binding status.
1. The node controller counts the results, moves the next nodes, and updates the status of the NodeConfiguration.

The agent repeats steps 5 and 6 on every `intervalSeconds`, which is what reverts drift. Refer to [How it works](how-it-works.md) and [Rollout](rollout.md) for the details of each step.

## Volume autoscaling path

Root volumes and claims take different paths, because only a claim has a CSI driver that does the work.

### Root volumes

<p align="center"><img src="assets/volume-path.png" alt="A root volume grows first, and its filesystem follows over SSM" width="760"></p>

Diagram source: [volume-path.svg](assets/volume-path.svg)

On a high level, the path of a root volume works as follows:

1. The storage controller finds the instances an InstanceVolumeAutoscaler targets and reads their disk usage over SSM.
1. The storage controller compares the usage with the target of the autoscaler.
1. The storage controller checks the cooldown of at least 6 hours and the maximum capacity.
1. The storage controller calls `ec2:ModifyVolume` and waits until the volume is ready to use.
1. The storage controller extends the partition and the filesystem over SSM.
1. The storage controller measures again and writes the status of the autoscaler.

Refer to [Resize flow](storage/how-it-works.md#resize-flow) for the guards and failure cases.

### PersistentVolumeClaims

On a high level, the path of a claim works as follows:

1. The storage controller resolves the claims a PersistentVolumeClaimAutoscaler targets.
1. The storage controller reads their space and inode usage from Prometheus or Mimir.
1. The storage controller skips a claim that is in its cooldown, at its maximum, still resizing, or on a StorageClass without `allowVolumeExpansion`.
1. The storage controller raises the storage request of the claim.
1. The CSI driver grows the volume and the filesystem online.

Refer to [PersistentVolumeClaimAutoscaler](storage/persistent-volume-claim-autoscaler.md) for a more detailed description.

## High availability

Each Deployment elects its own leader through a Lease. One replica acts, and the others stay ready and idle. Without a second replica, the Lease still keeps the old and the new pod from acting together during an update.

The agents need no election, because each one writes only to its own node. Refer to [High availability](installation.md#high-availability) for the values.

## Isolation

The split limits what one failure or one leaked credential can reach.

| When this fails | This keeps working |
| --- | --- |
| Node controller | Agents keep correcting drift with their last revision, and volumes keep growing |
| Storage controller, or its config | Node configuration, rollouts included |
| One agent | Every other node. The rollout waits for the failed one |
| Metrics backend | Node configuration, and root volumes, which are measured over SSM |

Each component also has a ServiceAccount of its own. The AWS role belongs to the storage controller only, and the right to create the agent DaemonSet belongs to the node controller only. The chart refuses a shared ServiceAccount for the two Deployments. Refer to [Security](security.md) for what each identity can do.

## Conclusion

One image holds every controller, and the chart runs it as two Deployments split by responsibility. The node controller decides and the agent applies, with a binding per node between them. The storage controller works alone against AWS and the Kubernetes API. All state is in Kubernetes objects or in EC2, so any part can restart on its own.
