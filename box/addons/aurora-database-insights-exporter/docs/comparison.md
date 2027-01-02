# Comparison

How aurora-database-insights-exporter differs from two related Prometheus exporters.

- [awslabs exporter](https://github.com/awslabs/prometheus-cloudwatch-database-insights-exporter) reads the same Performance Insights API.
- [mysqld_exporter](https://github.com/prometheus/mysqld_exporter) reads the MySQL server directly.

## awslabs exporter

[prometheus-cloudwatch-database-insights-exporter](https://github.com/awslabs/prometheus-cloudwatch-database-insights-exporter) is the AWS exporter for the same Performance Insights API. The two overlap on DB Load and differ in how far they break it down. This section is based on the documentation and source of v0.10.0-beta, reviewed on 2026-12-31 (Thu).

### Feature coverage

| | aurora-database-insights-exporter | [awslabs exporter](https://github.com/awslabs/prometheus-cloudwatch-database-insights-exporter) |
|---|---|---|
| Engines | Aurora MySQL, Aurora PostgreSQL | Aurora and RDS engines |
| DB Load breakdown | Wait event, SQL, user, host, and database together | One dimension group per metric |
| SQL text | Tokenized pattern, full statement opt-in | Up to 500 bytes |
| Per-SQL calls, latency, and rows | O (Aurora PostgreSQL) | - |
| OS and DB counters | - | O (`os.*`, `db.*`) |
| AWS tags as metric labels | O | - (instance filter only) |
| Cross-account access | - | O (`sts:AssumeRole`) |
| Collection timing | Background cycle, cached | On scrape, with a TTL cache |
| Leader election | O | - |
| Helm chart | O | O |
| Published container image | O | - (build from the Dockerfile) |

### One dimension group per metric

The [awslabs exporter](https://github.com/awslabs/prometheus-cloudwatch-database-insights-exporter) applies the first dimension rule that matches a metric name. A single deployment can break `db.load.avg` down by wait event or by SQL, but not both. Covering every breakdown of this exporter takes one deployment per dimension group.

### When to use which

| Scenario | Recommended tool |
|----------|-----------------|
| DB Load by wait event, SQL, user, host, and database in one place | aurora-database-insights-exporter |
| Full SQL text (opt-in) or per-SQL latency on Aurora PostgreSQL | aurora-database-insights-exporter |
| Team or service labels taken from AWS tags | aurora-database-insights-exporter |
| OS and DB counters from Performance Insights | [awslabs exporter](https://github.com/awslabs/prometheus-cloudwatch-database-insights-exporter) |
| RDS engines other than Aurora | [awslabs exporter](https://github.com/awslabs/prometheus-cloudwatch-database-insights-exporter) |
| Instances in another AWS account | [awslabs exporter](https://github.com/awslabs/prometheus-cloudwatch-database-insights-exporter) |

## mysqld_exporter

aurora-database-insights-exporter and [mysqld_exporter](https://github.com/prometheus/mysqld_exporter) are complementary tools with no metric overlap. They collect data from fundamentally different sources.

### Data source

| | aurora-database-insights-exporter | [mysqld_exporter](https://github.com/prometheus/mysqld_exporter) |
|---|---|---|
| Data source | AWS Performance Insights API (HTTPS) | MySQL server (SQL queries via port 3306) |
| Protocol | AWS SDK over HTTPS | MySQL protocol |
| Authentication | IAM (IRSA / EKS Pod Identity) | MySQL user/password |
| Perspective | "What is causing load and who is waiting" | "What is the internal state of MySQL" |

### Metric coverage

| Metric area | aurora-database-insights-exporter | [mysqld_exporter](https://github.com/prometheus/mysqld_exporter) |
|-------------|---|---|
| DB Load (AAS) | O | - |
| Wait events (CPU, IO, Lock) | O | - |
| Top SQL by load | O | - |
| Load by client host | O | - |
| Load by database user | O | - |
| Load by database schema | O | - |
| Connections | - | O (`mysql_global_status_threads_connected`) |
| QPS / Queries | - | O (`mysql_global_status_queries`) |
| InnoDB buffer pool | - | O (`mysql_global_status_innodb_buffer_pool_*`) |
| Replication lag | - | O (`mysql_slave_status_seconds_behind_master`) |
| Table locks | - | O (`mysql_global_status_table_locks_*`) |
| Slow queries | - | O (`mysql_global_status_slow_queries`) |
| Process list | - | O (`mysql_info_schema_processlist_*`) |

### When to use which

| Scenario | Recommended tool |
|----------|-----------------|
| DB Load spike: identify which SQL or wait event | aurora-database-insights-exporter |
| Connection pool exhaustion | [mysqld_exporter](https://github.com/prometheus/mysqld_exporter) |
| InnoDB buffer pool hit ratio degradation | [mysqld_exporter](https://github.com/prometheus/mysqld_exporter) |
| Replication lag monitoring | [mysqld_exporter](https://github.com/prometheus/mysqld_exporter) |
| Identify which app server is generating load | aurora-database-insights-exporter |
| Identify which database schema is under pressure | aurora-database-insights-exporter |
| Query-level performance trend (Top SQL over time) | aurora-database-insights-exporter |

### Architecture

Both exporters can run side by side in the same Kubernetes cluster. They scrape independently and expose separate metric namespaces (`aurora_dbinsights_*` vs `mysql_*`).

```mermaid
graph TD
    A[Aurora MySQL Instance] -->|PI API over HTTPS| B[aurora-database-insights-exporter<br/><code>aurora_dbinsights_*</code>]
    A -->|MySQL protocol :3306| C[mysqld_exporter<br/><code>mysql_*</code>]
    B -->|/metrics| D[Prometheus]
    C -->|/metrics| D
    D --> E[Grafana]
```

## Conclusion

- **aurora-database-insights-exporter** answers "why is the database slow" by breaking DB Load down into wait events, top SQL, users, hosts, and schemas.
- **[awslabs exporter](https://github.com/awslabs/prometheus-cloudwatch-database-insights-exporter)** covers more engines and counters from the same API, but breaks each metric down by only one dimension group. It is not a drop-in replacement as of v0.10.0-beta.
- **[mysqld_exporter](https://github.com/prometheus/mysqld_exporter)** answers "what is the database doing" with internal counters such as connections, QPS, buffer pool, and replication lag. It complements this exporter instead of replacing it.
