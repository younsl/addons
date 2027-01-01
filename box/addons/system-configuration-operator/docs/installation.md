# Installation

## Requirements

- An EKS cluster with managed node groups. Nodes are selected by the `eks.amazonaws.com/nodegroup` label that EKS sets.
- A namespace that admits pods running as root with a hostPath volume. Under Pod Security Admission that is the `privileged` level, which `kube-system` has.
- No IAM role, IRSA, or Pod Identity for node configuration, which calls only the Kubernetes API. The `instance-volume-autoscaler` controller needs an IAM role, see [Installing the storage controllers](storage/installation.md).

## Install

List the published versions with [crane](https://github.com/google/go-containerregistry/blob/main/cmd/crane/README.md), because OCI charts do not support `helm search repo`.

```bash
crane ls ghcr.io/younsl/charts/system-configuration-operator
```

```bash
helm upgrade --install system-configuration-operator \
    oci://ghcr.io/younsl/charts/system-configuration-operator \
    --namespace kube-system
```

The chart installs the node controller, the agent template, and the storage controllers in the release namespace. The node controller creates the agent DaemonSet once the first NodeConfiguration exists, on the nodes the resources target and on no Karpenter node. Pod settings of the agent are the `agent` chart values.

## Choose the controllers

The `controllers` value names the controllers to run, and all of them run by default. To leave one out, list the others. Node configuration and storage never share a pod.

| Controller | Resources | Purpose |
| --- | --- | --- |
| `node-configuration` | NodeConfiguration, NodeConfigurationBinding | Keeps the OS configuration of managed node group nodes in line |
| `instance-volume-autoscaler` | InstanceVolumeAutoscaler | Grows EC2 root volumes and their filesystem |
| `persistent-volume-claim-autoscaler` | PersistentVolumeClaimAutoscaler | Grows PersistentVolumeClaims |
| `unused-volume-scan` | none | Reports claims and volumes no workload uses |

The chart installs one Deployment per responsibility, and only for the controllers listed.

| Deployment | Image | Runs | Image and pod settings |
| --- | --- | --- | --- |
| `system-configuration-operator` | system-configuration-operator | `node-configuration`, which creates the agent DaemonSet | Top-level values |
| `system-configuration-operator-storage` | system-configuration-storage | The three storage controllers | `storageController` |

- Each Deployment has its own image, ServiceAccount, RBAC, Lease, replicas, and resources, so a crash, a bad config, or a permission of one never reaches the other.
- The chart refuses one ServiceAccount for both.
- Both share the `logging`, `leaderElection`, and `podMonitor` values.
- The storage controllers start without any setting. They need an IAM role for root volumes and `storage.metrics.url` for claims, see [Installing the storage controllers](storage/installation.md).
- Without an autoscaler, the only writes of the storage controllers are the annotations and Events of `unused-volume-scan` on claims and volumes no workload uses. Leave it out to avoid them.

## Declare resources in the chart

The `nodeConfigurations` value creates the resources with the release, so the operator and its baseline ship together.

```yaml
nodeConfigurations:
  - name: os-hardening
    spec:
      rules:
        - name: restrict-su
          fileMode:
            paths: [/usr/bin/su]
            mode: "4750"
```

The CRDs come with the same chart, so `helm install` rejects a first install that already holds such a resource. Install the chart without it once, then add the value and upgrade. The same applies to `instanceVolumeAutoscalers` and `persistentVolumeClaimAutoscalers`.

Every value is described in the [chart README](../charts/system-configuration-operator/README.md).

## Private registry

The component has three images, released together under the same version and pulled with the same `imagePullSecrets`. Mirror the ones you run and set their registry.

| Image | Registry value | Needed for |
| --- | --- | --- |
| system-configuration-operator | `image.registry` | Node configuration |
| system-configuration-agent | `agent.image.registry` | Node configuration |
| system-configuration-storage | `storageController.image.registry` | Storage controllers |

## RBAC

| Subject | Scope | Rules |
| --- | --- | --- |
| `node-configuration` | Cluster | Read NodeConfigurations and write their status, manage NodeConfigurationBindings, read and patch Nodes, record Events |
| `node-configuration` | Release namespace | Read the agent template, manage the agent DaemonSet and, with `agent.podMonitor.enabled`, its PodMonitor |
| `instance-volume-autoscaler` | Cluster | Read InstanceVolumeAutoscalers and write their status, read and patch Nodes and their status, record Events |
| `persistent-volume-claim-autoscaler` | Cluster | Read PersistentVolumeClaimAutoscalers and write their status, read StatefulSets and StorageClasses, read and patch PersistentVolumeClaims, record Events |
| `unused-volume-scan` | Cluster | Read Pods and StatefulSets, read and patch PersistentVolumeClaims and PersistentVolumes, record Events |
| `unused-volume-scan` with `storage.orphanPvcCleanup.enabled` | Cluster | Delete PersistentVolumeClaims, list workloads |
| `unused-volume-scan` with `storage.orphanPvcCleanup.enabled` | Release namespace | Create ConfigMaps, read and patch the cleanup state |
| `unused-volume-scan` with `storage.orphanPvcCleanup.finalSnapshot.enabled` | Velero namespace | Create and read Backups |
| Each Deployment | Release namespace | Create Leases, read and update its own |
| Agent | Cluster | Read NodeConfigurationBindings and write their status |

## High availability

Each Deployment elects a leader through a Lease of its own name in the release namespace. Only the leader runs its controllers, and the other replicas stay ready and idle. The values below are for the node-configuration controller. Set `replicaCount`, `podDisruptionBudget`, and `topologySpreadConstraints` under `storageController` for the storage controllers, whose pods carry the name label `system-configuration-operator-storage`.

```yaml
replicaCount: 2
leaderElection:
  enabled: true
  leaseDurationSeconds: 15
  renewDeadlineSeconds: 10
  retryPeriodSeconds: 2
podDisruptionBudget:
  enabled: true
  maxUnavailable: 1
topologySpreadConstraints:
  - maxSkew: 1
    topologyKey: kubernetes.io/hostname
    whenUnsatisfiable: ScheduleAnyway
    labelSelector:
      matchLabels:
        app.kubernetes.io/name: system-configuration-operator
```

- A leader that stops gives the Lease back, so a standby takes over within `retryPeriodSeconds`. After a crash a standby waits `leaseDurationSeconds` on a Lease that is no longer renewed.
- A leader that cannot renew within `renewDeadlineSeconds` stops and restarts as a standby, before any standby may take over.
- Leader election is on by default with one replica too, so the old and the new pod never act together during a rolling update.
- The chart refuses `replicaCount` above 1 with `leaderElection.enabled: false`.
- `topologySpreadConstraints` keeps the replicas on different nodes, and `podDisruptionBudget` keeps a node drain from evicting them all at once. The budget is off by default, because with one replica it would block the drain.
- Watch `node_configuration_controller_leader`, which is 1 on the leader of each Deployment.

```console
$ kubectl get lease system-configuration-operator system-configuration-operator-storage -n kube-system
NAME                                    HOLDER                                                  AGE
system-configuration-operator           system-configuration-operator-7d9f6c5b8-x2k4q           3d
system-configuration-operator-storage   system-configuration-operator-storage-5c7b9d4f6-m8t2w   3d
```

The agents are a DaemonSet and need no election.

## Uninstall

Deleting a NodeConfiguration makes the controller remove its bindings. A binding is also removed with its node, by the Kubernetes garbage collector. The nodes keep the configuration that was applied. The CRDs stay on `helm uninstall` while `crds.keep` is true.

## Conclusion

One chart installs a Deployment for node configuration and one for storage, each with only the RBAC it needs, and the custom resources can ship in the same release. Keep leader election on, add a second replica where the controller must not pause, and remember that an uninstall leaves the nodes as they were configured.
