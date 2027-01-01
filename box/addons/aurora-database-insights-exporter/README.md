# aurora-database-insights-exporter

[![Maturity](https://img.shields.io/badge/maturity-incubating-black?style=flat-square&logo=semver&logoColor=white)](../README.md#maturity)
[![GitHub Container Registry](https://img.shields.io/badge/ghcr.io-aurora--database--insights--exporter-black?style=flat-square&logo=docker&logoColor=white)](https://github.com/younsl/addons/pkgs/container/aurora-database-insights-exporter)
[![Helm Chart](https://img.shields.io/badge/ghcr.io-charts%2Faurora--database--insights--exporter-black?style=flat-square&logo=helm&logoColor=white)](https://github.com/younsl/addons/pkgs/container/charts%2Faurora-database-insights-exporter)
[![Rust](https://img.shields.io/badge/rust-1.101.0-black?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GitHub license](https://img.shields.io/github/license/younsl/addons?style=flat-square&color=black)](https://github.com/younsl/addons/blob/main/LICENSE)

Prometheus exporter for AWS Aurora MySQL/PostgreSQL [Database Insights](https://docs.aws.amazon.com/AmazonRDS/latest/AuroraUserGuide/USER_PerfInsights.html) (Performance Insights) metrics.

## Overview

Focused on **DB Load analysis**: which wait events cause bottlenecks, which SQL statements consume the most active sessions, and how load distributes across users, hosts, and databases. Unlike generic PI exporters that collect all available OS/DB counters, this exporter is purpose-built for diagnosing Aurora performance issues through DB Load breakdown.

![Architecture](docs/assets/1.png)

## Features

- **Auto-discovery**: Discovers Aurora instances via `rds:DescribeDBInstances`
- **DB Load breakdown**: Wait events, Top SQL, per-user, per-host
- **Exported tags**: AWS tags as Prometheus labels (YACE-style `exported_tags`)
- **Background collection**: Cached metrics, no API calls during scrape
- **Lean PI usage**: One batched `GetResourceMetrics` per instance and a SQL text cache, 3 + N PI calls per cycle
- **Accurate DB Load**: `db_load` from the Performance Insights instance total, not a capped wait event sum
- **Cycle reset**: Dynamic labels reset every collection cycle to prevent cardinality explosion
- **Leader election**: Kubernetes Lease-based, seamless by default
- **K8s native**: Helm chart with ServiceMonitor, IRSA/EKS Pod Identity support

## Documentation

- [Installation](docs/installation.md): Prerequisites (Helm, IAM), chart installation, OCI registry usage
- [Configuration](docs/configuration.md): Config file, CLI flags
- [Collection](docs/collection.md): Collection cycle, PI calls per instance, SQL text cache, stability
- [Metrics](docs/metrics.md): Metric list, label structure, cardinality estimate
- [Comparison](docs/comparison.md): Differences from the [awslabs exporter](https://github.com/awslabs/prometheus-cloudwatch-database-insights-exporter) and [mysqld_exporter](https://github.com/prometheus/mysqld_exporter)
- [Development](docs/development.md): Build targets and AWS Emulator tests

## Development

```bash
make build          # Debug build
make test           # Run tests
make test-emulator  # RDS and Performance Insights tests against a local AWS Emulator
make lint           # Clippy
make coverage       # llvm-cov report
make release        # Release build
```

## Related

- [awslabs/prometheus-cloudwatch-database-insights-exporter](https://github.com/awslabs/prometheus-cloudwatch-database-insights-exporter): AWS official exporter (all PI metrics)
- [qonto/prometheus-rds-exporter](https://github.com/qonto/prometheus-rds-exporter): RDS CloudWatch metrics exporter

## AI Disclosure

The entire codebase of this project was developed with the assistance of [Claude Opus 5.6](https://www.anthropic.com/claude/opus) (High effort).
