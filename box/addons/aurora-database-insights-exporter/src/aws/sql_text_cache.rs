use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::aws::collector::{
    DimensionKeyResult, GroupedMetricResult, LoadQuery, PiCollector, SQL_FULL_TEXT_MAX_LEN,
    truncate_at,
};

/// Statements kept per instance. At the 1 KiB text cap this bounds the cache to about
/// 100 KiB per instance.
pub const DEFAULT_CAPACITY_PER_INSTANCE: usize = 100;

/// Remembers `GetDimensionKeyDetails` statements so a recurring top SQL is fetched once.
///
/// A `db.sql` identifier is derived from the statement text, so its text never changes and
/// needs no expiry. Only successful lookups that return a statement are kept, so a failed or
/// empty lookup is retried on the next cycle. Each instance keeps its most recently used
/// statements up to the capacity.
pub struct SqlTextCache<P> {
    inner: P,
    capacity: usize,
    instances: Mutex<HashMap<String, InstanceTexts>>,
}

#[derive(Default)]
struct InstanceTexts {
    clock: u64,
    texts: HashMap<(String, String), (String, u64)>,
}

impl InstanceTexts {
    fn get(&mut self, key: &(String, String)) -> Option<String> {
        self.clock += 1;
        let clock = self.clock;
        self.texts.get_mut(key).map(|(text, used)| {
            *used = clock;
            text.clone()
        })
    }

    fn insert(&mut self, key: (String, String), text: String, capacity: usize) {
        self.clock += 1;
        self.texts.insert(key, (text, self.clock));
        while self.texts.len() > capacity {
            let Some(oldest) = self
                .texts
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.texts.remove(&oldest);
        }
    }
}

impl<P> SqlTextCache<P> {
    pub fn new(inner: P, capacity: usize) -> Self {
        Self {
            inner,
            capacity: capacity.max(1),
            instances: Mutex::new(HashMap::new()),
        }
    }

    fn instances(&self) -> MutexGuard<'_, HashMap<String, InstanceTexts>> {
        self.instances
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub const fn inner(&self) -> &P {
        &self.inner
    }

    /// Drops every statement cached for an instance that is no longer discovered.
    pub fn forget(&self, resource_id: &str) {
        self.instances().remove(resource_id);
    }

    /// Number of statements cached for `resource_id`.
    pub fn len(&self, resource_id: &str) -> usize {
        self.instances()
            .get(resource_id)
            .map_or(0, |instance| instance.texts.len())
    }
}

impl<P: PiCollector> PiCollector for SqlTextCache<P> {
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
        let key = (group.to_string(), group_identifier.to_string());
        let cached = self
            .instances()
            .get_mut(resource_id)
            .and_then(|instance| instance.get(&key));
        if cached.is_some() {
            return Ok(cached);
        }

        let fetched = self
            .inner
            .get_dimension_key_details(resource_id, group, group_identifier)
            .await?;
        let Some(text) = fetched else {
            return Ok(None);
        };

        let (text, _) = truncate_at(&text, SQL_FULL_TEXT_MAX_LEN);
        self.instances()
            .entry(resource_id.to_string())
            .or_default()
            .insert(key, text.clone(), self.capacity);
        Ok(Some(text))
    }
}

#[cfg(test)]
#[allow(clippy::unused_async_trait_impl)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[derive(Default)]
    struct CountingCollector {
        details_calls: AtomicUsize,
        fail: bool,
        empty: bool,
    }

    impl PiCollector for CountingCollector {
        async fn get_load_metrics(
            &self,
            _resource_id: &str,
            _queries: &[LoadQuery],
            _period: i32,
        ) -> Result<GroupedMetricResult, String> {
            Ok(vec![(HashMap::new(), 1.0)])
        }

        async fn describe_dimension_keys(
            &self,
            _resource_id: &str,
            group: &str,
            _limit: i32,
            _period: i32,
            _engine: &str,
        ) -> Result<Vec<DimensionKeyResult>, String> {
            Ok(vec![DimensionKeyResult {
                dimensions: vec![(format!("{group}.id"), "ID".to_string())],
                value: 1.0,
                additional_metrics: HashMap::new(),
            }])
        }

        async fn get_dimension_key_details(
            &self,
            resource_id: &str,
            _group: &str,
            group_identifier: &str,
        ) -> Result<Option<String>, String> {
            self.details_calls.fetch_add(1, Ordering::SeqCst);
            if self.fail {
                return Err("ThrottlingException".to_string());
            }
            if self.empty {
                return Ok(None);
            }
            Ok(Some(format!("{resource_id}:{group_identifier}")))
        }
    }

    impl CountingCollector {
        fn calls(&self) -> usize {
            self.details_calls.load(Ordering::SeqCst)
        }
    }

    #[tokio::test]
    async fn repeated_lookup_is_served_from_the_cache() {
        let cache = SqlTextCache::new(CountingCollector::default(), 10);
        for _ in 0..3 {
            let text = cache
                .get_dimension_key_details("db-A", "db.sql", "SQL1")
                .await
                .unwrap();
            assert_eq!(text.as_deref(), Some("db-A:SQL1"));
        }
        assert_eq!(cache.inner.calls(), 1);
        assert_eq!(cache.len("db-A"), 1);
    }

    #[tokio::test]
    async fn entries_are_scoped_to_one_instance() {
        let cache = SqlTextCache::new(CountingCollector::default(), 10);
        let a = cache
            .get_dimension_key_details("db-A", "db.sql", "SQL1")
            .await
            .unwrap();
        let b = cache
            .get_dimension_key_details("db-B", "db.sql", "SQL1")
            .await
            .unwrap();
        assert_eq!(a.as_deref(), Some("db-A:SQL1"));
        assert_eq!(b.as_deref(), Some("db-B:SQL1"));
        assert_eq!(cache.inner.calls(), 2);
    }

    #[tokio::test]
    async fn failed_lookups_are_not_cached() {
        let cache = SqlTextCache::new(
            CountingCollector {
                fail: true,
                ..CountingCollector::default()
            },
            10,
        );
        for _ in 0..2 {
            assert!(
                cache
                    .get_dimension_key_details("db-A", "db.sql", "SQL1")
                    .await
                    .is_err()
            );
        }
        assert_eq!(cache.inner.calls(), 2);
        assert_eq!(cache.len("db-A"), 0);
    }

    #[tokio::test]
    async fn empty_lookups_are_not_cached() {
        let cache = SqlTextCache::new(
            CountingCollector {
                empty: true,
                ..CountingCollector::default()
            },
            10,
        );
        for _ in 0..2 {
            let text = cache
                .get_dimension_key_details("db-A", "db.sql", "SQL1")
                .await
                .unwrap();
            assert_eq!(text, None);
        }
        assert_eq!(cache.inner.calls(), 2);
    }

    #[tokio::test]
    async fn least_recently_used_statement_is_evicted() {
        let cache = SqlTextCache::new(CountingCollector::default(), 2);
        for id in ["SQL1", "SQL2", "SQL1", "SQL3"] {
            cache
                .get_dimension_key_details("db-A", "db.sql", id)
                .await
                .unwrap();
        }
        assert_eq!(cache.len("db-A"), 2);
        assert_eq!(cache.inner.calls(), 3);

        cache
            .get_dimension_key_details("db-A", "db.sql", "SQL1")
            .await
            .unwrap();
        assert_eq!(cache.inner.calls(), 3, "SQL1 was used last, so SQL2 left");
        cache
            .get_dimension_key_details("db-A", "db.sql", "SQL2")
            .await
            .unwrap();
        assert_eq!(cache.inner.calls(), 4);
    }

    #[tokio::test]
    async fn forget_drops_the_instance() {
        let cache = SqlTextCache::new(CountingCollector::default(), 10);
        cache
            .get_dimension_key_details("db-A", "db.sql", "SQL1")
            .await
            .unwrap();
        cache.forget("db-A");
        assert_eq!(cache.len("db-A"), 0);
        cache
            .get_dimension_key_details("db-A", "db.sql", "SQL1")
            .await
            .unwrap();
        assert_eq!(cache.inner.calls(), 2);
    }

    #[tokio::test]
    async fn cached_text_is_capped() {
        struct Huge;
        impl PiCollector for Huge {
            async fn get_load_metrics(
                &self,
                _resource_id: &str,
                _queries: &[LoadQuery],
                _period: i32,
            ) -> Result<GroupedMetricResult, String> {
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
                Ok(vec![])
            }
            async fn get_dimension_key_details(
                &self,
                _resource_id: &str,
                _group: &str,
                _group_identifier: &str,
            ) -> Result<Option<String>, String> {
                Ok(Some("y".repeat(8000)))
            }
        }

        let cache = SqlTextCache::new(Huge, 10);
        let text = cache
            .get_dimension_key_details("db-A", "db.sql", "SQL1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(text.len(), SQL_FULL_TEXT_MAX_LEN + 3);
    }

    #[tokio::test]
    async fn other_calls_pass_through() {
        let cache = SqlTextCache::new(CountingCollector::default(), 10);
        let load = cache.get_load_metrics("db-A", &[], 60).await.unwrap();
        assert_eq!(load.len(), 1);
        let keys = cache
            .describe_dimension_keys("db-A", "db.sql", 10, 60, "aurora-mysql")
            .await
            .unwrap();
        assert_eq!(keys[0].dimensions[0].0, "db.sql.id");
    }
}
