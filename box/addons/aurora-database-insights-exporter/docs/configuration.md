# Configuration

aurora-database-insights-exporter is configured via a YAML file. By default, it reads `/etc/adie/config.yaml`. Override with `--config <path>`.

## Config file

```yaml
server:
  listen_address: "0.0.0.0:9090"

aws:
  region: "ap-northeast-2"

discovery:
  interval_seconds: 300
  exported_tags:
    - Team
    - Environment
  include:
    identifier: ["^prod-"]
  exclude:
    identifier: ["-test$"]

collection:
  interval_seconds: 60
  top_sql_limit: 10
  sql_text_mode: tokenized
  top_host_limit: 20

logging:
  level: "info"
  format: "json"
```

## SQL text mode

> Available since app version 0.3.0.

`collection.sql_text_mode` (chart value `config.collection.sqlTextMode`) decides which SQL text becomes a metric label. An actual statement carries its literal values, such as `WHERE id = 12345`, so personal data in a query ends up in Prometheus and its long-term storage.

| Mode | `sql_tokenized_info` | `sql_info` | `GetDimensionKeyDetails` calls |
| --- | --- | --- | --- |
| `full` | Exported | Exported, literal values included | One per uncached statement |
| `tokenized` (default) | Exported | Not exported | None |
| `none` | Not exported | Not exported | None |

- Every mode exports `db_load_by_sql` and `db_load_by_sql_tokenized`, which carry ids and no text.
- The tokenized text is exported as Performance Insights returns it. The exporter does no masking of its own, so use `none` if no SQL may leave the database.
- Any other value stops the exporter at startup.
- Changing the mode does not delete series already stored in Prometheus.

## CLI flags

CLI flags override config file values.

| Flag | Env | Default | Description |
|------|-----|---------|-------------|
| `-c, --config` | `ADIE_CONFIG` | `/etc/adie/config.yaml` | Config file path |
| `-p, --port` | `ADIE_PORT` | - | Listen port override |
| `--region` | `ADIE_AWS_REGION` | - | AWS region override |
| `--log-level` | `ADIE_LOG_LEVEL` | - | Log level override |
| `--log-format` | `ADIE_LOG_FORMAT` | - | Log format override (json/text) |

## Run locally

```bash
adie --config config.example.yaml --log-format text --log-level debug
```

## IAM permissions

The exporter role needs `rds:DescribeDBInstances` and the Performance Insights read actions, plus KMS access when Performance Insights uses a customer managed key. See [IAM prerequisites](installation.md#iam) for the policy of each case.
