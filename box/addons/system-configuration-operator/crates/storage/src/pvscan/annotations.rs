use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};

use super::types::Finding;
use crate::annotations;

pub const KEY_UNUSED: &str = "unused";
pub const KEY_UNUSED_SINCE: &str = "unused-since";
pub const KEY_UNUSED_REASON: &str = "unused-reason";
pub const KEY_UNUSED_DAYS: &str = "unused-days";
pub const KEY_VOLUME_ID: &str = "volume-id";
pub const KEY_OBSERVED_AT: &str = "unused-observed-at";
pub const KEY_ORPHAN_PVC_DELETE_AFTER: &str = "orphan-pvc-delete-after";
pub const KEY_ORPHAN_PVC_CLEANUP: &str = "orphan-pvc-cleanup";

/// Without `unused-observed-at`, which changes every pass and would defeat the skip-unchanged check.
const DATA_KEYS: [&str; 6] = [
    KEY_UNUSED,
    KEY_UNUSED_SINCE,
    KEY_UNUSED_REASON,
    KEY_UNUSED_DAYS,
    KEY_VOLUME_ID,
    KEY_ORPHAN_PVC_DELETE_AFTER,
];

pub const LEGACY_KEYS: [&str; 6] = [
    KEY_UNUSED,
    KEY_UNUSED_SINCE,
    KEY_UNUSED_REASON,
    KEY_UNUSED_DAYS,
    KEY_VOLUME_ID,
    KEY_OBSERVED_AT,
];

const REFRESH_INTERVAL: Duration = Duration::from_hours(24);

#[must_use]
pub fn key(suffix: &str) -> String {
    annotations::key(suffix)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnnotationSet {
    pub set: BTreeMap<String, String>,
    pub remove: Vec<String>,
}

#[must_use]
pub fn build_annotations(f: &Finding) -> AnnotationSet {
    let mut set = BTreeMap::new();
    if f.unused {
        set.insert(key(KEY_UNUSED), "true".to_string());
        set.insert(
            key(KEY_UNUSED_SINCE),
            f.unused_since
                .map_or_default(|t| t.to_rfc3339_opts(SecondsFormat::Secs, true)),
        );
        set.insert(key(KEY_UNUSED_REASON), f.reason.clone());
        set.insert(key(KEY_UNUSED_DAYS), f.unused_days().to_string());
        if !f.volume_id.is_empty() {
            set.insert(key(KEY_VOLUME_ID), f.volume_id.clone());
        }
        if let Some(t) = f.delete_after {
            set.insert(
                key(KEY_ORPHAN_PVC_DELETE_AFTER),
                t.to_rfc3339_opts(SecondsFormat::Secs, true),
            );
        }
    }
    let mut remove: Vec<String> = DATA_KEYS
        .iter()
        .map(|s| key(s))
        .filter(|k| !set.contains_key(k))
        .collect();
    // Not in DATA_KEYS, so it has to be cleared on its own.
    if !f.unused {
        remove.push(key(KEY_OBSERVED_AT));
    }
    remove.extend(annotations::legacy_present(&f.annotations, &LEGACY_KEYS));
    AnnotationSet { set, remove }
}

impl AnnotationSet {
    #[must_use]
    pub fn needs_write(&self, existing: &BTreeMap<String, String>, now: DateTime<Utc>) -> bool {
        let still_present = self.remove.iter().any(|k| existing.contains_key(k));
        if self.set.is_empty() {
            return still_present;
        }
        if self.set.iter().any(|(k, v)| existing.get(k) != Some(v)) {
            return true;
        }
        if still_present {
            return true;
        }
        observed_at_is_stale(existing.get(&key(KEY_OBSERVED_AT)), now, REFRESH_INTERVAL)
    }
}

pub(crate) fn observed_at_is_stale(
    raw: Option<&String>,
    now: DateTime<Utc>,
    refresh: Duration,
) -> bool {
    let Some(last) = raw.and_then(|s| DateTime::parse_from_rfc3339(s).ok()) else {
        return true;
    };
    let age = now - last.with_timezone(&Utc);
    age >= chrono::TimeDelta::from_std(refresh).unwrap_or(chrono::TimeDelta::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unused_finding(now: DateTime<Utc>) -> Finding {
        Finding {
            unused: true,
            reason: "no_consumer_pod".into(),
            unused_since: Some(now - chrono::TimeDelta::days(3)),
            age: Duration::from_hours(72),
            volume_id: "vol-1".into(),
            ..Finding::default()
        }
    }

    #[test]
    fn build_for_unused_and_in_use() {
        let now = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        let a = build_annotations(&unused_finding(now));
        assert_eq!(a.set[&key(KEY_UNUSED)], "true");
        assert_eq!(
            a.set[&key(KEY_UNUSED_SINCE)],
            (now - chrono::TimeDelta::days(3)).to_rfc3339_opts(SecondsFormat::Secs, true)
        );
        assert_eq!(a.set[&key(KEY_UNUSED_REASON)], "no_consumer_pod");
        assert_eq!(a.set[&key(KEY_UNUSED_DAYS)], "3");
        assert_eq!(a.set[&key(KEY_VOLUME_ID)], "vol-1");
        assert_eq!(a.remove, vec![key(KEY_ORPHAN_PVC_DELETE_AFTER)]);

        let mut f = unused_finding(now);
        f.volume_id = String::new();
        let a = build_annotations(&f);
        assert!(!a.set.contains_key(&key(KEY_VOLUME_ID)));
        assert_eq!(
            a.remove,
            vec![key(KEY_VOLUME_ID), key(KEY_ORPHAN_PVC_DELETE_AFTER)]
        );

        let mut f = unused_finding(now);
        f.delete_after = Some(now);
        let a = build_annotations(&f);
        assert_eq!(
            a.set[&key(KEY_ORPHAN_PVC_DELETE_AFTER)],
            now.to_rfc3339_opts(SecondsFormat::Secs, true)
        );

        let a = build_annotations(&Finding::default());
        assert!(a.set.is_empty());
        assert_eq!(a.remove.len(), 7, "every data key plus observed-at");
        assert!(a.remove.contains(&key(KEY_OBSERVED_AT)));
    }

    #[test]
    fn legacy_keys_are_removed() {
        let now = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        let mut f = unused_finding(now);
        f.annotations.insert(
            annotations::legacy_key(KEY_UNUSED_SINCE),
            "2023-01-01T00:00:00Z".into(),
        );
        let a = build_annotations(&f);
        assert!(
            a.remove
                .contains(&annotations::legacy_key(KEY_UNUSED_SINCE))
        );
        assert!(a.needs_write(&f.annotations, now));
    }

    #[test]
    fn needs_write_cases() {
        let now = Utc::now();
        let desired = build_annotations(&unused_finding(now));
        let mut existing = desired.set.clone();
        existing.insert(
            key(KEY_OBSERVED_AT),
            (now - chrono::TimeDelta::hours(1)).to_rfc3339(),
        );
        assert!(!desired.needs_write(&existing, now), "unchanged and fresh");

        existing.insert(
            key(KEY_OBSERVED_AT),
            (now - chrono::TimeDelta::hours(25)).to_rfc3339(),
        );
        assert!(
            desired.needs_write(&existing, now),
            "stale observed-at refreshes"
        );

        existing.insert(key(KEY_OBSERVED_AT), "garbage".into());
        assert!(
            desired.needs_write(&existing, now),
            "unparseable observed-at"
        );

        let mut changed = desired.set.clone();
        changed.insert(key(KEY_OBSERVED_AT), now.to_rfc3339());
        changed.insert(key(KEY_UNUSED_REASON), "unbound".into());
        assert!(desired.needs_write(&changed, now), "changed reason");

        let mut f = unused_finding(now);
        f.volume_id = String::new();
        let desired = build_annotations(&f);
        let mut existing = desired.set.clone();
        existing.insert(key(KEY_OBSERVED_AT), now.to_rfc3339());
        existing.insert(key(KEY_VOLUME_ID), "vol-old".into());
        assert!(
            desired.needs_write(&existing, now),
            "key queued for removal is still present"
        );

        let in_use = build_annotations(&Finding::default());
        assert!(
            !in_use.needs_write(&BTreeMap::new(), now),
            "unmarked in-use object is skipped"
        );
        assert!(
            in_use.needs_write(
                &BTreeMap::from([(key(KEY_UNUSED), "true".to_string())]),
                now
            ),
            "stale mark is cleared"
        );
    }
}
