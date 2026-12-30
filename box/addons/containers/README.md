# containers

Standalone container images with no Helm chart of their own, published at `ghcr.io/younsl/{name}`. Each one runs inside a pod that another chart or controller owns.

## Containers

| Container | Base | Description |
|-----------|------|-------------|
| [imds-bridge](./imds-bridge) | `scratch` | Sidecar that serves EKS Pod Identity credentials through an EC2 instance metadata endpoint on loopback. |
| [jenkins-inbound-agent](./jenkins-inbound-agent) | `jenkins/inbound-agent` | Jenkins inbound agent with sshpass, AWS CLI v2, and Amazon Corretto 11, 17, and 21. |

## Pull

Use [crane](https://github.com/google/go-containerregistry/blob/main/cmd/crane/README.md) to discover available versions:

```bash
crane ls ghcr.io/younsl/{name}
```

Every image is built for `linux/amd64` and `linux/arm64`:

```bash
docker pull ghcr.io/younsl/{name}:{version}
```

## Release

An image is released on push to `main` when the `org.opencontainers.image.version` label in its Dockerfile changes. The release is skipped if that version already exists in the registry.

## License

Apache License 2.0. See [LICENSE](../../../LICENSE).

## AI Disclosure

Developed with [Claude Opus 5.5](https://www.anthropic.com/claude/opus).
