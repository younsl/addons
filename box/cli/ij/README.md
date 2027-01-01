# ij

[![App version](https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fyounsl%2Faddons%2Fmain%2Fbox%2Fcli%2Fij%2FCargo.toml&query=%24.package.version&prefix=v&label=app%20version&style=flat-square&color=black)](https://github.com/younsl/addons/tree/main/box/cli/ij/dist)
[![Rust](https://img.shields.io/badge/rust-1.101.0-black?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GitHub license](https://img.shields.io/github/license/younsl/addons?style=flat-square&color=black)](https://github.com/younsl/addons/blob/main/LICENSE)

**I**nfra **J**anitor - EC2 operations CLI for SSM connect and AMI cleanup. Scans AWS regions in parallel with fuzzy search. Inspired by [gossm](https://github.com/gjbae1212/gossm).

![ij architecture](./docs/assets/architecture.svg)

`ij` resolves MFA credentials once via STS, scans every region in parallel with EC2 DescribeInstances, lets you pick an instance in a fuzzy-search TUI, then spawns `aws ssm start-session` inside a PTY as a shell or a port-forwarding tunnel.

## Features

- Multi-region parallel scanning (22 AWS regions)
- Fuzzy search with real-time filtering
- Interactive instance selection with state column
- Start/stop EC2 instances from the picker with confirmation modal
- SSH-style escape sequences
- SSM port forwarding (`-L` flag, SSH-style syntax)
- MFA-protected profiles with a single OTP prompt per invocation
- File-based config with `ij init` wizard
- Post-quantum key exchange on every AWS connection, the session itself included

## Usage

Connect to EC2 instances with a simple command.

```bash
ij prod                        # Use AWS profile
ij -r ap-northeast-2 prod      # Specific region (faster)
ij -t Environment=production   # Filter by tag
```

## Port Forwarding

Forward local ports to instances or remote hosts through SSM.

```bash
# Instance port forwarding (localhost:80 -> instance:80)
ij -L 80 prod

# Different local port (localhost:8080 -> instance:80)
ij -L 8080:80 prod

# Remote host forwarding via bastion (localhost:3306 -> rds.example.com:3306)
ij -L rds.example.com:3306 prod

# Custom local port for remote host (localhost:5432 -> rds.example.com:3306)
ij -L 5432:rds.example.com:3306 prod

# Combine with region and tag filters
ij -L 3306:rds.example.com:3306 -r ap-northeast-2 -t Role=bastion prod
```

| Format | Tunnel | SSM Document |
|--------|--------|--------------|
| `80` | localhost:80 → instance:80 | `AWS-StartPortForwardingSession` |
| `8080:80` | localhost:8080 → instance:80 | `AWS-StartPortForwardingSession` |
| `host:3306` | localhost:3306 → host:3306 | `AWS-StartPortForwardingSessionToRemoteHost` |
| `3306:host:3306` | localhost:3306 → host:3306 | `AWS-StartPortForwardingSessionToRemoteHost` |

Press `Ctrl+C` to stop the tunnel.

## Installation

Requires AWS CLI v2 and [Session Manager plugin](https://docs.aws.amazon.com/systems-manager/latest/userguide/session-manager-working-with-install-plugin.html) 1.2.764.0 or later. Check the installed version with `session-manager-plugin --version`.

Prebuilt binaries for Linux and macOS (amd64, arm64) live in [`dist/<version>/`](dist/) with a `SHA256SUMS` file per version.

```bash
VERSION=0.2.0
OS=$(uname -s | tr '[:upper:]' '[:lower:]')
ARCH=$(uname -m | sed 's/x86_64/amd64/;s/aarch64/arm64/')
curl -fsSL "https://raw.githubusercontent.com/younsl/addons/main/box/cli/ij/dist/${VERSION}/ij-${OS}-${ARCH}.tar.gz" | tar -xz
sudo install -m 0755 ij /usr/local/bin/ij
ij --version
```

Or build from source:

```bash
make install
mv ~/.cargo/bin/ij /usr/local/bin/
```

## Configuration

Run `ij init` to create `~/.config/ij/config.yaml` interactively. CLI flags always override file config values.

```bash
ij init
```

## Key Bindings

Navigate and filter instances interactively.

| Key | Action |
|-----|--------|
| `↑/↓` | Move selection |
| `←/→` | Page up/down (10 items) |
| `Page Up/Down` | Page up/down (10 items) |
| `Home/End` | Jump to first/last |
| `Enter` | Connect to selected instance |
| `Ctrl+s` | Stop selected instance (confirm with `y`) |
| `Ctrl+b` | Start (boot) selected instance (confirm with `y`) |
| `Esc` / `Ctrl+c` | Cancel |
| `Backspace` | Delete search character |
| `Ctrl+u` | Clear search query |

When the confirmation modal is open, press `y` / `Enter` to proceed or `n` / `Esc` to cancel.

## Options

CLI flags to customize instance selection.

| Flag | Description |
|------|-------------|
| `--profile`, `-p` | AWS profile name |
| `--region`, `-r` | Limit to single region |
| `--tag-filter`, `-t` | Filter by tag (`Key=Value`) |
| `--forward`, `-L` | Port forwarding spec |
| `--log-level` | Log verbosity (default: `info`) |

## Escape Sequence

SSH-style key sequence for session control when stuck.

| Sequence | Action |
|----------|--------|
| `Enter ~ .` | Force disconnect |

```bash
$ ij prod
# (session unresponsive)
# Press: Enter → ~ → .
Connection closed by escape sequence.
```

## Profile Resolution

AWS profile is resolved in priority order.

1. `--profile` flag (highest)
2. Positional argument (`ij prod`)
3. `AWS_PROFILE` env variable
4. Default profile (lowest)

## MFA Profiles

Profiles with `mfa_serial` in `~/.aws/config` are detected automatically. `ij`
prompts for an OTP once per invocation, performs an STS `AssumeRole` using the
source profile's credentials, and reuses the resulting temporary credentials
for both region scanning and the spawned `aws ssm start-session` (passed via
`AWS_ACCESS_KEY_ID` / `AWS_SECRET_ACCESS_KEY` / `AWS_SESSION_TOKEN`), so the
AWS CLI does not re-prompt for the OTP.

```ini
[profile prod]
region = ap-northeast-2
role_arn = arn:aws:iam::123456789012:role/admin
source_profile = default
mfa_serial = arn:aws:iam::123456789012:mfa/your-device
```

Profiles without `mfa_serial` continue to use the standard provider chain
unchanged. Credentials are cached in-memory only, a fresh `ij` invocation
prompts again.

## Post-Quantum TLS

> Available since app version 0.2.0.

Every AWS connection offers the X25519MLKEM768 hybrid key exchange first and falls back to a classical group when the other side lacks it. This covers the API calls of ij and the AWS CLI, and the session data that session-manager-plugin carries for shells and port forwarding.

The plugin ships with the hybrid turned off, so ij starts it with `GODEBUG=tlsmlkem=1`, appended to any `GODEBUG` you already set. Running `aws ssm start-session` directly does not get this.

## Requirements

IAM permissions needed for ij to work.

**User/Role:**
- `ec2:DescribeInstances`
- `ec2:StartInstances` (for start from picker)
- `ec2:StopInstances` (for stop from picker)
- `ssm:StartSession`
- `ssmmessages:OpenDataChannel`

From May 28, 2027, AWS rejects sessions from a caller without `ssmmessages:OpenDataChannel` or with a Session Manager plugin older than 1.2.764.0. Service control policies, permission boundaries, and the VPC endpoint policy for ssmmessages must allow the action too if they restrict Session Manager. To limit callers to their own sessions, see the [AWS policy examples](https://docs.aws.amazon.com/systems-manager/latest/userguide/getting-started-restrict-access-examples.html).

**EC2 Instance:** `AmazonSSMManagedInstanceCore` policy attached.

<details>
<summary>IAM Policy example</summary>

```json
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Sid": "AllowDescribeInstances",
      "Effect": "Allow",
      "Action": "ec2:DescribeInstances",
      "Resource": "*"
    },
    {
      "Sid": "AllowStartStopInstances",
      "Effect": "Allow",
      "Action": [
        "ec2:StartInstances",
        "ec2:StopInstances"
      ],
      "Resource": "arn:aws:ec2:*:123456789012:instance/*"
    },
    {
      "Sid": "AllowSSMStartSession",
      "Effect": "Allow",
      "Action": "ssm:StartSession",
      "Resource": [
        "arn:aws:ec2:*:123456789012:instance/*",
        "arn:aws:ssm:*::document/AWS-StartInteractiveCommand",
        "arn:aws:ssm:*::document/AWS-StartPortForwardingSession",
        "arn:aws:ssm:*::document/AWS-StartPortForwardingSessionToRemoteHost"
      ]
    },
    {
      "Sid": "AllowOpenDataChannel",
      "Effect": "Allow",
      "Action": "ssmmessages:OpenDataChannel",
      "Resource": "arn:aws:ssm:*:*:session/*"
    }
  ]
}
```

</details>

## License

This project is licensed under the Apache License 2.0. See the [LICENSE](../../../LICENSE) file for details.

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.6](https://www.anthropic.com/claude/opus) (High effort).
