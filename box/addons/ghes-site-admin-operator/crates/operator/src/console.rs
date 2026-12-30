//! The web console API: sync status of every resource from the controllers'
//! caches, and manual sync requests fed into the controllers' queues. The
//! pages come from the `ghes-site-admin-operator-ui` crate.

pub mod activity;
mod api;
mod migration;
mod search;
pub mod tls;
pub mod trigger;
mod view;

use std::sync::{Arc, OnceLock};

use kube::runtime::reflector::Store;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::crd::{ActionsSync, Organization, PushMirror, Team};

pub use activity::Activity;
pub use api::serve;
pub use trigger::Triggers;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
pub enum Kind {
    #[serde(rename = "teams")]
    Team,
    #[serde(rename = "organizations")]
    Organization,
    #[serde(rename = "pushmirrors")]
    PushMirror,
    #[serde(rename = "actionssyncs")]
    ActionsSync,
}

impl Kind {
    pub const ALL: [Self; 4] = [
        Self::Team,
        Self::Organization,
        Self::PushMirror,
        Self::ActionsSync,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Team => "Team",
            Self::Organization => "Organization",
            Self::PushMirror => "PushMirror",
            Self::ActionsSync => "ActionsSync",
        }
    }

    pub const fn plural(self) -> &'static str {
        match self {
            Self::Team => "teams",
            Self::Organization => "organizations",
            Self::PushMirror => "pushmirrors",
            Self::ActionsSync => "actionssyncs",
        }
    }

    fn from_plural(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.plural() == s)
    }
}

/// Settings fixed at startup, shown before the controllers are up.
#[derive(Clone, Debug)]
pub struct Settings {
    pub ghes_url: String,
    pub gitlab_url: Option<String>,
    /// Where `ActionsSync` copies actions from.
    pub actions_source_url: String,
    pub manual_sync: bool,
}

/// The controllers' caches and queues, available once the preflight passed.
pub struct Live {
    pub teams: Store<Team>,
    pub organizations: Store<Organization>,
    pub push_mirrors: Store<PushMirror>,
    pub actions_syncs: Store<ActionsSync>,
    pub triggers: Triggers,
}

/// What the console routes share. `live` stays empty until the controllers
/// start, and the API answers 503 until then.
pub struct Console {
    pub settings: Settings,
    pub activity: Arc<Activity>,
    live: OnceLock<Live>,
}

impl Console {
    pub fn new(settings: Settings) -> Arc<Self> {
        Arc::new(Self {
            settings,
            activity: Arc::new(Activity::default()),
            live: OnceLock::new(),
        })
    }

    pub fn go_live(&self, live: Live) {
        let _ = self.live.set(live);
    }

    fn live(&self) -> Option<&Live> {
        self.live.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plurals_round_trip_and_match_serde() {
        for kind in Kind::ALL {
            assert_eq!(Kind::from_plural(kind.plural()), Some(kind));
            assert_eq!(
                serde_json::to_value(kind).unwrap(),
                serde_json::Value::String(kind.plural().into())
            );
        }
        assert_eq!(Kind::from_plural("Team"), None);
    }
}
