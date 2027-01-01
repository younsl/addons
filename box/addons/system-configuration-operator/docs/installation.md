# Installation

## Requirements

- An EKS cluster with managed node groups.
- A namespace that admits pods running as root with a hostPath volume. Under Pod Security Admission that is the `privileged` level, which `kube-system` has.
- An IAM role for `instance-volume-autoscaler` only, see [Installing the storage controllers](storage/installation.md).

## Install

```bash
crane ls ghcr.io/younsl/charts/system-configuration-operator
```

```bash
helm upgrade --install system-configuration-operator \
    oci://ghcr.io/younsl/charts/system-configuration-operator \
    --namespace kube-system
```

The agent DaemonSet, set by the `agent` values, appears once a NodeConfiguration exists.

## Choose the controllers

The `controllers` value names the controllers to run, all by default. To leave one out, list the others.

<p align="center"><a href="assets/controllers.svg"><img src="assets/controllers.png" alt="One value decides which Deployments run" width="760"></a></p>

- Top-level values set the Deployment `system-configuration-operator`, and `storageController` sets `system-configuration-operator-storage`.
- `persistent-volume-claim-autoscaler` needs `storage.metrics.url`.
- Both share the `logging`, `leaderElection`, and `podMonitor` values. The chart refuses a shared ServiceAccount.
- `unused-volume-scan` writes annotations and Events even without an autoscaler. Leave it out to avoid them.

## Declare resources in the chart

```yaml
nodeConfigurations:
  - name: os-hardening
    spec:
      rules:
        - name: restrict-su
          fileMode: {paths: [/usr/bin/su], mode: "4750"}
```

`helm install` rejects a first install that already holds such a resource. Install the chart once without it, then add the value and upgrade. The same applies to `instanceVolumeAutoscalers` and `persistentVolumeClaimAutoscalers`. Every value is in the [chart README](../charts/system-configuration-operator/README.md).

## Private registry

Mirror the images and set `image.registry`, `agent.image.registry`, and `storageController.image.registry`. All three share one version and `imagePullSecrets`.

## RBAC

Scope is the cluster unless a namespace is named. The four controllers also record Events.

| Subject | Rules |
| --- | --- |
| `node-configuration` | Read NodeConfigurations and write their status, manage NodeConfigurationBindings, read and patch Nodes. In the release namespace, read the agent template, manage the agent DaemonSet and, with `agent.podMonitor.enabled`, its PodMonitor |
| `instance-volume-autoscaler` | Read InstanceVolumeAutoscalers and write their status, read and patch Nodes and their status |
| `persistent-volume-claim-autoscaler` | Read PersistentVolumeClaimAutoscalers and write their status, read StatefulSets and StorageClasses, read and patch PersistentVolumeClaims |
| `unused-volume-scan` | Read Pods and StatefulSets, read and patch PersistentVolumeClaims and PersistentVolumes |
| with `storage.orphanPvcCleanup.enabled` | Delete PersistentVolumeClaims, list workloads. In the release namespace, create ConfigMaps, read and patch the cleanup state |
| with `storage.orphanPvcCleanup.finalSnapshot.enabled` | Create and read Backups in the Velero namespace |
| Each Deployment | Create Leases in the release namespace, read and update its own |
| Agent | Read NodeConfigurationBindings and write their status |

## High availability

Only the leader of each Deployment acts. The storage controllers take the same keys under `storageController`.

```yaml
replicaCount: 2
podDisruptionBudget:
  enabled: true
  maxUnavailable: 1
```

- `leaderElection.enabled` is on by default, and the chart refuses `replicaCount` above 1 without it.
- A standby takes over within `retryPeriodSeconds` (2) after a clean stop, or `leaseDurationSeconds` (15) after a crash. A leader that cannot renew within `renewDeadlineSeconds` (10) restarts.
- Keep the budget off with one replica, because it would block a drain. Spread replicas with `topologySpreadConstraints`.
- Watch `node_configuration_controller_leader`, which is 1 on the leader of each Deployment.

## Uninstall

Deleting a NodeConfiguration removes its bindings. The nodes keep the configuration that was applied. The CRDs stay on `helm uninstall` while `crds.keep` is true.

## Conclusion

An uninstall leaves the nodes as they were configured.
