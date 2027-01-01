# system-configuration-operator

[![Maturity](https://img.shields.io/badge/maturity-sandbox-black?style=flat-square&logo=semver&logoColor=white)](../README.md#maturity)
[![Rust](https://img.shields.io/badge/rust-1.101.0-black?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GitHub Container Registry](https://img.shields.io/badge/ghcr.io-system--configuration--operator-black?style=flat-square&logo=docker&logoColor=white)](https://github.com/younsl/addons/pkgs/container/system-configuration-operator)
[![Helm Chart](https://img.shields.io/badge/ghcr.io-charts%2Fsystem--configuration--operator-black?style=flat-square&logo=helm&logoColor=white)](https://github.com/younsl/addons/pkgs/container/charts%2Fsystem-configuration-operator)
[![GitHub license](https://img.shields.io/github/license/younsl/addons?style=flat-square&color=black)](https://github.com/younsl/addons/blob/main/LICENSE)

system-configuration-operator (SCO) is a [Kubernetes operator](https://kubernetes.io/docs/concepts/extend-kubernetes/operator/) for EKS that grows volumes before they fill up and keeps the OS of managed node group nodes in line with custom resources. It replaces node-configuration-operator and volume-autoscaler, see [Migration](docs/migration.md).

## Architecture

Each responsibility runs in its own pods with its own permissions. The storage controller calls the AWS and Kubernetes APIs, and the node controller works through an agent on each node.

<p align="center"><a href="docs/assets/workloads.svg"><img src="docs/assets/workloads.png" alt="Each controller serves its own custom resources" width="760"></a></p>

Components, state, and the path of a change are in [Architecture](docs/architecture.md).

## Features

Node configuration and storage both run by default, and nothing changes until you create a resource. The `controllers` chart value picks the controllers, and RBAC follows it.

### Volume Autoscaling

- **Root volumes**: Grows the EBS volume and filesystem of EC2 instances and EKS nodes over SSM
- **PersistentVolumeClaims**: Grows claims from their usage in Prometheus or Mimir
- **HPA-style API**: Utilization target, step policies, cooldown, and max capacity
- **Protective cordon**: Keeps new pods off a node until its root disk is back under the target
- **Unused volumes**: Reports claims and volumes no workload uses, with opt-in cleanup
- **Notifications**: Alertmanager alerts and Grafana annotations

### Node Configuration

- **Declarative rules**: File mode, login shell, line edit, managed file, and opt-in scripts
- **Drift correction**: Reverts changes on every interval and configures new nodes as they join
- **Safe rollout**: Rolling update with maxUnavailable, cordon, pause, and dry run
- **No remote access**: Works through the host mount, with no SSM, SSH, or AWS permission

## Quick Start

```bash
helm upgrade --install system-configuration-operator \
    oci://ghcr.io/younsl/charts/system-configuration-operator \
    --namespace kube-system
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
```

Root volumes need an [IAM role](docs/storage/installation.md), and claims need `storage.metrics.url`.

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
  maxCapacity: 2Ti
```

More resources are in [examples](examples).

## Documentation

- Operator
  - [Architecture](docs/architecture.md)
  - [Installation](docs/installation.md)
  - [Migration](docs/migration.md)
  - [Security](docs/security.md)
  - [Metrics](docs/metrics.md)
  - [Logs](docs/logs.md)
  - [Development](docs/development.md)
  - [Changelog](CHANGELOG.md)
- Volume Autoscaling
  - [Overview](docs/storage/overview.md)
  - [Installation](docs/storage/installation.md)
  - [Configuration](docs/storage/configuration.md)
- Node Configuration
  - [How it works](docs/how-it-works.md)
  - [Spec](docs/nodeconfiguration-spec.md)
  - [Rollout](docs/rollout.md)
  - [Rules](docs/rules.md)
    - [fileMode](docs/rules/file-mode.md)
    - [loginShell](docs/rules/login-shell.md)
    - [lineEdit](docs/rules/line-edit.md)
    - [file](docs/rules/file.md)
    - [script](docs/rules/script.md)

## License

[Apache License 2.0](../../../LICENSE). The Kubernetes icon is from [CNCF artwork](https://github.com/cncf/artwork) and the AWS icons are from [AWS Architecture Icons](https://aws.amazon.com/architecture/icons/). Both remain trademarks of their owners.

## AI Disclosure

Developed with the assistance of [Claude Opus 5.6](https://www.anthropic.com/claude/opus).
