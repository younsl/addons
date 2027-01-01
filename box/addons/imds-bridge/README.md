# imds-bridge

[![Maturity](https://img.shields.io/badge/maturity-sandbox-black?style=flat-square&logo=semver&logoColor=white)](../README.md#maturity)
[![Container](https://img.shields.io/badge/ghcr.io-imds--bridge-black?style=flat-square&logo=docker&logoColor=white)](https://github.com/younsl/addons/pkgs/container/imds-bridge)
[![Rust](https://img.shields.io/badge/rust-1.101.0-black?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![License](https://img.shields.io/github/license/younsl/addons?style=flat-square&color=black)](https://github.com/younsl/addons/blob/main/LICENSE)

A [sidecar container](https://kubernetes.io/docs/concepts/workloads/pods/sidecar-containers/) that serves [EKS Pod Identity](https://docs.aws.amazon.com/eks/latest/userguide/pod-identities.html) credentials through an [EC2 instance metadata](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/ec2-instance-metadata.html) endpoint on loopback. It removes static access keys from applications whose AWS credential chain is hardcoded to static keys, environment variables, the shared credentials file, and the instance role.

> [!WARNING]
> imds-bridge is a temporary workaround. It will be removed once [Harbor](https://goharbor.io/) supports EKS Pod Identity natively, tracked in [goharbor/harbor#24519](https://github.com/goharbor/harbor/issues/24519).

![imds-bridge architecture](docs/assets/architecture.svg)

## Features

- **[No static keys](docs/architecture.md#why)**: Applications that ignore EKS Pod Identity get the pod role through the instance role provider they already have
- **[No application change](docs/usage.md#sidecar)**: One environment variable points the application at the sidecar
- **[No data path](docs/architecture.md#how-it-works)**: Only credentials pass through the sidecar, and the application calls AWS directly
- **[Background refresh](docs/architecture.md#how-it-works)**: Credentials are fetched every 60 seconds by default and reported as expiring five minutes early, so clients rotate in time
- **[No node role fallback](docs/usage.md#failure-behavior)**: When the sidecar is down, the application gets no credentials instead of the node role
- **[IMDSv2 only](docs/endpoints.md#instance-metadata-listener)**: Requests without a session token are rejected, and only the paths an instance role provider needs are served
- **[Loopback only](docs/security.md#guarantees)**: Credentials stay inside the pod network namespace, and neither credentials nor tokens are logged
- **[Observability](docs/metrics.md)**: Health, readiness, and Prometheus metrics on a separate listener
- **Small footprint**: Static binary on a scratch image for linux/amd64 and linux/arm64, runs as non-root

## Usage

Run imds-bridge as a [native sidecar](https://kubernetes.io/docs/concepts/workloads/pods/sidecar-containers/) and set one environment variable on the application container. See [example-pod.yaml](example-pod.yaml) for a full Pod.

```yaml
env:
  - name: AWS_EC2_METADATA_SERVICE_ENDPOINT
    value: http://127.0.0.1:1338
```

## Documentation

- [Architecture](docs/architecture.md): why the sidecar exists, how it works, and what it leaves out
- [Usage](docs/usage.md): pod setup, requirements, and failure behavior
- [Configuration](docs/configuration.md): flags and environment variables
- [Endpoints](docs/endpoints.md): instance metadata and admin paths
- [Metrics](docs/metrics.md): Prometheus metrics
- [Security](docs/security.md): where credentials and tokens can go
- [Development](docs/development.md): build targets and the Harbor registry simulation against AWS Emulator
- [Releasing](docs/releasing.md): release pipeline

## License

This project is licensed under the Apache License 2.0. See the [LICENSE](../../../LICENSE) file for details.
