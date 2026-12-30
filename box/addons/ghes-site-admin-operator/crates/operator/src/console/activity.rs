//! When each resource was last asked to sync, started, and finished, kept in
//! memory by the controller loops.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use k8s_openapi::jiff::Timestamp;
use serde::Serialize;
use utoipa::ToSchema;

use super::Kind;
use crate::sync::ci;
use crate::sync::push_mirror::Excluded;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    /// Asked to sync and not started since.
    Queued,
    Running,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub requested: Option<Timestamp>,
    pub started: Option<Timestamp>,
    pub finished: Option<Timestamp>,
    pub error: Option<String>,
    /// The projects the last completed pass left out, unset until one
    /// completes. `PushMirror` only.
    pub excluded: Option<Arc<[Excluded]>>,
    /// The CI/CD files of each project. `PushMirror` only.
    pub ci: Arc<ci::ByProject>,
}

impl Entry {
    pub fn phase(&self) -> Phase {
        let later = |a: Option<Timestamp>, b: Option<Timestamp>| match (a, b) {
            (Some(a), Some(b)) => a > b,
            (Some(_), None) => true,
            (None, _) => false,
        };
        if later(self.requested, self.started) {
            Phase::Queued
        } else if self.started.is_some() && !later(self.finished, self.started) {
            Phase::Running
        } else {
            Phase::Idle
        }
    }
}

#[derive(Default)]
pub struct Activity {
    entries: Mutex<HashMap<(Kind, String), Entry>>,
}

impl Activity {
    fn update(&self, kind: Kind, name: &str, f: impl FnOnce(&mut Entry)) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        f(entries.entry((kind, name.to_string())).or_default());
    }

    pub fn requested(&self, kind: Kind, name: &str, at: Timestamp) {
        self.update(kind, name, |e| e.requested = Some(at));
    }

    pub fn started(&self, kind: Kind, name: &str, at: Timestamp) {
        self.update(kind, name, |e| e.started = Some(at));
    }

    pub fn finished(&self, kind: Kind, name: &str, at: Timestamp, error: Option<String>) {
        self.update(kind, name, |e| {
            e.finished = Some(at);
            e.error = error;
        });
    }

    pub fn excluded(&self, kind: Kind, name: &str, projects: Vec<Excluded>) {
        self.update(kind, name, |e| e.excluded = Some(projects.into()));
    }

    pub fn ci(&self, kind: Kind, name: &str, files: ci::ByProject) {
        self.update(kind, name, |e| e.ci = Arc::new(files));
    }

    pub fn get(&self, kind: Kind, name: &str) -> Entry {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&(kind, name.to_string()))
            .cloned()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: i64) -> Timestamp {
        Timestamp::from_second(1_700_000_000 + s).unwrap()
    }

    #[test]
    fn phase_follows_request_start_and_finish() {
        let a = Activity::default();
        assert_eq!(a.get(Kind::Team, "t").phase(), Phase::Idle);

        a.requested(Kind::Team, "t", at(1));
        assert_eq!(a.get(Kind::Team, "t").phase(), Phase::Queued);

        a.started(Kind::Team, "t", at(2));
        assert_eq!(a.get(Kind::Team, "t").phase(), Phase::Running);

        a.requested(Kind::Team, "t", at(3));
        assert_eq!(a.get(Kind::Team, "t").phase(), Phase::Queued);

        a.started(Kind::Team, "t", at(4));
        a.finished(Kind::Team, "t", at(5), Some("boom".into()));
        let e = a.get(Kind::Team, "t");
        assert_eq!(e.phase(), Phase::Idle);
        assert_eq!(e.error.as_deref(), Some("boom"));

        a.started(Kind::Team, "t", at(6));
        a.finished(Kind::Team, "t", at(7), None);
        assert_eq!(a.get(Kind::Team, "t").error, None);
        assert_eq!(a.get(Kind::Organization, "t").phase(), Phase::Idle);
    }

    #[test]
    fn a_request_and_start_in_the_same_instant_is_running() {
        let a = Activity::default();
        a.requested(Kind::Team, "t", at(1));
        a.started(Kind::Team, "t", at(1));
        assert_eq!(a.get(Kind::Team, "t").phase(), Phase::Running);
    }
}
