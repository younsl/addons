# aws-health-event-notifier

[![Maturity](https://img.shields.io/badge/maturity-incubating-black?style=flat-square&logo=semver&logoColor=white)](../README.md#maturity)
[![GitHub Container Registry](https://img.shields.io/badge/ghcr.io-aws--health--event--notifier-black?style=flat-square&logo=docker&logoColor=white)](https://github.com/younsl/addons/pkgs/container/aws-health-event-notifier)
[![Helm Chart](https://img.shields.io/badge/ghcr.io-charts%2Faws--health--event--notifier-black?style=flat-square&logo=helm&logoColor=white)](https://github.com/younsl/addons/pkgs/container/charts%2Faws-health-event-notifier)
[![Rust](https://img.shields.io/badge/rust-1.101.0-black?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GitHub license](https://img.shields.io/github/license/younsl/addons?style=flat-square&color=black)](https://github.com/younsl/addons/blob/main/LICENSE)

Polls the [AWS Health API](https://docs.aws.amazon.com/health/latest/ug/health-api.html) and posts events to Slack, emitting a [Kubernetes Event](https://kubernetes.io/docs/reference/glossary/?all=true#term-event) alongside each published alarm.

![Architecture](./docs/assets/architecture.svg)

## Features

- **Pull model**: Polls the AWS Health API directly, no EventBridge rule or push endpoint
- **Organization mode**: One release in a delegated administrator account can cover every account in the AWS organization, see [Organization mode](docs/configuration.md#organization-mode)
- **No duplicate posts**: Records every send in a delivery ledger before posting, and suppresses the backlog on first start
- **High availability**: Optional Lease-based leader election, so two or more replicas run without posting the same event twice
- **In-process filtering**: Allow and deny by event type category, service code, region, and `SERVICE/EVENT_TYPE_CODE` pair
- **Scheduled reminders**: Fires reminders at configurable offsets before a scheduled event starts
- **[Kubernetes Events](https://kubernetes.io/docs/reference/kubernetes-api/events/event-v1/)**: Emits a Kubernetes Event per alarm on its own Pod, alongside Slack
- **Interactive send**: The `send` subcommand picks recent events and forwards them on demand
- **Scratch image**: Static musl binary for linux/amd64 and linux/arm64, runs as non-root

## Limitations

- **One account or one organization per release**: Account mode, the default, reads only the AWS account its IAM role belongs to. An account outside the organization needs its own release
- **One Slack channel per release**: Events cannot be routed to a different channel per account
- **Accounts added to a posted event**: In organization mode, an event posts again only when AWS advances its last updated time. AWS does not document whether adding an affected account does so

## Documentation

- [Architecture](docs/architecture.md): pull model, delivery, Kubernetes Events
- [High availability](docs/high-availability.md): enabling leader election and checking roles
- [Configuration](docs/configuration.md): environment variables and defaults
- [IAM permissions](docs/iam.md): AWS policy and support plan requirement
- [Metrics](docs/metrics.md): Prometheus metrics, labels, example queries
- [Development](docs/development.md): make targets and AWS Emulator tests
- [Leader election design](docs/designs/leader-election.md): lease, ledger fencing, delivery retry policy
- [Region filtering design](docs/designs/region-filtering.md): why region is a filter dimension, and its semantics
- [Organization mode design](docs/designs/organization-mode.md): one release across an AWS organization, API constraints, and mode changes

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.6](https://www.anthropic.com/claude/opus) (High effort).
