//! Keeps a controller from repeating a pass because of its own status write.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use kube::{Resource, ResourceExt as _};

const FORGET_AFTER: Duration = Duration::from_hours(1);

/// The status a controller writes comes back as a watch event, which must not start a new pass.
#[derive(Default)]
pub struct Schedule(Mutex<HashMap<String, (Option<i64>, Instant)>>);

impl Schedule {
    /// The time left until the next pass, or `None` when it is due or the spec changed.
    pub fn wait<K: Resource>(&self, object: &K) -> Option<Duration> {
        let uid = object.uid()?;
        let run = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&uid)
            .copied();
        let (generation, due) = run?;
        if generation != object.meta().generation {
            return None;
        }
        due.checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
    }

    pub fn set<K: Resource>(&self, object: &K, after: Duration) {
        let Some(uid) = object.uid() else {
            return;
        };
        let now = Instant::now();
        let mut runs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        runs.retain(|_, (_, due)| now.saturating_duration_since(*due) < FORGET_AFTER);
        runs.insert(uid, (object.meta().generation, now + after));
        drop(runs);
    }
}

#[cfg(test)]
mod tests {
    use k8s_openapi::api::core::v1::ConfigMap;

    use super::*;

    fn object(uid: Option<&str>, generation: i64) -> ConfigMap {
        let mut object = ConfigMap::default();
        object.metadata.uid = uid.map(ToString::to_string);
        object.metadata.generation = Some(generation);
        object
    }

    #[test]
    fn waits_until_due_unless_the_spec_changed() {
        let schedule = Schedule::default();
        let first = object(Some("u1"), 1);
        assert_eq!(schedule.wait(&first), None, "never ran");
        schedule.set(&first, Duration::from_mins(1));
        assert!(schedule.wait(&first).unwrap() > Duration::from_secs(50));
        assert_eq!(schedule.wait(&object(Some("u1"), 2)), None, "new spec");
        assert_eq!(schedule.wait(&object(Some("u2"), 1)), None, "recreated");
        schedule.set(&first, Duration::ZERO);
        assert_eq!(schedule.wait(&first), None, "due");
    }

    #[test]
    fn an_object_without_a_uid_is_never_held_back() {
        let schedule = Schedule::default();
        schedule.set(&object(None, 1), Duration::from_mins(1));
        assert_eq!(schedule.wait(&object(None, 1)), None);
    }
}
