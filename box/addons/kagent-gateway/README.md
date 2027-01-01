# kagent-gateway

[![Maturity](https://img.shields.io/badge/maturity-incubating-black?style=flat-square&logo=semver&logoColor=white)](../README.md#maturity)
[![GitHub Container Registry](https://img.shields.io/badge/ghcr.io-kagent--gateway-black?style=flat-square&logo=docker&logoColor=white)](https://github.com/younsl/addons/pkgs/container/kagent-gateway)
[![Helm Chart](https://img.shields.io/badge/ghcr.io-charts%2Fkagent--gateway-black?style=flat-square&logo=helm&logoColor=white)](https://github.com/younsl/addons/pkgs/container/charts%2Fkagent-gateway)
[![Rust](https://img.shields.io/badge/rust-1.101.0-black?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GitHub license](https://img.shields.io/github/license/younsl/addons?style=flat-square&color=black)](https://github.com/younsl/addons/blob/main/LICENSE)

Receives Alertmanager webhooks, asks a [kagent](https://kagent.dev) agent to investigate each alert over A2A, and replies with the analysis in the alert's Slack thread. Mentioning the bot inside a thread runs the agent again and answers there. Built with Rust 1.101.0 as a static musl binary on a scratch image.

![kagent-gateway architecture](docs/assets/architecture.svg)

## Features

- **[Threaded analysis](docs/how-it-works.md#alert-flow)**: Replies under the alert Alertmanager already posted, matched on the alert fingerprint, or publishes the alert itself in post mode
- **[Mention invocation](docs/mention-invocation.md)**: Mentioning the bot inside a thread runs the agent again, with one A2A session kept per thread
- **[Live status](docs/designs/slack-status-indicator.md)**: Slack's typing indicator shows the agent's progress and the tool it is running
- **[Native tables](docs/agent-expectations.md)**: A markdown table in the answer renders as a Slack table
- **[Policy routing](docs/access-policy.md)**: AgentAccessPolicy objects route channels and alert labels to agents, like Gateway API routes, and decide who may invoke them
- **[Weighted rollout](docs/access-policy.md#weights)**: Weights split new threads across Agent versions
- **[Side by side answers](docs/access-policy.md#answering-with-every-agent)**: Several Agents answer the same mention or alert in one thread, for example to compare models
- **[Cost bounds](docs/configuration.md#analysis-policy)**: Severity filter, group deduplication, concurrency limits, and task cancellation on deadline
- **[Observability](docs/metrics.md)**: Prometheus metrics for every stage, plus ServiceMonitor and PrometheusRule in the chart
- **Small footprint**: Static musl binary on a scratch image, with outbound Socket Mode only and no inbound Slack endpoint

## Install

Create a Secret holding the Slack tokens first (see [Installation](docs/installation.md#slack-secret)), then install the chart:

```bash
helm install kagent-gateway \
  oci://ghcr.io/younsl/charts/kagent-gateway \
  --namespace kagent \
  --set slack.defaultChannel=alerts-test \
  --set slack.existingSecret=kagent-gateway-slack
```

## Documentation

- [How it works](docs/how-it-works.md): the alert flow, the reply footer, and how the prompt is assembled
- [Installation](docs/installation.md): Slack Secret, chart install, and what to enable next
- [Slack app](docs/slack-app.md): tokens, bot scopes, Socket Mode, and channel membership
- [Alertmanager](docs/alertmanager.md): receiver configuration for each parent mode
- [Configuration](docs/configuration.md): every environment variable and its default
- [Mention invocation](docs/mention-invocation.md): asking the agent with a bot mention inside a thread
- [Agent access policy](docs/access-policy.md): routing channels and alerts to agents, and who may ask them
- [Agent expectations](docs/agent-expectations.md): what an agent receives and how it should reply
- [Metrics](docs/metrics.md): Prometheus metrics, example queries, and alerting hints
- [Development](docs/development.md): local run, alert replay, and make targets

Design records:

- [Slack mention invocation](docs/designs/slack-mention-invocation.md)
- [Agent access policy](docs/designs/agent-access-policy.md)
- [Slack status indicator](docs/designs/slack-status-indicator.md)

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.6](https://www.anthropic.com/claude/opus) (High effort).
