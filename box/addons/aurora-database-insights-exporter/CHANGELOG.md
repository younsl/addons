# Changelog

Notable changes to the aurora-database-insights-exporter app (the container image), newest first. Entries are headed by the image version and its release date (KST).

## 0.3.0 (2027-01-02)

Actual SQL statements, which carry literal values, are no longer exported by default.

### Changed

- **Breaking**: `aurora_dbinsights_sql_info` and its `sql_text` and `sql_full_text` labels are exported only with `collection.sql_text_mode: full`. Dashboard panels that read them turn empty after the upgrade. Use `aurora_dbinsights_sql_tokenized_info` instead, or set `full` to keep the former behavior. Series already stored in Prometheus stay until their retention ends.

### Added

- `collection.sql_text_mode` picks the SQL text exported as labels: `full`, `tokenized` (default), or `none`. Without `full` the exporter makes no `GetDimensionKeyDetails` call, so a collection takes 3 PI calls per instance instead of 3 + N.

## 0.2.0 (2026-12-04)

Fewer Performance Insights API calls per instance, and a `db_load` that counts every wait event.

### Changed

- The total, wait event, user, host, and database queries go out as one `GetResourceMetrics` call instead of four, so a collection takes 3 + N PI calls per instance instead of 6 + N. The call follows `NextToken` when the response is paginated. One failed call now fails the whole attempt (retried, then `up=0`), where a failed user, host, or database query used to leave only its own metric empty.
- `aurora_dbinsights_db_load` comes from the ungrouped `db.load.avg` series instead of the sum of the top 25 wait events, which read low when an instance had more than 25 wait events. `db_load_non_cpu` follows it. If the response has no ungrouped series, the sum is used as before.
- [kube](https://github.com/kube-rs/kube) 5.3.0 (from 5.2.0). The image is rebuilt at the same version.

### Added

- `GetDimensionKeyDetails` results are cached per instance (100 statements, least recently used evicted, text capped at 1 KiB), so a recurring top SQL is fetched once instead of every cycle. Failed and empty lookups are not cached, and an instance that leaves discovery drops its entries.

### Tests

- AWS Emulator tests cover the ungrouped total and the cache retrying a failed lookup. The emulator still rejects any `GroupBy` and `GetDimensionKeyDetails` with `NotImplemented`, so the batched success path and cache hits are covered by the mocked unit tests.

### Security

- serde_json 1.0.157: stack overflow when parsing a Value from untrusted input (RUSTSEC-2026-0650), RawValue from a Map skipping JSON validation (RUSTSEC-2026-0649), and a non-UTF-8 error message from a `bool` map key (RUSTSEC-2026-0659). The image is rebuilt at the same version.

## 0.1.3 (2026-11-18)

Dependency update for RUSTSEC advisories, with one error reporting fix.

### Security

Only the crates with an advisory move, so the lockfile stays close to 0.1.2.

- url 2.5.9 (RUSTSEC-2026-0592), released after the first build of this version, so the image is rebuilt at the same version.
- aws-smithy-json 0.62.7 (CVE-2026-18140), and [kube](https://github.com/kube-rs/kube) 4.2.1 with k8s-openapi 0.28.0 (RUSTSEC-2026-0600), both reported after the previous build of this version, so the image is rebuilt at the same version again.
- rustls 0.23.46 (RUSTSEC-2026-0285, 0346, 0348, 0349) and rustls-webpki 0.103.17 (RUSTSEC-2026-0098, 0099, 0104, 0382).
- h2 0.4.20 (RUSTSEC-2026-0258).
- prometheus 0.14.0, which moves protobuf to 3.7.2 (RUSTSEC-2024-0437).
- tokio 1.54.1 for its unsound warning (RUSTSEC-2026-0386), and fastrand 2.5.0 to replace a yanked release.
- The unmaintained warnings for chrono, pin-utils (through the AWS SDK), and unsafe-libyaml (through serde_yaml) remain, as none has a replacement release in the current dependency set.

### Fixed

- A failed `DescribeDBInstances` or `GetResourceMetrics` call reported only `service error`. The message now carries the service error code, so the log names the cause and the `error_kind` label of `aurora_dbinsights_pi_api_errors_total` classifies throttling and authorization failures instead of counting them as `other`.

### Tests

- `make test-emulator` runs the RDS and Performance Insights client code against a local AWS Emulator. See [development](docs/development.md).

### Changed

- [kube](https://github.com/kube-rs/kube) 5.2.0 and k8s-openapi 0.29.0 (Kubernetes API v1_33). The image is rebuilt at the same version.
