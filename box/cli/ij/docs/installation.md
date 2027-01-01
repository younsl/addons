# Installation

ij is a single binary that drives the AWS CLI for SSM sessions.

## Prerequisites

| Tool | Version | Needed for |
|------|---------|------------|
| [AWS CLI](https://docs.aws.amazon.com/cli/latest/userguide/getting-started-install.html) | v2 | Starting SSM sessions |
| [Session Manager plugin](https://docs.aws.amazon.com/systems-manager/latest/userguide/session-manager-working-with-install-plugin.html) | 1.2.764.0 or later | Carrying the session data, check with `session-manager-plugin --version` |

AMI cleanup and ASG scaling call the AWS API directly. They need the AWS CLI only to sign in with SSO.

## Prebuilt binary

Binaries for Linux and macOS (amd64, arm64) live in [dist](../dist/), one directory per version with a `SHA256SUMS` file.

```bash
VERSION=0.2.1
OS=$(uname -s | tr '[:upper:]' '[:lower:]')
ARCH=$(uname -m | sed 's/x86_64/amd64/;s/aarch64/arm64/')
curl -fsSL "https://raw.githubusercontent.com/younsl/addons/main/box/cli/ij/dist/${VERSION}/ij-${OS}-${ARCH}.tar.gz" | tar -xz
sudo install -m 0755 ij /usr/local/bin/ij
ij --version
```

A version can be rebuilt under the same number. `ij --version` prints the commit and build date, which tell two builds apart.

## From source

```bash
make install        # ~/.cargo/bin/ij
make install-local  # /usr/local/bin/ij
```

## Next steps

Run `ij init` to write a config file (see [Configuration](configuration.md)), and attach the policy from [IAM permissions](iam.md).

## Conclusion

Install the AWS CLI, the Session Manager plugin, and one binary. Everything else has a default.
