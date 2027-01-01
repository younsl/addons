# Migration

Moves node-configuration-operator and volume-autoscaler to a new release. It is not an upgrade in place.

| Before | After (only `apiVersion` changes in the resources) |
| --- | --- |
| `node.node-configuration-operator.sh` | `node.system-configuration-operator.sh` |
| `storage.volume-autoscaler.sh` | `storage.system-configuration-operator.sh` |
| Images node-configuration-operator, node-configuration-agent, volume-autoscaler | system-configuration-operator, system-configuration-agent, system-configuration-storage |

## What stays the same

- Metric names, the `volume-autoscaler.sh/*` annotations, and `node-configuration-operator.sh/cordoned-by`.
- Orphan PVC cleanup state. The ConfigMap `volume-autoscaler-orphan-pvc` is read again in the same namespace. If the old release had another name, set `storage.orphanPvcCleanup.stateConfigMap` to its ConfigMap. Without the state, every clock starts over and deletions only move later.

## Before you start

- Old and new controllers do not exclude each other, so never run both.
- Let a rollout finish, so that no node is left cordoned.
- Between the releases nothing reverts drift or grows a volume.

## Steps

<p align="center"><a href="assets/migration.svg"><img src="assets/migration.png" alt="Uninstall the old releases before the new one starts" width="760"></a></p>

1. Save the resources and rewrite their group.

```bash
kubectl get nodeconfigurations.node.node-configuration-operator.sh -o yaml > node.yaml
kubectl get instancevolumeautoscalers.storage.volume-autoscaler.sh -o yaml > iva.yaml
kubectl get persistentvolumeclaimautoscalers.storage.volume-autoscaler.sh -A -o yaml > pvca.yaml
sed -i.bak -e 's/node\.node-configuration-operator\.sh/node.system-configuration-operator.sh/' -e 's/storage\.volume-autoscaler\.sh/storage.system-configuration-operator.sh/' node.yaml iva.yaml pvca.yaml
```

2. Map the values of both charts with the table below.
3. Associate the IAM role of volume-autoscaler with the ServiceAccount `system-configuration-operator-storage` (default name), through EKS Pod Identity or the IRSA trust policy.
4. Uninstall both old releases. Their CRDs and resources stay while `crds.keep` is true.
5. Install the new chart, and apply the saved files right away unless the chart values render the resources.
6. Check `kubectl get nc,iva` and `kubectl get pvca -A`, then delete the old CRDs by hand. Deleting a CRD deletes every resource of it.

## Values

Every key of node-configuration-operator stays, and so do `instanceVolumeAutoscalers` and `persistentVolumeClaimAutoscalers`. These move:

| volume-autoscaler | system-configuration-operator |
| --- | --- |
| `controllers` | the same, with `node-configuration` added |
| `config.*` | `storage.*` |
| `config.logLevel`, `config.logFormat` | `logging.level`, `logging.format` |
| `serviceMonitor` | `podMonitor` |
| `service` | removed |
| `image`, `replicaCount`, `serviceAccount`, and the other pod settings | `storageController.*` |
| `CONFIG_FILE` (environment) | `STORAGE_CONFIG_FILE` |
| `volume-autoscaler unused` (CLI) | `system-configuration-storage unused` |

## What to expect

- Metrics move from port 8081 to 8080. Update scrape configs and alerts that match the old `job`.
- PersistentVolumeClaimAutoscaler status starts empty, so its cooldown forgets the last resize. The EBS limit still applies.

## Conclusion

Save, uninstall, install, then apply, and delete the old CRDs last.
