# Architecture

system-configuration-operator (SCO) is a set of controllers that each do one job. Each has its own image, all released under one version.

<p align="center"><a href="assets/workloads.svg"><img src="assets/workloads.png" alt="Each controller serves its own custom resources" width="760"></a></p>

To choose what runs, refer to [Choose the controllers](installation.md#choose-the-controllers).

## Components

| Component | Workload | Image | Calls |
| --- | --- | --- | --- |
| [Node controller](#node-controller) | Deployment | system-configuration-operator | Kubernetes API |
| [Agent](#agent) | DaemonSet | system-configuration-agent | Kubernetes API, host filesystem |
| [Storage controller](#storage-controller) | Deployment | system-configuration-storage | Kubernetes API, EC2, SSM, metrics backend |

Every component serves `/healthz`, `/readyz`, and `/metrics` on port 8080.

### Node controller

Decides which node applies which revision, and writes one binding per node. It also creates the agent DaemonSet, so an agent runs only where a NodeConfiguration applies.

### Agent

Compares every rule with the host filesystem mounted at `/host`, writes only on a difference, and reports in the binding status.

### Storage controller

Runs up to three independent loops. Only the first needs AWS permissions.

| Loop | Interval | Responsibility |
| --- | --- | --- |
| `instance-volume-autoscaler` | 5 minutes (`storage.reconcileInterval`) | Grows EC2 root volumes and their filesystem |
| `persistent-volume-claim-autoscaler` | 1 minute (`storage.claimReconcileInterval`) | Raises the storage request of claims |
| `unused-volume-scan` | 1 hour | Marks unused claims and volumes, and deletes claims only when cleanup is on |

## State

SCO has no database.

| State | Kept in |
| --- | --- |
| What you want | The custom resources you write |
| What a node was given, and its result | NodeConfigurationBinding |
| Who leads | One Lease per Deployment |
| How long a claim has been unused | Annotations of the object, and a ConfigMap when cleanup is on |
| When a root volume last grew | The modification history of EC2 |

### Binding format

The controller writes the spec (`configuration`, `nodeName`, `revision`, `rules`), the agent the status (`observedRevision`, `ready`).

- `revision` is a hash of everything the agent runs. A new hash starts a rollout.
- `rules` is a full copy, so a node keeps its revision while others move on.

## Node configuration path

<p align="center"><a href="assets/kubernetes-architecture.svg"><img src="assets/kubernetes-architecture.png" alt="Node configuration on Kubernetes" width="760"></a></p>

Each run on `intervalSeconds` reverts drift. Refer to [How it works](how-it-works.md) and [Rollout](rollout.md).

## Volume autoscaling path

### Root volumes

<p align="center"><a href="assets/volume-path.svg"><img src="assets/volume-path.png" alt="A root volume grows first, and its filesystem follows over SSM" width="760"></a></p>

The cooldown is at least 6 hours. Refer to [Resize flow](storage/how-it-works.md#resize-flow) for the guards and failure cases.

### PersistentVolumeClaims

The controller raises the storage request, and the CSI driver grows the volume. Refer to [PersistentVolumeClaimAutoscaler](storage/persistent-volume-claim-autoscaler.md).

## High availability

One replica per Deployment leads through its own Lease, and agents need no election. Refer to [High availability](installation.md#high-availability).

## Isolation

| When this fails | This keeps working |
| --- | --- |
| Node controller | Drift correction with the last revision, and volume growth |
| Storage controller, or its config | Node configuration, rollouts included |
| One agent | Every other node. The rollout waits for the failed one |
| Metrics backend | Node configuration, and root volumes, measured over SSM |

Each component has its own ServiceAccount, see [Security](security.md).

## Conclusion

The node controller decides, the agent applies, and a binding per node connects them. All state is in Kubernetes objects or EC2, so any part can restart on its own.
