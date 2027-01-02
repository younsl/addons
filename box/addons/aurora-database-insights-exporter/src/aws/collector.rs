use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use aws_sdk_pi::Client as PiClient;
use aws_sdk_pi::error::DisplayErrorContext;
use aws_sdk_pi::types::{DimensionGroup, MetricQuery};
use chrono::Utc;
use tokio::sync::RwLock;

use crate::config::{CollectionConfig, SqlTextMode};
use crate::observability::metrics::{
    API_DESCRIBE_DIMENSION_KEYS, API_GET_DIMENSION_KEY_DETAILS, API_GET_RESOURCE_METRICS, Metrics,
};
use crate::types::{
    AuroraInstance, DatabaseMetric, HostMetric, InstanceLabels, MetricSnapshot, SqlMetric, SqlText,
    SqlTokenizedMetric, SqlTokenizedText, UserMetric, WaitEventMetric,
};

const SQL_TEXT_MAX_LEN: usize = 200;

/// Upper bound on the `sql_full_text` label. Performance Insights returns statements of
/// arbitrary length, and every byte stays resident in the registry and is re-serialized on
/// each scrape, once per top-SQL entry per instance.
pub(crate) const SQL_FULL_TEXT_MAX_LEN: usize = 1024;

/// `db.load.avg` series keyed by dimension. An empty map is the ungrouped instance total.
pub type GroupedMetricResult = Vec<(HashMap<String, String>, f64)>;

/// One `db.load.avg` query in a batched `GetResourceMetrics` call. `group: None` asks for the
/// instance total.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadQuery {
    pub group: Option<&'static str>,
    pub limit: Option<i32>,
}

/// Trait for PI API calls (enables testing with mocks).
pub trait PiCollector: Send + Sync {
    fn get_load_metrics(
        &self,
        resource_id: &str,
        queries: &[LoadQuery],
        period: i32,
    ) -> impl Future<Output = Result<GroupedMetricResult, String>> + Send;

    fn describe_dimension_keys(
        &self,
        resource_id: &str,
        group: &str,
        limit: i32,
        period: i32,
        engine: &str,
    ) -> impl Future<Output = Result<Vec<DimensionKeyResult>, String>> + Send;

    fn get_dimension_key_details(
        &self,
        resource_id: &str,
        group: &str,
        group_identifier: &str,
    ) -> impl Future<Output = Result<Option<String>, String>> + Send;
}

#[derive(Debug, Clone)]
pub struct DimensionKeyResult {
    pub dimensions: Vec<(String, String)>,
    pub value: f64,
    pub additional_metrics: HashMap<String, f64>,
}

/// Real AWS PI collector using the SDK.
pub struct AwsPiCollector {
    client: PiClient,
}

impl AwsPiCollector {
    pub const fn new(client: PiClient) -> Self {
        Self { client }
    }
}

impl PiCollector for AwsPiCollector {
    async fn get_load_metrics(
        &self,
        resource_id: &str,
        queries: &[LoadQuery],
        period: i32,
    ) -> Result<GroupedMetricResult, String> {
        let now = Utc::now();
        let start = now - chrono::Duration::seconds(i64::from(period) * 2);

        let metric_queries = queries
            .iter()
            .map(|q| {
                let mut builder = MetricQuery::builder().metric("db.load.avg");
                if let Some(group) = q.group {
                    let dim_group = DimensionGroup::builder()
                        .group(group)
                        .set_limit(q.limit)
                        .build()
                        .map_err(|e| e.to_string())?;
                    builder = builder.group_by(dim_group);
                }
                builder.build().map_err(|e| e.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;

        let mut results = Vec::new();
        let mut next_token: Option<String> = None;
        loop {
            let resp = self
                .client
                .get_resource_metrics()
                .service_type(aws_sdk_pi::types::ServiceType::Rds)
                .identifier(resource_id)
                .set_metric_queries(Some(metric_queries.clone()))
                .start_time(aws_sdk_pi::primitives::DateTime::from_secs(
                    start.timestamp(),
                ))
                .end_time(aws_sdk_pi::primitives::DateTime::from_secs(now.timestamp()))
                .period_in_seconds(period)
                .set_next_token(next_token.take())
                .send()
                .await
                .map_err(|e| DisplayErrorContext(&e).to_string())?;

            for metric in resp.metric_list() {
                let dims: HashMap<String, String> = metric
                    .key
                    .as_ref()
                    .and_then(|key| key.dimensions.as_ref())
                    .map_or_default(|d| d.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
                let value = metric.data_points().last().map_or(0.0, |dp| dp.value);
                results.push((dims, value));
            }

            next_token = resp.next_token().map(ToString::to_string);
            if next_token.is_none() {
                break;
            }
        }

        Ok(results)
    }

    async fn describe_dimension_keys(
        &self,
        resource_id: &str,
        group: &str,
        limit: i32,
        period: i32,
        engine: &str,
    ) -> Result<Vec<DimensionKeyResult>, String> {
        let now = Utc::now();
        let start = now - chrono::Duration::seconds(i64::from(period) * 2);

        let dim_group = DimensionGroup::builder()
            .group(group)
            .dimensions(format!("{group}.id"))
            .dimensions(format!("{group}.statement"))
            .limit(limit)
            .build()
            .map_err(|e| e.to_string())?;

        let mut request = self
            .client
            .describe_dimension_keys()
            .service_type(aws_sdk_pi::types::ServiceType::Rds)
            .identifier(resource_id)
            .metric("db.load.avg")
            .group_by(dim_group)
            .start_time(aws_sdk_pi::primitives::DateTime::from_secs(
                start.timestamp(),
            ))
            .end_time(aws_sdk_pi::primitives::DateTime::from_secs(now.timestamp()))
            .period_in_seconds(period)
            .max_results(limit);

        if engine == "aurora-postgresql" && group == "db.sql_tokenized" {
            request = request
                .additional_metrics("db.sql_tokenized.stats.calls_per_sec.avg")
                .additional_metrics("db.sql_tokenized.stats.avg_latency_per_call.avg")
                .additional_metrics("db.sql_tokenized.stats.rows_per_call.avg");
        }

        let resp = request.send().await.map_err(|e| format!("{e:?}"))?;

        let mut results = Vec::new();
        for key in resp.keys() {
            if let Some(dims) = key.dimensions.as_ref() {
                let dimensions: Vec<(String, String)> =
                    dims.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                let value = key.total.unwrap_or(0.0);
                let additional_metrics = key.additional_metrics.as_ref().map_or_default(|m| {
                    m.iter()
                        .map(|(k, v)| (k.clone(), *v))
                        .collect::<HashMap<String, f64>>()
                });
                results.push(DimensionKeyResult {
                    dimensions,
                    value,
                    additional_metrics,
                });
            }
        }

        Ok(results)
    }

    async fn get_dimension_key_details(
        &self,
        resource_id: &str,
        group: &str,
        group_identifier: &str,
    ) -> Result<Option<String>, String> {
        let resp = self
            .client
            .get_dimension_key_details()
            .service_type(aws_sdk_pi::types::ServiceType::Rds)
            .identifier(resource_id)
            .group(group)
            .group_identifier(group_identifier)
            .requested_dimensions("statement")
            .send()
            .await
            .map_err(|e| format!("{e:?}"))?;

        for dim in resp.dimensions() {
            if let Some(value) = dim.value.as_deref() {
                return Ok(Some(value.to_string()));
            }
        }
        Ok(None)
    }
}

/// Wait events are capped at 25, the `DimensionGroup` limit maximum.
const WAIT_EVENT_LIMIT: i32 = 25;

/// The `db.load.avg` queries of one collection: the ungrouped total and four breakdowns.
pub const fn load_queries(config: &CollectionConfig) -> [LoadQuery; 5] {
    [
        LoadQuery {
            group: None,
            limit: None,
        },
        LoadQuery {
            group: Some("db.wait_event"),
            limit: Some(WAIT_EVENT_LIMIT),
        },
        LoadQuery {
            group: Some("db.user"),
            limit: None,
        },
        LoadQuery {
            group: Some("db.host"),
            limit: Some(config.top_host_limit),
        },
        LoadQuery {
            group: Some("db"),
            limit: None,
        },
    ]
}

/// A batched `GetResourceMetrics` response sorted by the dimension each series carries.
#[derive(Debug, Default)]
pub struct LoadBreakdown {
    pub total: Option<f64>,
    pub wait_events: Vec<WaitEventMetric>,
    pub users: Vec<UserMetric>,
    pub hosts: Vec<HostMetric>,
    pub databases: Vec<DatabaseMetric>,
}

impl LoadBreakdown {
    pub fn from_series(series: GroupedMetricResult) -> Self {
        let mut out = Self::default();
        for (mut dims, value) in series {
            if dims.is_empty() {
                out.total.get_or_insert(value);
            } else if let Some(wait_event) = dims.remove("db.wait_event.name") {
                out.wait_events.push(WaitEventMetric {
                    wait_event,
                    wait_event_type: dims.remove("db.wait_event.type").unwrap_or_default(),
                    value,
                });
            } else if let Some(db_user) = dims.remove("db.user.name") {
                out.users.push(UserMetric { db_user, value });
            } else if let Some(client_host) = dims.remove("db.host.name") {
                out.hosts.push(HostMetric { client_host, value });
            } else if let Some(db_name) = dims.remove("db.name") {
                out.databases.push(DatabaseMetric { db_name, value });
            }
        }
        out
    }
}

/// The actual statement behind a `db.sql` id, or `fallback` when the lookup yields none.
async fn fetch_sql_text<P: PiCollector>(
    pi: &P,
    instance: &AuroraInstance,
    sql_id: &str,
    fallback: String,
    metrics: &Metrics,
) -> SqlText {
    let raw = if sql_id.is_empty() {
        fallback
    } else {
        match pi
            .get_dimension_key_details(&instance.dbi_resource_id, "db.sql", sql_id)
            .await
        {
            Ok(full_text) => full_text.unwrap_or(fallback),
            Err(e) => {
                metrics.record_pi_api_error(
                    &instance.db_instance_identifier,
                    API_GET_DIMENSION_KEY_DETAILS,
                    &e,
                );
                tracing::debug!(
                    instance = %instance.db_instance_identifier,
                    sql_id = %sql_id,
                    error = %e,
                    "Failed to get SQL full text via GetDimensionKeyDetails. Using describe text"
                );
                fallback
            }
        }
    };

    let (full_text, _) = truncate_at(&raw, SQL_FULL_TEXT_MAX_LEN);
    let (text, truncated) = truncate_sql(&full_text);
    SqlText {
        text,
        full_text,
        truncated,
    }
}

/// Collect metrics for a single instance. Returns a `MetricSnapshot` on success.
#[allow(clippy::too_many_lines)]
pub async fn collect_instance_metrics<P: PiCollector>(
    pi: &P,
    instance: &AuroraInstance,
    region: &str,
    config: &CollectionConfig,
    metrics: &Metrics,
) -> Result<MetricSnapshot, String> {
    let labels = InstanceLabels::from_instance(instance, region);
    let resource_id = &instance.dbi_resource_id;
    let period = config.pi_period_seconds;
    let instance_id = &instance.db_instance_identifier;

    // 1. Total, wait events, users, hosts, and databases in one GetResourceMetrics call
    let load = LoadBreakdown::from_series(
        pi.get_load_metrics(resource_id, &load_queries(config), period)
            .await
            .inspect_err(|e| {
                metrics.record_pi_api_error(instance_id, API_GET_RESOURCE_METRICS, e);
            })?,
    );

    let db_load_cpu: f64 = load
        .wait_events
        .iter()
        .filter(|we| we.wait_event_type.eq_ignore_ascii_case("CPU"))
        .map(|we| we.value)
        .sum();
    let db_load_total = load.total.unwrap_or_else(|| {
        tracing::debug!(
            instance = %instance.db_instance_identifier,
            "No ungrouped db.load.avg series in the response. Summing wait events"
        );
        load.wait_events.iter().map(|we| we.value).sum()
    });
    let db_load_non_cpu = (db_load_total - db_load_cpu).max(0.0);

    // 2. Top SQL Tokenized (DescribeDimensionKeys grouped by db.sql_tokenized)
    let top_sql_tokenized: Vec<SqlTokenizedMetric> = match pi
        .describe_dimension_keys(
            resource_id,
            "db.sql_tokenized",
            config.top_sql_limit,
            period,
            &instance.engine,
        )
        .await
    {
        Ok(sql_data) => sql_data
            .iter()
            .map(|dk| {
                let sql_tokenized_id = dk
                    .dimensions
                    .iter()
                    .find(|(k, _)| k.contains("id"))
                    .map_or_default(|(_, v)| v.clone());
                let raw_text = dk
                    .dimensions
                    .iter()
                    .find(|(k, _)| k.contains("statement"))
                    .map_or_default(|(_, v)| v.clone());
                let text = match config.sql_text_mode {
                    SqlTextMode::Full | SqlTextMode::Tokenized => {
                        let (text, truncated) = truncate_sql(&raw_text);
                        Some(SqlTokenizedText { text, truncated })
                    }
                    SqlTextMode::None => None,
                };
                SqlTokenizedMetric {
                    sql_tokenized_id,
                    text,
                    value: dk.value,
                    calls_per_sec: dk
                        .additional_metrics
                        .get("db.sql_tokenized.stats.calls_per_sec.avg")
                        .copied(),
                    avg_latency_per_call: dk
                        .additional_metrics
                        .get("db.sql_tokenized.stats.avg_latency_per_call.avg")
                        .copied(),
                    rows_per_call: dk
                        .additional_metrics
                        .get("db.sql_tokenized.stats.rows_per_call.avg")
                        .copied(),
                }
            })
            .collect(),
        Err(e) => {
            metrics.record_pi_api_error(instance_id, API_DESCRIBE_DIMENSION_KEYS, &e);
            tracing::warn!(
                instance = %instance.db_instance_identifier,
                error = ?e,
                "Failed to collect top SQL tokenized. Skipping"
            );
            vec![]
        }
    };

    // 3. Top SQL (DescribeDimensionKeys grouped by db.sql, then GetDimensionKeyDetails in full text mode)
    let top_sql: Vec<SqlMetric> = match pi
        .describe_dimension_keys(
            resource_id,
            "db.sql",
            config.top_sql_limit,
            period,
            &instance.engine,
        )
        .await
    {
        Ok(sql_data) => {
            let mut sql_metrics = Vec::new();
            for dk in &sql_data {
                let sql_id = dk
                    .dimensions
                    .iter()
                    .find(|(k, _)| k.contains("id"))
                    .map_or_default(|(_, v)| v.clone());
                let raw_text = dk
                    .dimensions
                    .iter()
                    .find(|(k, _)| k.contains("statement"))
                    .map_or_default(|(_, v)| v.clone());

                let text = match config.sql_text_mode {
                    SqlTextMode::Full => {
                        Some(fetch_sql_text(pi, instance, &sql_id, raw_text, metrics).await)
                    }
                    SqlTextMode::Tokenized | SqlTextMode::None => None,
                };
                sql_metrics.push(SqlMetric {
                    sql_id,
                    text,
                    value: dk.value,
                });
            }
            sql_metrics
        }
        Err(e) => {
            metrics.record_pi_api_error(instance_id, API_DESCRIBE_DIMENSION_KEYS, &e);
            tracing::warn!(
                instance = %instance.db_instance_identifier,
                error = ?e,
                "Failed to collect top SQL. Skipping"
            );
            vec![]
        }
    };

    Ok(MetricSnapshot {
        labels,
        db_load: db_load_total,
        db_load_cpu,
        db_load_non_cpu,
        vcpu: instance.vcpu,
        wait_events: load.wait_events,
        top_sql_tokenized,
        top_sql,
        users: load.users,
        hosts: load.hosts,
        databases: load.databases,
    })
}

/// Truncate to at most `max` bytes, backing off to the nearest UTF-8 character boundary.
/// Returns (text, `was_truncated`). Slicing on the raw byte index panics when the cut lands
/// inside a multi-byte character, which real SQL literals contain.
pub(crate) fn truncate_at(raw: &str, max: usize) -> (String, bool) {
    if raw.len() <= max {
        return (raw.to_string(), false);
    }

    let mut end = max;
    while end > 0 && !raw.is_char_boundary(end) {
        end -= 1;
    }

    (format!("{}...", &raw[..end]), true)
}

/// Truncate SQL text to max length, returning (text, `was_truncated`).
pub fn truncate_sql(raw: &str) -> (String, bool) {
    truncate_at(raw, SQL_TEXT_MAX_LEN)
}

/// Run one collection cycle for all instances concurrently.
///
/// Instances are collected in parallel using `tokio::task::JoinSet`, bounded by
/// the semaphore to limit concurrent PI API calls (configured via `max_concurrent_instances`).
pub async fn run_collection_cycle<P: PiCollector + Send + Sync + 'static>(
    pi: &Arc<P>,
    instances: &[AuroraInstance],
    region: &str,
    config: &CollectionConfig,
    metrics: &Arc<Metrics>,
    semaphore: &Arc<tokio::sync::Semaphore>,
) -> (usize, usize) {
    let timeout_duration = std::time::Duration::from_secs(config.instance_timeout_seconds);
    let mut join_set = tokio::task::JoinSet::new();

    for instance in instances {
        let pi = pi.clone();
        let instance = instance.clone();
        let region = region.to_string();
        let config = config.clone();
        let metrics = metrics.clone();
        let semaphore = semaphore.clone();

        join_set.spawn(async move {
            let _permit = semaphore.acquire().await.expect("semaphore closed");
            let labels = InstanceLabels::from_instance(&instance, &region);

            let result = tokio::time::timeout(timeout_duration, async {
                for attempt in 0..config.retry.max_attempts {
                    match collect_instance_metrics(&*pi, &instance, &region, &config, &metrics)
                        .await
                    {
                        Ok(snapshot) => return Ok(snapshot),
                        Err(e) => {
                            if attempt + 1 < config.retry.max_attempts {
                                let delay = config.retry.base_delay_ms * 2u64.pow(attempt);
                                tracing::warn!(
                                    instance = %instance.db_instance_identifier,
                                    error = %e,
                                    retry_attempt = attempt + 1,
                                    next_retry_ms = delay,
                                    "PI API call failed. Retrying"
                                );
                                tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
                            } else {
                                return Err(e);
                            }
                        }
                    }
                }
                Err("max retries exhausted".to_string())
            })
            .await;

            match result {
                Ok(Ok(snapshot)) => {
                    metrics.apply_snapshot(&snapshot);
                    true
                }
                Ok(Err(e)) => {
                    tracing::warn!(
                        instance = %instance.db_instance_identifier,
                        error = %e,
                        timeout_seconds = config.instance_timeout_seconds,
                        max_attempts = config.retry.max_attempts,
                        "Instance collection failed. Marking up=0"
                    );
                    metrics.mark_instance_down(&labels);
                    false
                }
                Err(_elapsed) => {
                    tracing::warn!(
                        instance = %instance.db_instance_identifier,
                        timeout_seconds = config.instance_timeout_seconds,
                        "Instance collection timed out. Marking up=0"
                    );
                    metrics.mark_instance_down(&labels);
                    false
                }
            }
        });
    }

    let mut collected = 0;
    let mut failed = 0;

    while let Some(task_result) = join_set.join_next().await {
        match task_result {
            Ok(true) => collected += 1,
            Ok(false) => failed += 1,
            Err(join_err) => {
                tracing::error!(error = %join_err, "Task panicked during collection");
                failed += 1;
            }
        }
    }

    (collected, failed)
}

/// Run the collection loop as a background task (without leader election).
#[allow(dead_code)]
pub async fn collection_loop<P: PiCollector + Send + Sync + 'static>(
    pi: Arc<P>,
    instances_state: Arc<RwLock<Vec<AuroraInstance>>>,
    region: String,
    config: CollectionConfig,
    metrics: Arc<Metrics>,
) {
    let semaphore = Arc::new(tokio::sync::Semaphore::new(config.max_concurrent_instances));
    let mut interval =
        tokio::time::interval(std::time::Duration::from_secs(config.interval_seconds));
    let mut cycle: u64 = 0;

    loop {
        interval.tick().await;
        cycle += 1;

        let instances = instances_state.read().await.clone();
        if instances.is_empty() {
            tracing::debug!(cycle, "No instances discovered. Skipping collection");
            continue;
        }

        tracing::info!(
            cycle,
            instances = instances.len(),
            "Collection cycle started"
        );
        let start = std::time::Instant::now();

        let (collected, failed) =
            run_collection_cycle(&pi, &instances, &region, &config, &metrics, &semaphore).await;

        let duration = start.elapsed();
        metrics.scrape_duration_seconds.set(duration.as_secs_f64());

        tracing::info!(
            cycle,
            instances_collected = collected,
            instances_failed = failed,
            total_duration_ms = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
            "Collection cycle completed"
        );
    }
}

#[cfg(test)]
#[allow(clippy::unused_async_trait_impl)]
mod tests {
    use super::*;

    #[test]
    fn test_truncate_sql_short() {
        let (text, truncated) = truncate_sql("SELECT 1");
        assert_eq!(text, "SELECT 1");
        assert!(!truncated);
    }

    #[test]
    fn test_truncate_sql_exact_limit() {
        let input = "x".repeat(SQL_TEXT_MAX_LEN);
        let (text, truncated) = truncate_sql(&input);
        assert_eq!(text, input);
        assert!(!truncated);
    }

    #[test]
    fn test_truncate_sql_multibyte_boundary() {
        // 100 three-byte characters: the 200-byte cut lands inside a character, and slicing
        // there would panic.
        let input = "한".repeat(100);
        let (text, truncated) = truncate_sql(&input);
        assert!(truncated);
        assert!(text.ends_with("..."));
        // Backs off 200 -> 198 bytes, so 66 whole characters survive.
        assert_eq!(text.trim_end_matches('.').chars().count(), 66);
    }

    #[test]
    fn test_truncate_at_caps_full_text() {
        let input = "x".repeat(SQL_FULL_TEXT_MAX_LEN * 3);
        let (text, truncated) = truncate_at(&input, SQL_FULL_TEXT_MAX_LEN);
        assert!(truncated);
        assert_eq!(text.len(), SQL_FULL_TEXT_MAX_LEN + 3);
    }

    #[test]
    fn test_truncate_sql_over_limit() {
        let input = "x".repeat(SQL_TEXT_MAX_LEN + 50);
        let (text, truncated) = truncate_sql(&input);
        assert_eq!(text.len(), SQL_TEXT_MAX_LEN + 3); // +3 for "..."
        assert!(text.ends_with("..."));
        assert!(truncated);
    }

    struct MockPiCollector {
        total: Option<f64>,
        wait_events: GroupedMetricResult,
        sql_keys: Vec<DimensionKeyResult>,
        sql_full_texts: HashMap<String, String>,
        users: GroupedMetricResult,
        hosts: GroupedMetricResult,
        databases: GroupedMetricResult,
    }

    impl MockPiCollector {
        fn new() -> Self {
            Self {
                total: None,
                wait_events: vec![
                    (
                        HashMap::from([
                            ("db.wait_event.name".to_string(), "CPU".to_string()),
                            ("db.wait_event.type".to_string(), "CPU".to_string()),
                        ]),
                        1.5,
                    ),
                    (
                        HashMap::from([
                            (
                                "db.wait_event.name".to_string(),
                                "io/table/sql/handler".to_string(),
                            ),
                            ("db.wait_event.type".to_string(), "IO".to_string()),
                        ]),
                        0.8,
                    ),
                ],
                sql_keys: vec![DimensionKeyResult {
                    dimensions: vec![
                        ("db.sql.id".to_string(), "SQL_ABC".to_string()),
                        (
                            "db.sql.statement".to_string(),
                            "SELECT * FROM orders WHERE id = ?".to_string(),
                        ),
                    ],
                    value: 1.2,
                    additional_metrics: HashMap::new(),
                }],
                sql_full_texts: HashMap::from([(
                    "SQL_ABC".to_string(),
                    "SELECT * FROM orders WHERE id = 12345".to_string(),
                )]),
                users: vec![(
                    HashMap::from([("db.user.name".to_string(), "app_user".to_string())]),
                    2.0,
                )],
                hosts: vec![(
                    HashMap::from([("db.host.name".to_string(), "10.0.1.100".to_string())]),
                    1.5,
                )],
                databases: vec![(
                    HashMap::from([("db.name".to_string(), "orders_db".to_string())]),
                    1.0,
                )],
            }
        }
    }

    impl PiCollector for MockPiCollector {
        async fn get_load_metrics(
            &self,
            _resource_id: &str,
            queries: &[LoadQuery],
            _period: i32,
        ) -> Result<GroupedMetricResult, String> {
            let mut out = Vec::new();
            for query in queries {
                match query.group {
                    None => out.extend(self.total.map(|total| (HashMap::new(), total))),
                    Some("db.wait_event") => out.extend(self.wait_events.clone()),
                    Some("db.user") => out.extend(self.users.clone()),
                    Some("db.host") => out.extend(self.hosts.clone()),
                    Some("db") => out.extend(self.databases.clone()),
                    Some(_) => {}
                }
            }
            Ok(out)
        }

        async fn describe_dimension_keys(
            &self,
            _resource_id: &str,
            _group: &str,
            _limit: i32,
            _period: i32,
            _engine: &str,
        ) -> Result<Vec<DimensionKeyResult>, String> {
            Ok(self.sql_keys.clone())
        }

        async fn get_dimension_key_details(
            &self,
            _resource_id: &str,
            _group: &str,
            group_identifier: &str,
        ) -> Result<Option<String>, String> {
            Ok(self.sql_full_texts.get(group_identifier).cloned())
        }
    }

    fn full_text_config() -> CollectionConfig {
        CollectionConfig {
            sql_text_mode: SqlTextMode::Full,
            ..CollectionConfig::default()
        }
    }

    fn test_instance() -> AuroraInstance {
        AuroraInstance {
            dbi_resource_id: "db-TEST".to_string(),
            db_instance_identifier: "test-writer".to_string(),
            engine: "aurora-mysql".to_string(),
            db_cluster_identifier: "test-cluster".to_string(),
            db_instance_class: "db.r6g.large".to_string(),
            vcpu: 2,
            exported_tags: vec![],
        }
    }

    #[tokio::test]
    async fn test_collect_instance_metrics() {
        let pi = MockPiCollector::new();
        let instance = test_instance();
        let config = CollectionConfig::default();

        let metrics = Metrics::new(&[]).unwrap();
        let snapshot =
            collect_instance_metrics(&pi, &instance, "ap-northeast-2", &config, &metrics)
                .await
                .unwrap();

        assert_eq!(snapshot.db_load, 2.3); // 1.5 + 0.8
        assert_eq!(snapshot.db_load_cpu, 1.5);
        assert!((snapshot.db_load_non_cpu - 0.8).abs() < 0.001);
        assert_eq!(snapshot.vcpu, 2);
        assert_eq!(snapshot.wait_events.len(), 2);
        assert_eq!(snapshot.top_sql.len(), 1);
        assert_eq!(snapshot.top_sql[0].sql_id, "SQL_ABC");
        assert!(snapshot.top_sql[0].text.is_none());
        let tokenized = snapshot.top_sql_tokenized[0].text.as_ref().unwrap();
        assert_eq!(tokenized.text, "SELECT * FROM orders WHERE id = ?");
        assert!(!tokenized.truncated);
        assert_eq!(snapshot.users.len(), 1);
        assert_eq!(snapshot.hosts.len(), 1);
        assert_eq!(snapshot.labels.instance, "test-writer");
    }

    #[tokio::test]
    async fn test_collect_instance_cpu_non_cpu_split() {
        let mut pi = MockPiCollector::new();
        pi.wait_events = vec![
            (
                HashMap::from([
                    ("db.wait_event.name".to_string(), "CPU".to_string()),
                    ("db.wait_event.type".to_string(), "CPU".to_string()),
                ]),
                3.0,
            ),
            (
                HashMap::from([
                    ("db.wait_event.name".to_string(), "io/read".to_string()),
                    ("db.wait_event.type".to_string(), "IO".to_string()),
                ]),
                1.0,
            ),
            (
                HashMap::from([
                    ("db.wait_event.name".to_string(), "lock/row".to_string()),
                    ("db.wait_event.type".to_string(), "Lock".to_string()),
                ]),
                0.5,
            ),
        ];
        let instance = test_instance();
        let config = CollectionConfig::default();

        let metrics = Metrics::new(&[]).unwrap();
        let snapshot = collect_instance_metrics(&pi, &instance, "us-east-1", &config, &metrics)
            .await
            .unwrap();

        assert_eq!(snapshot.db_load, 4.5);
        assert_eq!(snapshot.db_load_cpu, 3.0);
        assert!((snapshot.db_load_non_cpu - 1.5).abs() < 0.001);
    }

    #[tokio::test]
    async fn test_run_collection_cycle_success() {
        let pi = Arc::new(MockPiCollector::new());
        let instances = vec![test_instance()];
        let config = CollectionConfig::default();
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(5));

        let (collected, failed) = run_collection_cycle(
            &pi,
            &instances,
            "ap-northeast-2",
            &config,
            &metrics,
            &semaphore,
        )
        .await;

        assert_eq!(collected, 1);
        assert_eq!(failed, 0);

        // Verify metrics were applied
        let output = metrics.encode();
        assert!(output.contains("aurora_dbinsights_db_load{"));
        assert!(output.contains("test-writer"));
    }

    struct FailingPiCollector;

    impl PiCollector for FailingPiCollector {
        async fn get_load_metrics(
            &self,
            _resource_id: &str,
            _queries: &[LoadQuery],
            _period: i32,
        ) -> Result<GroupedMetricResult, String> {
            Err("ThrottlingException: Rate exceeded".to_string())
        }

        async fn describe_dimension_keys(
            &self,
            _resource_id: &str,
            _group: &str,
            _limit: i32,
            _period: i32,
            _engine: &str,
        ) -> Result<Vec<DimensionKeyResult>, String> {
            Err("ThrottlingException".to_string())
        }

        async fn get_dimension_key_details(
            &self,
            _resource_id: &str,
            _group: &str,
            _group_identifier: &str,
        ) -> Result<Option<String>, String> {
            Err("ThrottlingException".to_string())
        }
    }

    #[tokio::test]
    async fn test_run_collection_cycle_failure() {
        let pi = Arc::new(FailingPiCollector);
        let instances = vec![test_instance()];
        let mut config = CollectionConfig::default();
        config.retry.max_attempts = 1; // Fast failure
        config.retry.base_delay_ms = 1;
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(5));

        let (collected, failed) = run_collection_cycle(
            &pi,
            &instances,
            "ap-northeast-2",
            &config,
            &metrics,
            &semaphore,
        )
        .await;

        assert_eq!(collected, 0);
        assert_eq!(failed, 1);

        // up should be 0
        let labels = InstanceLabels::from_instance(&instances[0], "ap-northeast-2");
        let up_val = metrics.up.with_label_values(&labels.as_vec()).get();
        assert_eq!(up_val, 0.0);
    }

    #[test]
    fn test_sql_text_truncation_in_snapshot() {
        let long_sql = "x".repeat(300);
        let (text, truncated) = truncate_sql(&long_sql);
        assert!(truncated);
        assert!(text.len() <= SQL_TEXT_MAX_LEN + 3);
    }

    #[tokio::test]
    async fn test_run_collection_cycle_empty_instances() {
        let pi = Arc::new(MockPiCollector::new());
        let instances: Vec<AuroraInstance> = vec![];
        let config = CollectionConfig::default();
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(5));

        let (collected, failed) = run_collection_cycle(
            &pi,
            &instances,
            "ap-northeast-2",
            &config,
            &metrics,
            &semaphore,
        )
        .await;

        assert_eq!(collected, 0);
        assert_eq!(failed, 0);
    }

    #[tokio::test]
    async fn test_run_collection_cycle_multiple_instances() {
        let pi = Arc::new(MockPiCollector::new());
        let instances = vec![
            test_instance(),
            AuroraInstance {
                dbi_resource_id: "db-TEST2".to_string(),
                db_instance_identifier: "test-reader".to_string(),
                engine: "aurora-mysql".to_string(),
                db_cluster_identifier: "test-cluster".to_string(),
                db_instance_class: "db.r6g.xlarge".to_string(),
                vcpu: 4,
                exported_tags: vec![],
            },
        ];
        let config = CollectionConfig::default();
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(5));

        let (collected, failed) = run_collection_cycle(
            &pi,
            &instances,
            "ap-northeast-2",
            &config,
            &metrics,
            &semaphore,
        )
        .await;

        assert_eq!(collected, 2);
        assert_eq!(failed, 0);

        let output = metrics.encode();
        assert!(output.contains("test-writer"));
        assert!(output.contains("test-reader"));
    }

    #[tokio::test]
    async fn test_run_collection_cycle_retry_then_fail() {
        let pi = Arc::new(FailingPiCollector);
        let instances = vec![test_instance()];
        let mut config = CollectionConfig::default();
        config.retry.max_attempts = 2;
        config.retry.base_delay_ms = 1;
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(5));

        let (collected, failed) =
            run_collection_cycle(&pi, &instances, "us-east-1", &config, &metrics, &semaphore).await;

        assert_eq!(collected, 0);
        assert_eq!(failed, 1);

        // Error counter should be 1
        let err = metrics
            .collection_errors_total
            .with_label_values(&["test-writer"])
            .get();
        assert_eq!(err, 1.0);
    }

    #[tokio::test]
    async fn test_collect_instance_with_empty_wait_events() {
        let mut pi = MockPiCollector::new();
        pi.wait_events = vec![];
        let instance = test_instance();
        let config = CollectionConfig::default();

        let metrics = Metrics::new(&[]).unwrap();
        let snapshot = collect_instance_metrics(&pi, &instance, "us-east-1", &config, &metrics)
            .await
            .unwrap();

        assert_eq!(snapshot.db_load, 0.0);
        assert_eq!(snapshot.db_load_cpu, 0.0);
        assert_eq!(snapshot.db_load_non_cpu, 0.0);
        assert!(snapshot.wait_events.is_empty());
    }

    #[tokio::test]
    async fn test_collect_instance_with_long_sql() {
        let long_sql = "x".repeat(300);
        let mut pi = MockPiCollector::new();
        pi.sql_keys = vec![DimensionKeyResult {
            dimensions: vec![
                ("db.sql.id".to_string(), "LONG1".to_string()),
                ("db.sql.statement".to_string(), long_sql.clone()),
            ],
            value: 5.0,
            additional_metrics: HashMap::new(),
        }];
        pi.sql_full_texts = HashMap::from([("LONG1".to_string(), long_sql.clone())]);
        let instance = test_instance();
        let config = full_text_config();

        let metrics = Metrics::new(&[]).unwrap();
        let snapshot = collect_instance_metrics(&pi, &instance, "us-east-1", &config, &metrics)
            .await
            .unwrap();

        assert_eq!(snapshot.top_sql.len(), 1);
        let text = snapshot.top_sql[0].text.as_ref().unwrap();
        assert!(text.truncated);
        assert!(text.text.ends_with("..."));
        assert_eq!(snapshot.top_sql[0].sql_id, "LONG1");
        assert_eq!(text.full_text, long_sql);
    }

    #[tokio::test]
    async fn test_collect_instance_caps_sql_full_text() {
        let mut pi = MockPiCollector::new();
        pi.sql_keys = vec![DimensionKeyResult {
            dimensions: vec![
                ("db.sql.id".to_string(), "HUGE1".to_string()),
                ("db.sql.statement".to_string(), "SELECT 1".to_string()),
            ],
            value: 1.0,
            additional_metrics: HashMap::new(),
        }];
        pi.sql_full_texts = HashMap::from([("HUGE1".to_string(), "y".repeat(8000))]);
        let instance = test_instance();
        let config = full_text_config();

        let metrics = Metrics::new(&[]).unwrap();
        let snapshot = collect_instance_metrics(&pi, &instance, "us-east-1", &config, &metrics)
            .await
            .unwrap();

        // The full text becomes a Prometheus label, so it must not carry the raw 8 KB.
        assert_eq!(
            snapshot.top_sql[0].text.as_ref().unwrap().full_text.len(),
            SQL_FULL_TEXT_MAX_LEN + 3
        );
    }

    fn test_instance_pg() -> AuroraInstance {
        AuroraInstance {
            dbi_resource_id: "db-PGTEST".to_string(),
            db_instance_identifier: "pg-writer".to_string(),
            engine: "aurora-postgresql".to_string(),
            db_cluster_identifier: "pg-cluster".to_string(),
            db_instance_class: "db.r6g.large".to_string(),
            vcpu: 2,
            exported_tags: vec![],
        }
    }

    #[tokio::test]
    async fn test_collect_instance_metrics_postgresql_additional_metrics() {
        let mut pi = MockPiCollector::new();
        pi.sql_keys = vec![DimensionKeyResult {
            dimensions: vec![
                ("db.sql_tokenized.id".to_string(), "PGSQL_TOK1".to_string()),
                (
                    "db.sql_tokenized.statement".to_string(),
                    "SELECT * FROM users WHERE id = ?".to_string(),
                ),
            ],
            value: 2.0,
            additional_metrics: HashMap::from([
                (
                    "db.sql_tokenized.stats.calls_per_sec.avg".to_string(),
                    142.5,
                ),
                (
                    "db.sql_tokenized.stats.avg_latency_per_call.avg".to_string(),
                    1.05,
                ),
                ("db.sql_tokenized.stats.rows_per_call.avg".to_string(), 12.3),
            ]),
        }];
        let instance = test_instance_pg();
        let config = CollectionConfig::default();

        let metrics = Metrics::new(&[]).unwrap();
        let snapshot = collect_instance_metrics(&pi, &instance, "us-east-1", &config, &metrics)
            .await
            .unwrap();

        assert_eq!(snapshot.top_sql_tokenized.len(), 1);
        let st = &snapshot.top_sql_tokenized[0];
        assert_eq!(st.sql_tokenized_id, "PGSQL_TOK1");
        assert_eq!(st.calls_per_sec, Some(142.5));
        assert_eq!(st.avg_latency_per_call, Some(1.05));
        assert_eq!(st.rows_per_call, Some(12.3));
    }

    #[tokio::test]
    async fn test_collect_instance_metrics_mysql_no_additional_metrics() {
        let pi = MockPiCollector::new();
        let instance = test_instance();
        let config = CollectionConfig::default();

        let metrics = Metrics::new(&[]).unwrap();
        let snapshot = collect_instance_metrics(&pi, &instance, "us-east-1", &config, &metrics)
            .await
            .unwrap();

        for st in &snapshot.top_sql_tokenized {
            assert_eq!(st.calls_per_sec, None);
            assert_eq!(st.avg_latency_per_call, None);
            assert_eq!(st.rows_per_call, None);
        }
    }

    /// Mock whose `GetResourceMetrics` succeeds while the other PI APIs fail.
    struct PartialFailPiCollector;

    impl PiCollector for PartialFailPiCollector {
        async fn get_load_metrics(
            &self,
            _resource_id: &str,
            _queries: &[LoadQuery],
            _period: i32,
        ) -> Result<GroupedMetricResult, String> {
            Ok(vec![(
                HashMap::from([
                    ("db.wait_event.name".to_string(), "CPU".to_string()),
                    ("db.wait_event.type".to_string(), "CPU".to_string()),
                ]),
                1.0,
            )])
        }

        async fn describe_dimension_keys(
            &self,
            _resource_id: &str,
            _group: &str,
            _limit: i32,
            _period: i32,
            _engine: &str,
        ) -> Result<Vec<DimensionKeyResult>, String> {
            Err("NotSupportedException".to_string())
        }

        async fn get_dimension_key_details(
            &self,
            _resource_id: &str,
            _group: &str,
            _group_identifier: &str,
        ) -> Result<Option<String>, String> {
            Err("NotSupportedException".to_string())
        }
    }

    #[tokio::test]
    async fn test_collect_instance_partial_failure_graceful() {
        let pi = PartialFailPiCollector;
        let instance = test_instance();
        let config = CollectionConfig::default();

        let metrics = Metrics::new(&[]).unwrap();
        let snapshot = collect_instance_metrics(&pi, &instance, "us-east-1", &config, &metrics)
            .await
            .unwrap();

        assert_eq!(snapshot.db_load, 1.0);
        assert_eq!(snapshot.db_load_cpu, 1.0);
        assert_eq!(snapshot.wait_events.len(), 1);

        assert!(snapshot.top_sql.is_empty());
        assert!(snapshot.top_sql_tokenized.is_empty());
        assert!(snapshot.users.is_empty());
        assert!(snapshot.hosts.is_empty());
        assert!(snapshot.databases.is_empty());
    }

    #[tokio::test]
    async fn test_collect_instance_wait_event_type_correct() {
        let pi = MockPiCollector::new();
        let instance = test_instance();
        let config = CollectionConfig::default();

        let metrics = Metrics::new(&[]).unwrap();
        let snapshot =
            collect_instance_metrics(&pi, &instance, "ap-northeast-2", &config, &metrics)
                .await
                .unwrap();

        // First wait event: CPU
        assert_eq!(snapshot.wait_events[0].wait_event, "CPU");
        assert_eq!(snapshot.wait_events[0].wait_event_type, "CPU");

        // Second wait event: IO
        assert_eq!(snapshot.wait_events[1].wait_event, "io/table/sql/handler");
        assert_eq!(snapshot.wait_events[1].wait_event_type, "IO");
    }

    #[tokio::test]
    async fn test_collect_instance_database_metric() {
        let pi = MockPiCollector::new();
        let instance = test_instance();
        let config = CollectionConfig::default();

        let metrics = Metrics::new(&[]).unwrap();
        let snapshot = collect_instance_metrics(&pi, &instance, "us-east-1", &config, &metrics)
            .await
            .unwrap();

        assert_eq!(snapshot.databases.len(), 1);
        assert_eq!(snapshot.databases[0].db_name, "orders_db");
        assert_eq!(snapshot.databases[0].value, 1.0);
    }

    #[tokio::test]
    async fn test_collect_instance_user_host_correct_keys() {
        let pi = MockPiCollector::new();
        let instance = test_instance();
        let config = CollectionConfig::default();

        let metrics = Metrics::new(&[]).unwrap();
        let snapshot = collect_instance_metrics(&pi, &instance, "us-east-1", &config, &metrics)
            .await
            .unwrap();

        assert_eq!(snapshot.users[0].db_user, "app_user");
        assert_eq!(snapshot.hosts[0].client_host, "10.0.1.100");
    }

    /// Mock that sleeps longer than the timeout to simulate a hung PI API call.
    struct SlowPiCollector {
        delay: std::time::Duration,
    }

    impl PiCollector for SlowPiCollector {
        async fn get_load_metrics(
            &self,
            _resource_id: &str,
            _queries: &[LoadQuery],
            _period: i32,
        ) -> Result<GroupedMetricResult, String> {
            tokio::time::sleep(self.delay).await;
            Ok(vec![])
        }

        async fn describe_dimension_keys(
            &self,
            _resource_id: &str,
            _group: &str,
            _limit: i32,
            _period: i32,
            _engine: &str,
        ) -> Result<Vec<DimensionKeyResult>, String> {
            tokio::time::sleep(self.delay).await;
            Ok(vec![])
        }

        async fn get_dimension_key_details(
            &self,
            _resource_id: &str,
            _group: &str,
            _group_identifier: &str,
        ) -> Result<Option<String>, String> {
            tokio::time::sleep(self.delay).await;
            Ok(None)
        }
    }

    #[tokio::test]
    #[allow(clippy::field_reassign_with_default)]
    async fn test_run_collection_cycle_instance_timeout() {
        let pi = Arc::new(SlowPiCollector {
            delay: std::time::Duration::from_secs(5),
        });
        let instances = vec![test_instance()];
        let mut config = CollectionConfig::default();
        config.instance_timeout_seconds = 1; // 1s timeout, collector sleeps 5s
        config.retry.max_attempts = 1;
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(5));

        let start = std::time::Instant::now();
        let (collected, failed) = run_collection_cycle(
            &pi,
            &instances,
            "ap-northeast-2",
            &config,
            &metrics,
            &semaphore,
        )
        .await;
        let elapsed = start.elapsed();

        assert_eq!(collected, 0);
        assert_eq!(failed, 1);

        // Should complete within ~1s, not 5s
        assert!(elapsed < std::time::Duration::from_secs(3));

        // up should be 0
        let labels = InstanceLabels::from_instance(&instances[0], "ap-northeast-2");
        let up_val = metrics.up.with_label_values(&labels.as_vec()).get();
        assert_eq!(up_val, 0.0);
    }

    #[tokio::test]
    #[allow(clippy::field_reassign_with_default)]
    async fn test_run_collection_cycle_timeout_does_not_block_other_instances() {
        let pi = Arc::new(SlowPiCollector {
            delay: std::time::Duration::from_secs(5),
        });
        let instances = vec![
            test_instance(),
            AuroraInstance {
                dbi_resource_id: "db-TEST2".to_string(),
                db_instance_identifier: "test-reader".to_string(),
                engine: "aurora-mysql".to_string(),
                db_cluster_identifier: "test-cluster".to_string(),
                db_instance_class: "db.r6g.xlarge".to_string(),
                vcpu: 4,
                exported_tags: vec![],
            },
        ];
        let mut config = CollectionConfig::default();
        config.instance_timeout_seconds = 1;
        config.retry.max_attempts = 1;
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(5));

        let start = std::time::Instant::now();
        let (collected, failed) = run_collection_cycle(
            &pi,
            &instances,
            "ap-northeast-2",
            &config,
            &metrics,
            &semaphore,
        )
        .await;
        let elapsed = start.elapsed();

        // Both instances should time out
        assert_eq!(collected, 0);
        assert_eq!(failed, 2);

        // Should complete within ~2s (1s per instance), not 10s
        assert!(elapsed < std::time::Duration::from_secs(4));
    }

    #[tokio::test]
    async fn test_run_collection_cycle_initializes_error_counter() {
        let pi = Arc::new(MockPiCollector::new());
        let instances = vec![test_instance()];
        let config = CollectionConfig::default();
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(5));

        run_collection_cycle(&pi, &instances, "us-east-1", &config, &metrics, &semaphore).await;

        // Error counter should exist with value 0
        let err = metrics
            .collection_errors_total
            .with_label_values(&["test-writer"])
            .get();
        assert_eq!(err, 0.0);

        // Verify it appears in encoded output
        let output = metrics.encode();
        assert!(
            output
                .contains("aurora_dbinsights_collection_errors_total{instance=\"test-writer\"} 0")
        );
    }

    // ---------------------------------------------------------------------
    // Tests for the new observability metrics:
    //   - aurora_dbinsights_last_success_timestamp_seconds
    //   - aurora_dbinsights_pi_api_errors_total
    // ---------------------------------------------------------------------

    /// Collector that returns a specific error message from every call, used to validate error
    /// classification routing.
    struct ClassifiedErrorCollector {
        err_msg: &'static str,
    }

    impl PiCollector for ClassifiedErrorCollector {
        async fn get_load_metrics(
            &self,
            _resource_id: &str,
            _queries: &[LoadQuery],
            _period: i32,
        ) -> Result<GroupedMetricResult, String> {
            Err(self.err_msg.to_string())
        }
        async fn describe_dimension_keys(
            &self,
            _resource_id: &str,
            _group: &str,
            _limit: i32,
            _period: i32,
            _engine: &str,
        ) -> Result<Vec<DimensionKeyResult>, String> {
            Err(self.err_msg.to_string())
        }
        async fn get_dimension_key_details(
            &self,
            _resource_id: &str,
            _group: &str,
            _group_identifier: &str,
        ) -> Result<Option<String>, String> {
            Err(self.err_msg.to_string())
        }
    }

    #[tokio::test]
    async fn test_pi_api_errors_total_classifies_throttle() {
        let pi = Arc::new(ClassifiedErrorCollector {
            err_msg: "ThrottlingException: Rate exceeded",
        });
        let instances = vec![test_instance()];
        let mut config = CollectionConfig::default();
        config.retry.max_attempts = 1;
        config.retry.base_delay_ms = 1;
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(1));

        run_collection_cycle(&pi, &instances, "us-east-1", &config, &metrics, &semaphore).await;

        // GetResourceMetrics is the first call and uses `?`, so later APIs are not reached.
        let throttle = metrics
            .pi_api_errors_total
            .with_label_values(&["test-writer", API_GET_RESOURCE_METRICS, "throttle"])
            .get();
        assert_eq!(throttle, 1.0);

        // No auth/timeout/other should appear for this API.
        let auth = metrics
            .pi_api_errors_total
            .with_label_values(&["test-writer", API_GET_RESOURCE_METRICS, "auth"])
            .get();
        assert_eq!(auth, 0.0);
    }

    #[tokio::test]
    async fn test_pi_api_errors_total_classifies_auth() {
        let pi = Arc::new(ClassifiedErrorCollector {
            err_msg: "AccessDeniedException: not authorized to perform: pi:GetResourceMetrics",
        });
        let instances = vec![test_instance()];
        let mut config = CollectionConfig::default();
        config.retry.max_attempts = 1;
        config.retry.base_delay_ms = 1;
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(1));

        run_collection_cycle(&pi, &instances, "us-east-1", &config, &metrics, &semaphore).await;

        let auth = metrics
            .pi_api_errors_total
            .with_label_values(&["test-writer", API_GET_RESOURCE_METRICS, "auth"])
            .get();
        assert_eq!(auth, 1.0);
    }

    #[tokio::test]
    async fn test_pi_api_errors_total_counts_each_retry() {
        let pi = Arc::new(ClassifiedErrorCollector {
            err_msg: "ThrottlingException",
        });
        let instances = vec![test_instance()];
        let mut config = CollectionConfig::default();
        config.retry.max_attempts = 3;
        config.retry.base_delay_ms = 1;
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(1));

        run_collection_cycle(&pi, &instances, "us-east-1", &config, &metrics, &semaphore).await;

        // Each retry increments the counter: 3 attempts, 3 increments.
        let throttle = metrics
            .pi_api_errors_total
            .with_label_values(&["test-writer", API_GET_RESOURCE_METRICS, "throttle"])
            .get();
        assert_eq!(throttle, 3.0, "expected one increment per retry attempt");

        // collection_errors_total should only increment once (final failure).
        let coll_err = metrics
            .collection_errors_total
            .with_label_values(&["test-writer"])
            .get();
        assert_eq!(coll_err, 1.0);
    }

    /// Collector where `GetResourceMetrics` succeeds but every other API fails (partial failure).
    /// This is the scenario that `collection_errors_total` cannot detect but `pi_api_errors_total`
    /// can, because `apply_snapshot` is still called (up=1) despite breakdown APIs failing.
    struct PartialFailureCollector;

    impl PiCollector for PartialFailureCollector {
        async fn get_load_metrics(
            &self,
            _resource_id: &str,
            _queries: &[LoadQuery],
            _period: i32,
        ) -> Result<GroupedMetricResult, String> {
            Ok(vec![(
                HashMap::from([
                    ("db.wait_event.name".to_string(), "CPU".to_string()),
                    ("db.wait_event.type".to_string(), "CPU".to_string()),
                ]),
                1.0,
            )])
        }
        async fn describe_dimension_keys(
            &self,
            _resource_id: &str,
            _group: &str,
            _limit: i32,
            _period: i32,
            _engine: &str,
        ) -> Result<Vec<DimensionKeyResult>, String> {
            Err("ThrottlingException".to_string())
        }
        async fn get_dimension_key_details(
            &self,
            _resource_id: &str,
            _group: &str,
            _group_identifier: &str,
        ) -> Result<Option<String>, String> {
            Err("ThrottlingException".to_string())
        }
    }

    #[tokio::test]
    async fn test_partial_failure_detected_only_by_pi_api_errors_total() {
        let pi = Arc::new(PartialFailureCollector);
        let instances = vec![test_instance()];
        let mut config = CollectionConfig::default();
        config.retry.max_attempts = 1;
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(1));

        let (collected, failed) =
            run_collection_cycle(&pi, &instances, "us-east-1", &config, &metrics, &semaphore).await;

        // Cycle is considered successful (GetResourceMetrics succeeded, snapshot built).
        assert_eq!(collected, 1);
        assert_eq!(failed, 0);

        let labels = InstanceLabels::from_instance(&instances[0], "us-east-1");
        assert_eq!(metrics.up.with_label_values(&labels.as_vec()).get(), 1.0);

        // collection_errors_total remains 0 — the coarse-grained counter misses this.
        let coll_err = metrics
            .collection_errors_total
            .with_label_values(&["test-writer"])
            .get();
        assert_eq!(coll_err, 0.0);

        // But pi_api_errors_total captures both DescribeDimensionKeys failures
        // (db.sql_tokenized and db.sql).
        let ddk = metrics
            .pi_api_errors_total
            .with_label_values(&["test-writer", API_DESCRIBE_DIMENSION_KEYS, "throttle"])
            .get();
        assert_eq!(ddk, 2.0);

        let grm = metrics
            .pi_api_errors_total
            .with_label_values(&["test-writer", API_GET_RESOURCE_METRICS, "throttle"])
            .get();
        assert_eq!(grm, 0.0);
    }

    #[tokio::test]
    async fn test_last_success_timestamp_advances_on_success() {
        let pi = Arc::new(MockPiCollector::new());
        let instances = vec![test_instance()];
        let config = CollectionConfig::default();
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(1));

        let before = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();

        run_collection_cycle(&pi, &instances, "us-east-1", &config, &metrics, &semaphore).await;

        let labels = InstanceLabels::from_instance(&instances[0], "us-east-1");
        let ts = metrics
            .last_success_timestamp_seconds
            .with_label_values(&labels.as_vec())
            .get();

        assert!(
            ts >= before,
            "timestamp should be >= before ({ts} vs {before})"
        );
        assert!(
            ts < before + 10.0,
            "timestamp should be current, not far in future"
        );
    }

    #[tokio::test]
    async fn test_last_success_timestamp_not_updated_on_failure() {
        let pi = Arc::new(FailingPiCollector);
        let instances = vec![test_instance()];
        let mut config = CollectionConfig::default();
        config.retry.max_attempts = 1;
        config.retry.base_delay_ms = 1;
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(1));

        run_collection_cycle(&pi, &instances, "us-east-1", &config, &metrics, &semaphore).await;

        // No successful collection → timestamp series should not exist.
        let labels = InstanceLabels::from_instance(&instances[0], "us-east-1");
        let output = metrics.encode();
        let labels_vec = labels.as_vec();
        let _ = labels_vec; // silence unused
        assert!(
            !output.contains("aurora_dbinsights_last_success_timestamp_seconds{"),
            "timestamp should not be populated when collection fails:\n{output}"
        );

        // up must be 0.
        assert_eq!(metrics.up.with_label_values(&labels.as_vec()).get(), 0.0);
    }

    #[tokio::test]
    async fn test_last_success_timestamp_retained_after_subsequent_failure() {
        // First cycle: success → timestamp set.
        // Second cycle: failure → timestamp must be retained (not reset to 0).
        let success_pi = Arc::new(MockPiCollector::new());
        let fail_pi = Arc::new(FailingPiCollector);
        let instances = vec![test_instance()];
        let mut config = CollectionConfig::default();
        config.retry.max_attempts = 1;
        config.retry.base_delay_ms = 1;
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(1));

        run_collection_cycle(
            &success_pi,
            &instances,
            "us-east-1",
            &config,
            &metrics,
            &semaphore,
        )
        .await;

        let labels = InstanceLabels::from_instance(&instances[0], "us-east-1");
        let ts_after_success = metrics
            .last_success_timestamp_seconds
            .with_label_values(&labels.as_vec())
            .get();
        assert!(ts_after_success > 0.0);

        // Now fail.
        run_collection_cycle(
            &fail_pi,
            &instances,
            "us-east-1",
            &config,
            &metrics,
            &semaphore,
        )
        .await;

        let ts_after_failure = metrics
            .last_success_timestamp_seconds
            .with_label_values(&labels.as_vec())
            .get();
        assert_eq!(
            ts_after_success, ts_after_failure,
            "last_success_timestamp must be retained on failure so staleness alarms work"
        );
        assert_eq!(metrics.up.with_label_values(&labels.as_vec()).get(), 0.0);
    }

    #[tokio::test]
    async fn test_pi_api_errors_total_encoded_output_has_expected_labels() {
        let pi = Arc::new(ClassifiedErrorCollector {
            err_msg: "ThrottlingException",
        });
        let instances = vec![test_instance()];
        let mut config = CollectionConfig::default();
        config.retry.max_attempts = 1;
        config.retry.base_delay_ms = 1;
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(1));

        run_collection_cycle(&pi, &instances, "us-east-1", &config, &metrics, &semaphore).await;

        let output = metrics.encode();
        // Prometheus sorts labels alphabetically.
        assert!(
            output.contains(
                "aurora_dbinsights_pi_api_errors_total{api=\"GetResourceMetrics\",error_kind=\"throttle\",instance=\"test-writer\"} 1"
            ),
            "encoded output missing expected labels:\n{output}"
        );
    }

    #[tokio::test]
    async fn test_db_load_uses_the_ungrouped_total() {
        let mut pi = MockPiCollector::new();
        pi.total = Some(6.0);
        let metrics = Metrics::new(&[]).unwrap();
        let snapshot = collect_instance_metrics(
            &pi,
            &test_instance(),
            "us-east-1",
            &CollectionConfig::default(),
            &metrics,
        )
        .await
        .unwrap();

        // Wait events sum to 2.3, but the instance total also counts events past the top 25.
        assert_eq!(snapshot.db_load, 6.0);
        assert_eq!(snapshot.db_load_cpu, 1.5);
        assert!((snapshot.db_load_non_cpu - 4.5).abs() < 0.001);
    }

    #[tokio::test]
    async fn test_db_load_falls_back_to_the_wait_event_sum() {
        let pi = MockPiCollector::new();
        let metrics = Metrics::new(&[]).unwrap();
        let snapshot = collect_instance_metrics(
            &pi,
            &test_instance(),
            "us-east-1",
            &CollectionConfig::default(),
            &metrics,
        )
        .await
        .unwrap();

        assert!((snapshot.db_load - 2.3).abs() < 0.001);
    }

    #[test]
    fn test_load_queries_ask_for_the_total_and_every_breakdown() {
        let config = CollectionConfig {
            top_host_limit: 7,
            ..CollectionConfig::default()
        };
        assert_eq!(
            load_queries(&config),
            [
                LoadQuery {
                    group: None,
                    limit: None
                },
                LoadQuery {
                    group: Some("db.wait_event"),
                    limit: Some(25)
                },
                LoadQuery {
                    group: Some("db.user"),
                    limit: None
                },
                LoadQuery {
                    group: Some("db.host"),
                    limit: Some(7)
                },
                LoadQuery {
                    group: Some("db"),
                    limit: None
                },
            ]
        );
    }

    #[test]
    fn test_load_breakdown_sorts_series_by_dimension() {
        let dims = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect()
        };
        let breakdown = LoadBreakdown::from_series(vec![
            (HashMap::new(), 4.0),
            (
                dims(&[("db.wait_event.name", "CPU"), ("db.wait_event.type", "CPU")]),
                1.0,
            ),
            (dims(&[("db.user.name", "app"), ("db.user.id", "7")]), 2.0),
            (
                dims(&[("db.host.name", "10.0.0.1"), ("db.host.id", "h1")]),
                3.0,
            ),
            (dims(&[("db.name", "orders")]), 0.5),
            (HashMap::new(), 9.0),
            (dims(&[("db.unknown", "x")]), 1.0),
        ]);

        assert_eq!(breakdown.total, Some(4.0), "the first total wins");
        assert_eq!(breakdown.wait_events.len(), 1);
        assert_eq!(breakdown.wait_events[0].wait_event_type, "CPU");
        assert_eq!(breakdown.users[0].db_user, "app");
        assert_eq!(breakdown.hosts[0].client_host, "10.0.0.1");
        assert_eq!(breakdown.databases[0].db_name, "orders");
    }

    struct CountingLoadCollector {
        inner: MockPiCollector,
        load_calls: std::sync::atomic::AtomicUsize,
        queries: std::sync::Mutex<Vec<LoadQuery>>,
    }

    impl PiCollector for CountingLoadCollector {
        async fn get_load_metrics(
            &self,
            resource_id: &str,
            queries: &[LoadQuery],
            period: i32,
        ) -> Result<GroupedMetricResult, String> {
            self.load_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.queries.lock().unwrap().extend_from_slice(queries);
            self.inner
                .get_load_metrics(resource_id, queries, period)
                .await
        }

        async fn describe_dimension_keys(
            &self,
            resource_id: &str,
            group: &str,
            limit: i32,
            period: i32,
            engine: &str,
        ) -> Result<Vec<DimensionKeyResult>, String> {
            self.inner
                .describe_dimension_keys(resource_id, group, limit, period, engine)
                .await
        }

        async fn get_dimension_key_details(
            &self,
            resource_id: &str,
            group: &str,
            group_identifier: &str,
        ) -> Result<Option<String>, String> {
            self.inner
                .get_dimension_key_details(resource_id, group, group_identifier)
                .await
        }
    }

    #[tokio::test]
    async fn test_one_get_resource_metrics_call_per_instance() {
        let pi = CountingLoadCollector {
            inner: MockPiCollector::new(),
            load_calls: std::sync::atomic::AtomicUsize::new(0),
            queries: std::sync::Mutex::new(Vec::new()),
        };
        let config = CollectionConfig::default();
        let metrics = Metrics::new(&[]).unwrap();
        let snapshot =
            collect_instance_metrics(&pi, &test_instance(), "us-east-1", &config, &metrics)
                .await
                .unwrap();

        assert_eq!(pi.load_calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(*pi.queries.lock().unwrap(), load_queries(&config));
        assert_eq!(snapshot.wait_events.len(), 2);
        assert_eq!(snapshot.users.len(), 1);
        assert_eq!(snapshot.hosts.len(), 1);
        assert_eq!(snapshot.databases.len(), 1);
    }

    #[tokio::test]
    async fn test_sql_text_cache_skips_repeat_lookups_across_cycles() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct CountingDetails {
            inner: MockPiCollector,
            details_calls: AtomicUsize,
        }

        impl PiCollector for CountingDetails {
            async fn get_load_metrics(
                &self,
                resource_id: &str,
                queries: &[LoadQuery],
                period: i32,
            ) -> Result<GroupedMetricResult, String> {
                self.inner
                    .get_load_metrics(resource_id, queries, period)
                    .await
            }

            async fn describe_dimension_keys(
                &self,
                resource_id: &str,
                group: &str,
                limit: i32,
                period: i32,
                engine: &str,
            ) -> Result<Vec<DimensionKeyResult>, String> {
                self.inner
                    .describe_dimension_keys(resource_id, group, limit, period, engine)
                    .await
            }

            async fn get_dimension_key_details(
                &self,
                resource_id: &str,
                group: &str,
                group_identifier: &str,
            ) -> Result<Option<String>, String> {
                self.details_calls.fetch_add(1, Ordering::SeqCst);
                self.inner
                    .get_dimension_key_details(resource_id, group, group_identifier)
                    .await
            }
        }

        let pi = Arc::new(crate::aws::sql_text_cache::SqlTextCache::new(
            CountingDetails {
                inner: MockPiCollector::new(),
                details_calls: AtomicUsize::new(0),
            },
            10,
        ));
        let instances = vec![test_instance()];
        let config = full_text_config();
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let semaphore = Arc::new(tokio::sync::Semaphore::new(1));

        for _ in 0..3 {
            let (collected, _) =
                run_collection_cycle(&pi, &instances, "us-east-1", &config, &metrics, &semaphore)
                    .await;
            assert_eq!(collected, 1);
        }

        assert!(
            metrics
                .encode()
                .contains(r#"sql_full_text="SELECT * FROM orders WHERE id = 12345""#)
        );
        assert_eq!(pi.len("db-TEST"), 1);
        assert_eq!(pi.inner().details_calls.load(Ordering::SeqCst), 1);
    }

    /// Answers each dimension group with its own text and counts the detail lookups.
    struct TextModeCollector {
        inner: MockPiCollector,
        details_calls: std::sync::atomic::AtomicUsize,
    }

    impl PiCollector for TextModeCollector {
        async fn get_load_metrics(
            &self,
            resource_id: &str,
            queries: &[LoadQuery],
            period: i32,
        ) -> Result<GroupedMetricResult, String> {
            self.inner
                .get_load_metrics(resource_id, queries, period)
                .await
        }

        async fn describe_dimension_keys(
            &self,
            _resource_id: &str,
            group: &str,
            _limit: i32,
            _period: i32,
            _engine: &str,
        ) -> Result<Vec<DimensionKeyResult>, String> {
            let (id, statement) = if group == "db.sql" {
                ("SQL_ABC", "SELECT * FROM orders WHERE id = 12345")
            } else {
                ("TOK_ABC", "SELECT * FROM orders WHERE id = ?")
            };
            Ok(vec![DimensionKeyResult {
                dimensions: vec![
                    (format!("{group}.id"), id.to_string()),
                    (format!("{group}.statement"), statement.to_string()),
                ],
                value: 1.2,
                additional_metrics: HashMap::new(),
            }])
        }

        async fn get_dimension_key_details(
            &self,
            resource_id: &str,
            group: &str,
            group_identifier: &str,
        ) -> Result<Option<String>, String> {
            self.details_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner
                .get_dimension_key_details(resource_id, group, group_identifier)
                .await
        }
    }

    async fn exposition_in_mode(mode: SqlTextMode) -> (String, usize) {
        let pi = TextModeCollector {
            inner: MockPiCollector::new(),
            details_calls: std::sync::atomic::AtomicUsize::new(0),
        };
        let config = CollectionConfig {
            sql_text_mode: mode,
            ..CollectionConfig::default()
        };
        let metrics = Metrics::new(&[]).unwrap();
        let snapshot =
            collect_instance_metrics(&pi, &test_instance(), "us-east-1", &config, &metrics)
                .await
                .unwrap();
        metrics.apply_snapshot(&snapshot);
        let calls = pi.details_calls.load(std::sync::atomic::Ordering::SeqCst);
        (metrics.encode(), calls)
    }

    #[tokio::test]
    async fn test_sql_text_mode_decides_what_is_exported() {
        for (mode, literal, pattern, lookups) in [
            (SqlTextMode::Full, true, true, 1),
            (SqlTextMode::Tokenized, false, true, 0),
            (SqlTextMode::None, false, false, 0),
        ] {
            let (output, calls) = exposition_in_mode(mode).await;
            assert_eq!(output.contains("12345"), literal, "{mode:?}");
            assert_eq!(
                output.contains("aurora_dbinsights_sql_info{"),
                literal,
                "{mode:?}"
            );
            assert_eq!(output.contains("WHERE id = ?"), pattern, "{mode:?}");
            assert_eq!(calls, lookups, "{mode:?}");
            assert!(output.contains(r#"sql_id="SQL_ABC""#), "{mode:?}");
            assert!(output.contains(r#"sql_tokenized_id="TOK_ABC""#), "{mode:?}");
        }
    }

    #[tokio::test]
    async fn test_full_text_lookup_falls_back_to_the_describe_text() {
        struct FailingDetails {
            inner: MockPiCollector,
        }

        impl PiCollector for FailingDetails {
            async fn get_load_metrics(
                &self,
                resource_id: &str,
                queries: &[LoadQuery],
                period: i32,
            ) -> Result<GroupedMetricResult, String> {
                self.inner
                    .get_load_metrics(resource_id, queries, period)
                    .await
            }

            async fn describe_dimension_keys(
                &self,
                resource_id: &str,
                group: &str,
                limit: i32,
                period: i32,
                engine: &str,
            ) -> Result<Vec<DimensionKeyResult>, String> {
                self.inner
                    .describe_dimension_keys(resource_id, group, limit, period, engine)
                    .await
            }

            async fn get_dimension_key_details(
                &self,
                _resource_id: &str,
                _group: &str,
                _group_identifier: &str,
            ) -> Result<Option<String>, String> {
                Err("ThrottlingException".to_string())
            }
        }

        let describe_text = "SELECT * FROM orders WHERE id = ?";
        let metrics = Metrics::new(&[]).unwrap();
        let errors = |metrics: &Metrics| {
            metrics
                .pi_api_errors_total
                .with_label_values(&["test-writer", API_GET_DIMENSION_KEY_DETAILS, "throttle"])
                .get()
        };

        let mut pi = FailingDetails {
            inner: MockPiCollector::new(),
        };
        let snapshot = collect_instance_metrics(
            &pi,
            &test_instance(),
            "us-east-1",
            &full_text_config(),
            &metrics,
        )
        .await
        .unwrap();
        let text = snapshot.top_sql[0].text.as_ref().unwrap();
        assert_eq!(text.full_text, describe_text);
        assert_eq!(errors(&metrics), 1.0);

        // Without an id there is nothing to look up.
        pi.inner.sql_keys[0].dimensions.remove(0);
        let snapshot = collect_instance_metrics(
            &pi,
            &test_instance(),
            "us-east-1",
            &full_text_config(),
            &metrics,
        )
        .await
        .unwrap();
        let text = snapshot.top_sql[0].text.as_ref().unwrap();
        assert_eq!(text.full_text, describe_text);
        assert_eq!(errors(&metrics), 1.0);
    }

    #[tokio::test]
    async fn test_a_panicking_instance_does_not_stop_the_others() {
        struct PanicsFor(&'static str);

        impl PiCollector for PanicsFor {
            async fn get_load_metrics(
                &self,
                resource_id: &str,
                _queries: &[LoadQuery],
                _period: i32,
            ) -> Result<GroupedMetricResult, String> {
                assert_ne!(resource_id, self.0, "expected by the test");
                Ok(vec![(HashMap::new(), 1.0)])
            }

            async fn describe_dimension_keys(
                &self,
                _resource_id: &str,
                _group: &str,
                _limit: i32,
                _period: i32,
                _engine: &str,
            ) -> Result<Vec<DimensionKeyResult>, String> {
                Ok(vec![])
            }

            async fn get_dimension_key_details(
                &self,
                _resource_id: &str,
                _group: &str,
                _group_identifier: &str,
            ) -> Result<Option<String>, String> {
                Ok(None)
            }
        }

        let healthy = AuroraInstance {
            dbi_resource_id: "db-HEALTHY".to_string(),
            db_instance_identifier: "healthy".to_string(),
            ..test_instance()
        };
        let result = run_collection_cycle(
            &Arc::new(PanicsFor("db-TEST")),
            &[test_instance(), healthy],
            "us-east-1",
            &CollectionConfig::default(),
            &Arc::new(Metrics::new(&[]).unwrap()),
            &Arc::new(tokio::sync::Semaphore::new(1)),
        )
        .await;
        assert_eq!(result, (1, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn test_collection_loop_picks_up_new_instances_every_interval() {
        let instances = Arc::new(RwLock::new(Vec::new()));
        let metrics = Arc::new(Metrics::new(&[]).unwrap());
        let task = tokio::spawn(collection_loop(
            Arc::new(MockPiCollector::new()),
            Arc::clone(&instances),
            "us-east-1".to_string(),
            CollectionConfig::default(),
            Arc::clone(&metrics),
        ));

        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        assert!(!metrics.encode().contains("aurora_dbinsights_up{"));

        instances.write().await.push(test_instance());
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        assert!(
            metrics
                .encode()
                .contains(r#"aurora_dbinsights_up{db_cluster="test-cluster""#)
        );
        assert!(!task.is_finished());
        task.abort();
    }

    /// A loopback Performance Insights endpoint that answers with queued responses and keeps
    /// every request as (operation, body).
    struct FakePi {
        collector: AwsPiCollector,
        requests: Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>>,
    }

    impl FakePi {
        async fn start(responses: Vec<(u16, serde_json::Value)>) -> Self {
            let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
            let responses = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::from(
                responses,
            )));
            let seen = Arc::clone(&requests);
            let app = axum::Router::new().fallback(
                move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                    let target = headers["x-amz-target"].to_str().unwrap();
                    let operation = target.rsplit('.').next().unwrap().to_string();
                    let body = serde_json::from_slice(&body).unwrap();
                    seen.lock().unwrap().push((operation, body));
                    let (status, reply) = responses.lock().unwrap().pop_front().unwrap();
                    std::future::ready((
                        axum::http::StatusCode::from_u16(status).unwrap(),
                        [("content-type", "application/x-amz-json-1.1")],
                        reply.to_string(),
                    ))
                },
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

            let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
            let config = aws_sdk_pi::Config::builder()
                .behavior_version(aws_sdk_pi::config::BehaviorVersion::latest())
                .region(aws_sdk_pi::config::Region::new("us-east-1"))
                .credentials_provider(aws_sdk_pi::config::Credentials::new(
                    "test", "test", None, None, "test",
                ))
                .retry_config(aws_sdk_pi::config::retry::RetryConfig::disabled())
                .endpoint_url(endpoint)
                .build();
            Self {
                collector: AwsPiCollector::new(PiClient::from_conf(config)),
                requests,
            }
        }

        fn requests(&self) -> Vec<(String, serde_json::Value)> {
            self.requests.lock().unwrap().clone()
        }
    }

    #[tokio::test]
    async fn test_aws_load_metrics_follows_pages_and_reads_the_latest_point() {
        let fake = FakePi::start(vec![
            (
                200,
                serde_json::json!({
                    "MetricList": [{
                        "Key": {"Metric": "db.load.avg"},
                        "DataPoints": [
                            {"Timestamp": 1.0, "Value": 1.0},
                            {"Timestamp": 61.0, "Value": 2.5}
                        ]
                    }],
                    "NextToken": "page-2"
                }),
            ),
            (
                200,
                serde_json::json!({
                    "MetricList": [{
                        "Key": {
                            "Metric": "db.load.avg",
                            "Dimensions": {"db.user.name": "app"}
                        },
                        "DataPoints": []
                    }]
                }),
            ),
        ])
        .await;

        let config = CollectionConfig::default();
        let series = fake
            .collector
            .get_load_metrics("db-TEST", &load_queries(&config), 60)
            .await
            .unwrap();
        assert_eq!(
            series,
            vec![
                (HashMap::new(), 2.5),
                (
                    HashMap::from([("db.user.name".to_string(), "app".to_string())]),
                    0.0
                ),
            ]
        );

        let requests = fake.requests();
        assert_eq!(requests.len(), 2);
        let (operation, first) = &requests[0];
        assert_eq!(operation, "GetResourceMetrics");
        assert_eq!(first["ServiceType"], "RDS");
        assert_eq!(first["Identifier"], "db-TEST");
        assert_eq!(first["PeriodInSeconds"], 60);
        assert!(first.get("NextToken").is_none());
        let span = first["EndTime"].as_f64().unwrap() - first["StartTime"].as_f64().unwrap();
        assert_eq!(span, 120.0);
        let queries = first["MetricQueries"].as_array().unwrap();
        assert_eq!(queries.len(), 5);
        assert!(queries[0].get("GroupBy").is_none());
        assert_eq!(queries[1]["GroupBy"]["Group"], "db.wait_event");
        assert_eq!(queries[1]["GroupBy"]["Limit"], WAIT_EVENT_LIMIT);
        assert_eq!(queries[3]["GroupBy"]["Limit"], config.top_host_limit);

        assert_eq!(requests[1].1["NextToken"], "page-2");
        assert_eq!(requests[1].1["MetricQueries"], first["MetricQueries"]);
    }

    #[tokio::test]
    async fn test_aws_dimension_keys_ask_for_statistics_only_where_supported() {
        for (engine, group, statistics) in [
            ("aurora-postgresql", "db.sql_tokenized", 3),
            ("aurora-postgresql", "db.sql", 0),
            ("aurora-mysql", "db.sql_tokenized", 0),
        ] {
            let fake = FakePi::start(vec![(
                200,
                serde_json::json!({
                    "Keys": [
                        {
                            "Dimensions": {format!("{group}.id"): "ID1"},
                            "Total": 1.5,
                            "AdditionalMetrics": {
                                "db.sql_tokenized.stats.calls_per_sec.avg": 7.0
                            }
                        },
                        {"Dimensions": {format!("{group}.id"): "ID2"}},
                        {"Total": 9.0}
                    ]
                }),
            )])
            .await;

            let keys = fake
                .collector
                .describe_dimension_keys("db-TEST", group, 10, 60, engine)
                .await
                .unwrap();
            assert_eq!(keys.len(), 2, "a key without dimensions is dropped");
            assert_eq!(
                keys[0].dimensions,
                vec![(format!("{group}.id"), "ID1".to_string())]
            );
            assert_eq!(keys[0].value, 1.5);
            assert_eq!(
                keys[0].additional_metrics["db.sql_tokenized.stats.calls_per_sec.avg"],
                7.0
            );
            assert_eq!(keys[1].value, 0.0);
            assert!(keys[1].additional_metrics.is_empty());

            let (operation, body) = fake.requests().remove(0);
            assert_eq!(operation, "DescribeDimensionKeys");
            assert_eq!(body["Metric"], "db.load.avg");
            assert_eq!(body["MaxResults"], 10);
            assert_eq!(
                body["GroupBy"],
                serde_json::json!({
                    "Group": group,
                    "Dimensions": [format!("{group}.id"), format!("{group}.statement")],
                    "Limit": 10
                })
            );
            let requested = body["AdditionalMetrics"].as_array().map_or(0, Vec::len);
            assert_eq!(requested, statistics, "{engine} {group}");
        }
    }

    #[tokio::test]
    async fn test_aws_dimension_key_details_returns_the_statement() {
        let fake = FakePi::start(vec![
            (
                200,
                serde_json::json!({
                    "Dimensions": [
                        {"Dimension": "db.sql.statement", "Status": "PROCESSING"},
                        {
                            "Dimension": "db.sql.statement",
                            "Status": "AVAILABLE",
                            "Value": "SELECT 1"
                        }
                    ]
                }),
            ),
            (200, serde_json::json!({"Dimensions": []})),
        ])
        .await;

        let mut texts = Vec::new();
        for _ in 0..2 {
            texts.push(
                fake.collector
                    .get_dimension_key_details("db-TEST", "db.sql", "SQL_ABC")
                    .await
                    .unwrap(),
            );
        }
        assert_eq!(texts, vec![Some("SELECT 1".to_string()), None]);

        let (operation, body) = fake.requests().remove(0);
        assert_eq!(operation, "GetDimensionKeyDetails");
        assert_eq!(body["Group"], "db.sql");
        assert_eq!(body["GroupIdentifier"], "SQL_ABC");
        assert_eq!(
            body["RequestedDimensions"],
            serde_json::json!(["statement"])
        );
    }

    #[tokio::test]
    async fn test_aws_errors_keep_the_code_that_classifies_them() {
        use crate::observability::metrics::classify_pi_error;

        for (code, kind) in [
            ("ThrottlingException", "throttle"),
            ("AccessDeniedException", "auth"),
        ] {
            let reply = (400, serde_json::json!({"__type": code, "Message": "no"}));
            let fake = FakePi::start(vec![reply.clone(), reply.clone(), reply]).await;
            let pi = &fake.collector;

            let errors = [
                pi.get_load_metrics("db-TEST", &load_queries(&CollectionConfig::default()), 60)
                    .await
                    .unwrap_err(),
                pi.describe_dimension_keys("db-TEST", "db.sql", 10, 60, "aurora-mysql")
                    .await
                    .unwrap_err(),
                pi.get_dimension_key_details("db-TEST", "db.sql", "SQL_ABC")
                    .await
                    .unwrap_err(),
            ];
            for error in errors {
                assert_eq!(classify_pi_error(&error), kind, "{error}");
            }
        }
    }
}
