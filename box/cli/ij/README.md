# ij

[![App version](https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fyounsl%2Faddons%2Fmain%2Fbox%2Fcli%2Fij%2FCargo.toml&query=%24.package.version&prefix=v&label=app%20version&style=flat-square&color=black)](https://github.com/younsl/addons/tree/main/box/cli/ij/dist)
[![Rust](https://img.shields.io/badge/rust-1.101.0-black?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GitHub license](https://img.shields.io/github/license/younsl/addons?style=flat-square&color=black)](https://github.com/younsl/addons/blob/main/LICENSE)

**I**nfra **J**anitor is an EC2 operations CLI. It scans AWS regions in parallel and lets you connect to instances over SSM, forward ports, clean up unused AMIs, and scale Auto Scaling groups from one terminal UI. Inspired by [gossm](https://github.com/gjbae1212/gossm).

![ij architecture](./docs/assets/architecture.svg)

## Quick start

[Install](docs/installation.md) the binary, the AWS CLI v2, and the Session Manager plugin, then:

```bash
ij init                          # write a config file
ij prod                          # pick an instance and open a shell
ij -L 8080:80 prod               # forward a port
ij ami-cleanup --profile prod    # find unused AMIs
```

## Documentation

- [Installation](docs/installation.md): prerequisites, prebuilt binaries, and building from source
- [EC2 connect](docs/ec2-connect.md): the instance picker, key bindings, and the escape sequence
- [Port forwarding](docs/port-forwarding.md): tunnels to an instance or to a host behind it
- [AMI cleanup](docs/ami-cleanup.md): what counts as unused, and deleting AMIs with their snapshots
- [ASG scaling](docs/asg-scaling.md): changing the capacity of many groups at once
- [Authentication](docs/authentication.md): profiles, SSO, and MFA
- [Configuration](docs/configuration.md): flags, environment variables, and the config file
- [IAM permissions](docs/iam.md): actions per feature and a policy example
- [Post-quantum TLS](docs/post-quantum-tls.md): which connections are protected, and how
- [Development](docs/development.md): make targets and releasing
- [Changelog](CHANGELOG.md)

## License

This project is licensed under the Apache License 2.0. See the [LICENSE](../../../LICENSE) file for details.

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.6](https://www.anthropic.com/claude/opus) (High effort).
