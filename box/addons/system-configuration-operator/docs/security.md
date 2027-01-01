# Security

<p align="center"><a href="assets/permissions.svg"><img src="assets/permissions.png" alt="Each workload holds only the permissions its job needs" width="760"></a></p>

## What the agent can do

The agent can write the whole host filesystem, so it is as sensitive as node root.

| Setting | Value |
| --- | --- |
| User | root (uid 0), not privileged, no privilege escalation |
| Capabilities | `CHOWN`, `DAC_OVERRIDE`, `FOWNER`, everything else dropped |
| Container | Read-only root filesystem, seccomp `RuntimeDefault` |
| Host access | hostPath `/` at `/host`, no hostPID, hostNetwork, or hostIPC |
| API access | Read NodeConfigurationBindings, write their status. No AWS |

## With scripts allowed

`agent.allowScripts` makes the agent a privileged container in the host PID namespace. Leave it off unless a rule needs it.

## What a resource author can do

- **NodeConfiguration**: whoever can create or update one can write any file on every selected node, including `/etc/sudoers` and `/etc/ssh`. Grant it as narrowly as cluster-admin.
- **NodeConfigurationBinding**: write access is the same power, and only the controller needs it.
- **Agent template ConfigMap**: whoever can edit it decides what the agent pods run.

In the release namespace the node controller can read that one ConfigMap, create DaemonSets, and patch or delete the agent's. It can delete the agent's PodMonitor, and with `agent.podMonitor.enabled` also create PodMonitors and patch the agent's. It can patch every Node, for the cordon option.

## With storage controllers enabled

Granted only when `controllers` names them.

- **AWS**: The IAM role can modify EBS volumes and run shell scripts as root on instances over SSM. Narrow it with a tag condition, see [IAM](storage/installation.md#iam).
- **Autoscaler authors**: Anyone who can create an InstanceVolumeAutoscaler can grow any root volume the role reaches, see [Who can create an autoscaler](storage/instance-volume-autoscaler.md#who-can-create-an-autoscaler).
- **Deletion**: PersistentVolumeClaims only, and only with `storage.orphanPvcCleanup.enabled`. Never a volume itself.
- **Separate identity**: The chart refuses a ServiceAccount shared with the node controller. Whoever can create pods in the release namespace can use either, so keep that right narrow.

## Paths other accounts can write to

A link that another account owns fails the rule. A race on a parent directory that the account can rename is not closed. Prefer root-owned paths, and treat rules under a home directory as best effort.

## Post-quantum TLS

Every HTTPS connection the three components open offers the hybrid key exchange `X25519MLKEM768` first in TLS 1.3. No setting turns it off. A server without it picks a classical group from the same offer, so the connection still works.

| Connection | Component |
| --- | --- |
| Kubernetes API | All |
| AWS APIs (EC2, SSM, and the credential calls) | Storage controller |
| Prometheus, Alertmanager, and Grafana, when their URL is `https` | Storage controller |

The server decides the result, so the load balancer or gateway in front of it must support the hybrid too. Check one with `curl -sSko /dev/null --tlsv1.3 --curves X25519MLKEM768 https://<host>`, where exit code 35 means that it stays classical. The health and metrics port serves plain HTTP inside the cluster.

The `Starting <name>` log line shows the preferred group as `tls_key_exchange`.

## What the operator does not do

- The agent runs no host command unless `agent.allowScripts` is on, and follows no link out of the host mount.
- Node configuration never selects a Karpenter node.

## Conclusion

Treat write access to these resources as node root, and narrow the IAM role.
