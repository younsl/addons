# system-configuration-operator

[![Rust](https://img.shields.io/badge/rust-1.101.0-black?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GitHub Container Registry](https://img.shields.io/badge/ghcr.io-system--configuration--operator-black?style=flat-square&logo=docker&logoColor=white)](https://github.com/younsl/addons/pkgs/container/system-configuration-operator)
[![Helm Chart](https://img.shields.io/badge/ghcr.io-charts%2Fsystem--configuration--operator-black?style=flat-square&logo=helm&logoColor=white)](https://github.com/younsl/addons/pkgs/container/charts%2Fsystem-configuration-operator)
[![GitHub license](https://img.shields.io/github/license/younsl/addons?style=flat-square&color=black)](https://github.com/younsl/addons/blob/main/LICENSE)

system-configuration-operator (SCO) is a [Kubernetes operator](https://kubernetes.io/docs/concepts/extend-kubernetes/operator/) that keeps the systems under an EKS cluster in line with [custom resources](https://kubernetes.io/docs/concepts/extend-kubernetes/api-extension/custom-resources/). It configures the OS of managed node group nodes, and grows root volumes and PersistentVolumeClaims before they fill up.

It replaces node-configuration-operator and volume-autoscaler. See [Migration](docs/migration.md) to move from either one.

| API group | Resources | Purpose |
| --- | --- | --- |
| `node.system-configuration-operator.sh` | NodeConfiguration, NodeConfigurationBinding | Configure nodes as they join and revert drift |
| `storage.system-configuration-operator.sh` | InstanceVolumeAutoscaler, PersistentVolumeClaimAutoscaler | Grow EC2 root volumes and PersistentVolumeClaims |

## Architecture

Every controller runs in one Deployment in the release namespace, and the `controllers` chart value names the ones to run. For node configuration the agent is a DaemonSet the controller creates there, each from its own image. NodeConfiguration and NodeConfigurationBinding are cluster-scoped, and a binding is the only thing the two roles share. The storage controllers need no agent: they call the EC2, SSM, and Kubernetes APIs. The details are in [How it works](docs/how-it-works.md) and [Storage controllers](docs/storage/overview.md).

<p align="center"><img src="docs/assets/kubernetes-architecture.png" alt="system-configuration-operator on Kubernetes" width="760"></p>

Diagram source: [kubernetes-architecture.svg](docs/assets/kubernetes-architecture.svg)

## Features

Every controller runs in one Deployment with leader election through a Lease, so extra replicas stand by. Only node configuration runs by default, and RBAC follows the controllers that are enabled.

### Volume Autoscaling

- **Root volumes**: Grows the EBS root volume and the filesystem of EC2 instances and EKS nodes in place over SSM
- **PersistentVolumeClaims**: Grows one claim or every claim of a StatefulSet from its usage in Prometheus or Mimir
- **HPA-style API**: Utilization target, step policies, cooldown, and max capacity per autoscaler, with conditions and Events
- **Protective cordon**: Keeps new pods off a node whose root disk crossed the target until it is back under
- **Throughput recommendations**: Optional gp3 throughput advice for nodes, applied together with a volume growth
- **Unused volumes**: Reports claims and volumes no workload uses, with an opt-in cleanup of orphan claims
- **Notifications**: Alertmanager alerts and Grafana annotations for every resize

### Node Configuration

- **Declarative rules**: Named rules with one action each (file mode, login shell, line edit, or managed file), run in list order
- **Script escape hatch**: An opt-in script action for what the declarative actions cannot express, such as reloading a service
- **Drift correction**: Continuous reconcile on every interval, with no write on a node already in line
- **Rollout strategy**: Deployment-style rollout per NodeConfiguration, with rolling update (maxUnavailable, minReadySeconds, pause, progress deadline) and OnDelete
- **Cordon on update**: Optional cordon of a node while it moves to a new revision, recorded as Cordon and Uncordon events on the Node
- **Node-bound bindings**: Bindings that live and die with their node, like a Karpenter NodeClaim
- **Host access**: Direct access to the node OS through the host root mount, with no SSM, SSH, or AWS permission
- **Single agent per node**: One agent pod per node applies every NodeConfiguration. The controller creates the agent DaemonSet with the node affinity of the targets, on managed node groups only and never on Karpenter nodes
- **Ordered groups**: Groups that apply several NodeConfigurations on a node in priority order
- **Dry run**: Reports the drift without writing to the node
- **Failure containment**: A failed rule stops the rollout on that node instead of spreading
- **Failure policy**: One per rule, Fail (default) for rules that must succeed, Ignore for optional ones
- **Metrics**: Prometheus metrics on both roles, with an optional PodMonitor for the agents that the controller creates and removes with them
- **Status aggregation**: Failed nodes, per-rule counts across nodes, and the reason for each node that is not configured, all in the status

## Quick Start

The recommended installation method is the [Helm chart](https://helm.sh/docs/topics/charts/), distributed as an [OCI artifact](https://helm.sh/docs/topics/registries/) on GitHub Container Registry. The same command installs the release and upgrades it later.

```bash
helm upgrade --install system-configuration-operator oci://ghcr.io/younsl/charts/system-configuration-operator --namespace kube-system
```

```yaml
apiVersion: node.system-configuration-operator.sh/v1alpha1
kind: NodeConfiguration
metadata:
  name: os-hardening
spec:
  rules:
    - name: restrict-su
      fileMode:
        paths: [/usr/bin/su]
        mode: "4750"
    - name: deny-root-login
      lineEdit:
        path: /etc/ssh/sshd_config
        pattern: '^#?PermitRootLogin .*'
        replacement: PermitRootLogin no
```

```console
$ kubectl get nodeconfigurations
NAME           DESIRED   UPDATED   CONFIGURED   FAILED   READY   ROLLOUT           AGE
os-hardening   6         6         6            0        True    RolloutComplete   2m
```

The storage controllers are off by default. Turn them on with the chart values, after creating the [IAM role](docs/storage/installation.md) the instance volume autoscaler needs.

```yaml
controllers:
  - node-configuration
  - instance-volume-autoscaler
storage:
  region: ap-northeast-2
```

```yaml
apiVersion: storage.system-configuration-operator.sh/v1alpha1
kind: InstanceVolumeAutoscaler
metadata:
  name: database
spec:
  scaleTargetRef:
    kind: TagSelector
    tags:
      Role: database
      Env: prod
  maxCapacity: 2Ti
  metrics:
    - type: Resource
      resource:
        name: storage
        target:
          type: Utilization
          averageUtilization: 70
  behavior:
    scaleUp:
      selectPolicy: Max
      cooldownDuration: 6h30m
      policies:
        - type: Percent
          value: 20
        - type: GiB
          value: 50
  alertEnabled: true
```

A complete hardening baseline is in [examples/os-hardening.yaml](examples/os-hardening.yaml), and the same baseline split into an ordered group is in [examples/os-vulnerability-hardening.yaml](examples/os-vulnerability-hardening.yaml). Every autoscaler example is in [examples/storage](examples/storage).

## Documentation

- [How it works](docs/how-it-works.md): controller, agent, host access, and status
- [Rollout](docs/rollout.md): revisions, strategy, pause, and a stalled rollout
- [NodeConfiguration spec](docs/nodeconfiguration-spec.md): every field of the resource
- [Rules](docs/rules.md): every rule action and its fields
- [Storage controllers](docs/storage/overview.md): root volumes, claims, and unused volumes, with links to every storage page
- [Installation](docs/installation.md): chart values, controllers, namespace requirements, and RBAC
- [Migration](docs/migration.md): moving from node-configuration-operator and volume-autoscaler
- [Security](docs/security.md): agent privileges and what a resource author can do
- [Metrics](docs/metrics.md): Prometheus metrics and alert rules
- [Development](docs/development.md): build, test, and release
- [Changelog](CHANGELOG.md): notable changes by image version

## License

This project is licensed under the Apache License 2.0. See the [LICENSE](../../../LICENSE) file for details.

The diagrams include the Kubernetes icon from [CNCF artwork](https://github.com/cncf/artwork), which remains a trademark of its owner.

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.6](https://www.anthropic.com/claude/opus).
