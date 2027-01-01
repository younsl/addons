# Migration

system-configuration-operator replaces node-configuration-operator and volume-autoscaler. It is a new chart with new images and new API groups, so this is a move to a new release, not an upgrade in place.

| Before | After |
| --- | --- |
| `node.node-configuration-operator.sh` NodeConfiguration, NodeConfigurationBinding | `node.system-configuration-operator.sh` |
| `storage.volume-autoscaler.sh` InstanceVolumeAutoscaler, PersistentVolumeClaimAutoscaler | `storage.system-configuration-operator.sh` |
| Image node-configuration-operator | system-configuration-operator |
| Image node-configuration-agent | system-configuration-agent |
| Image volume-autoscaler | system-configuration-storage |

The specs, kinds, and short names (`nc`, `ncb`, `iva`, `pvca`) are unchanged. Only `apiVersion` differs.

## What stays the same

- **Metrics**: `node_configuration_*` and `volume_autoscaler_*` keep their names. The `job` label changes with the scrape target.
- **Object marks**: The `volume-autoscaler.sh/*` annotations on claims, volumes, and Nodes keep their names, so unused clocks, opt-outs, and protective cordons carry on. So does the `node-configuration-operator.sh/cordoned-by` annotation of a rollout cordon.
- **Orphan PVC cleanup state**: The ConfigMap `volume-autoscaler-orphan-pvc` is read again when the new release runs in the namespace of the old one. If the old release had another name, set `storage.orphanPvcCleanup.stateConfigMap` to its ConfigMap. Without the state, every clock starts over and deletions only move later.

## Before you start

- The old and the new controllers use different Leases, so they do not exclude each other. Uninstall the old releases before the new one starts.
- Let a rollout in progress finish, so that no node is left cordoned.
- Between the two releases nothing reverts drift and nothing grows a volume. The nodes keep their configuration, and volumes keep their size.

## Steps

1. Save the resources and rewrite their group.

```bash
kubectl get nodeconfigurations.node.node-configuration-operator.sh -o yaml > node.yaml
kubectl get instancevolumeautoscalers.storage.volume-autoscaler.sh -o yaml > iva.yaml
kubectl get persistentvolumeclaimautoscalers.storage.volume-autoscaler.sh -A -o yaml > pvca.yaml
sed -i.bak -e 's/node\.node-configuration-operator\.sh/node.system-configuration-operator.sh/' -e 's/storage\.volume-autoscaler\.sh/storage.system-configuration-operator.sh/' node.yaml iva.yaml pvca.yaml
```

2. Map the values of both charts with the table below.
3. Associate the IAM role of volume-autoscaler with the ServiceAccount of the storage controllers, `system-configuration-operator-storage` by default, through EKS Pod Identity or the IRSA trust policy.
4. Uninstall both old releases. Their CRDs and resources stay while `crds.keep` is true.
5. Install the new chart, and apply the saved files unless the chart values render the resources.
6. Check `kubectl get nc,iva` and `kubectl get pvca -A`, then delete the old CRDs by hand. Deleting a CRD deletes every resource of it.

Apply the resources right after the install. A controller that finds no NodeConfiguration runs no agent.

## Values

The values of node-configuration-operator keep their keys. They apply to the node-configuration controller. The values of volume-autoscaler move:

| volume-autoscaler | system-configuration-operator |
| --- | --- |
| `controllers` (all three on by default) | `controllers`, with `node-configuration` next to them (all four on by default) |
| `config.*` | `storage.*` |
| `config.logLevel`, `config.logFormat` | `logging.level`, `logging.format` |
| `instanceVolumeAutoscalers`, `persistentVolumeClaimAutoscalers` | unchanged |
| `serviceMonitor` | `podMonitor` |
| `service` | removed, the PodMonitor scrapes the pods |
| `image`, `replicaCount`, `serviceAccount`, `resources`, `extraEnv`, and the other pod settings | `storageController.*` |

The environment variable `CONFIG_FILE` is now `STORAGE_CONFIG_FILE`, and `volume-autoscaler unused` is now `system-configuration-storage unused`.

## What to expect

- The agents restart once as a new DaemonSet. The same spec has the same revision, and a node already in line is read and not written.
- Metrics move from port 8081 to 8080. Update scrape configs and alerts that match the old `job`.
- PersistentVolumeClaimAutoscaler status starts empty, so its own cooldown does not remember the last resize. The EBS limit on modifications still applies.
- Log lines of the storage controllers use the JSON shape of the operator, with the event fields under `fields`.

## Conclusion

Save and rewrite the resources, move the IAM role, uninstall the old releases, then install the new one and apply the resources. Metrics, object marks, and cleanup state carry over, while the API groups, the images, and the chart values of volume-autoscaler change.
