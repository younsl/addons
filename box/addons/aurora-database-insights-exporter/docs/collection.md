# Collection

How aurora-database-insights-exporter reads Performance Insights (PI), and the changes in 0.2.0 that cut PI calls per instance and make `db_load` count every wait event.

![Collection architecture](assets/collection-architecture.svg)

## Cycle

Only the leader replica calls AWS. Prometheus scrapes the cached metric registry and never triggers a PI call.

| Loop | Interval | Work |
| --- | --- | --- |
| Discovery | `discovery.interval_seconds` (300) | `rds:DescribeDBInstances`, filtered by engine, Performance Insights, identifier, and tags. Instances that leave the list lose their series and their cached SQL text |
| Collection | `collection.interval_seconds` (60) | One task per instance, at most `max_concurrent_instances` at a time, each bounded by `instance_timeout_seconds` and given up to `retry.max_attempts` attempts with exponential backoff |

## PI calls per instance

Each collection makes 3 PI calls per instance, plus N in the `full` [SQL text mode](configuration.md#sql-text-mode). N is the number of top SQL statements whose full text is not cached yet, at most `top_sql_limit`. Version 0.1.3 made 6 + N calls, with N always equal to the top SQL count.

| # | Call | Queries | Required |
| --- | --- | --- | --- |
| 1 | `GetResourceMetrics` | `db.load.avg` ungrouped, and grouped by `db.wait_event` (25), `db.user`, `db.host` (`top_host_limit`), `db` | Yes. A failure fails the attempt, and the instance goes to `up=0` after the last retry |
| 2 | `DescribeDimensionKeys` | `db.sql_tokenized`, `db.sql` (two calls) | No. A failure empties only its own metrics |
| 3 | `GetDimensionKeyDetails` | `statement` for each uncached `db.sql` id, in `full` mode only | No. A failure falls back to the `DescribeDimensionKeys` text |

See [metrics](metrics.md#pi-api-call-mapping) for the metrics each call produces.

## Batched GetResourceMetrics

`GetResourceMetrics` accepts up to 15 metric queries in one request, so the total and the four breakdowns go out together instead of as four calls. The exporter sorts each returned series by the dimension it carries (`db.wait_event.name`, `db.user.name`, `db.host.name`, `db.name`, or none for the total). It follows `NextToken` until the response ends, so a paginated response never drops breakdown series.

The trade-off is failure granularity. In 0.1.3 a failed user, host, or database query left only that metric empty. In 0.2.0 the five queries succeed or fail together, and the retry covers all of them.

## db_load from the ungrouped total

`aurora_dbinsights_db_load` is the ungrouped `db.load.avg` series, the instance total that Performance Insights reports. Earlier versions summed the wait event breakdown, which is capped at the top 25 wait events, so instances with more wait events read low. `db_load_non_cpu` is the total minus the CPU wait events, so it moves with it.

Expect `db_load` and `db_load_non_cpu` to rise after upgrading from 0.1.x on instances with many wait events, and review alert thresholds built on them. If a response carries no ungrouped series, the exporter falls back to the wait event sum.

## SQL text cache

Used only in the `full` [SQL text mode](configuration.md#sql-text-mode).

`sql_info` carries the full statement of each top `db.sql` entry, which `GetDimensionKeyDetails` returns one sql_id at a time. A `db.sql` id is derived from the statement text, so the text for an id never changes and needs no expiry. The exporter caches it per instance and calls the API only for ids it has not seen.

| Property | Value |
| --- | --- |
| Key | Instance resource ID, dimension group, sql_id |
| Capacity | 100 statements per instance, least recently used evicted |
| Entry size | Text capped at 1 KiB, about 100 KiB per instance at most |
| Not cached | Failed lookups and lookups that return no statement, so the next cycle retries them |
| Cleared | When discovery drops the instance |

## Stability

| Risk | Handling |
| --- | --- |
| PI throttling | Fewer calls per cycle (3, or 3 + N in `full` mode, instead of 6 + N), and a recurring top SQL costs no call after its first lookup. `pi_api_errors_total{error_kind="throttle"}` shows the remaining pressure |
| Paginated responses | `NextToken` is followed to the end |
| Slow or hung calls | `instance_timeout_seconds` bounds each instance, so one instance cannot stall the cycle |
| Transient errors | The whole instance collection is retried with exponential backoff before `up=0` |
| Cache growth | Bounded per instance and cleared with the instance |
| Customer managed KMS key | The `db.user` and `db` breakdowns need KMS access and share the batched call, so a missing grant fails the instance. See [missing KMS access](installation.md#missing-kms-access) |

## Verification

Unit tests cover the batched request, sorting series by dimension, the `db_load` total and its fallback, and every cache rule with a mocked `PiCollector`. The AWS Emulator tests confirm that the ungrouped query returns a series without dimensions and that a failed `GetDimensionKeyDetails` is not cached. The emulator does not implement grouped `GetResourceMetrics` or `GetDimensionKeyDetails`, so the batched success path and cache hits are not covered there. See [development](development.md#aws-emulator-tests).
