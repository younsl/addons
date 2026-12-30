//! Reconciles `Team`, `Organization`, `PushMirror`, and `ActionsSync`
//! resources against GitHub Enterprise Server and GitLab.

pub mod actions_sync;
mod conflict;
pub mod organization;
pub mod push_mirror;
mod status;
pub mod team;
#[cfg(test)]
mod testing;

use std::fmt::Debug;
use std::sync::Arc;
use std::time::Duration;

use kube::api::{Patch, PatchParams};
use kube::runtime::controller::Action;
use kube::runtime::finalizer;
use kube::runtime::reflector::Store;
use kube::{Api, Resource, ResourceExt};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use tracing::warn;

use crate::console::Activity;
use crate::crd::{ActionsSync, Organization, PushMirror, Team};
use crate::github;
use crate::sync::{self, actions_sync::Syncing, push_mirror::Mirroring};
use crate::telemetry::metrics::Metrics;

pub use status::READY;

const MANAGER: &str = "ghes-site-admin-operator";
const ERROR_REQUEUE: Duration = Duration::from_mins(1);

pub struct Context {
    pub client: kube::Client,
    pub github: github::Client,
    pub teams: Store<Team>,
    pub organizations: Store<Organization>,
    pub push_mirrors: Store<PushMirror>,
    pub actions_syncs: Store<ActionsSync>,
    /// `None` when GitLab is not configured.
    pub mirroring: Option<Arc<Mirroring>>,
    pub actions: Arc<Syncing>,
    pub metrics: Arc<Metrics>,
    pub activity: Arc<Activity>,
    pub resync: Duration,
    pub waiting_resync: Duration,
}

impl Context {
    /// A resource with users waiting for their first sign-in comes back
    /// sooner, so they are added soon after the account appears.
    fn requeue(&self, waiting: bool) -> Action {
        if waiting {
            Action::requeue(self.waiting_resync.min(self.resync))
        } else {
            Action::requeue(self.resync)
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("kubernetes API: {0}")]
    Kube(#[from] kube::Error),

    #[error(transparent)]
    Sync(#[from] sync::Error),

    #[error("finalizer: {0}")]
    Finalizer(#[source] Box<finalizer::Error<Self>>),
}

impl Error {
    fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::Sync(e) => e.retry_after(),
            Self::Finalizer(e) => match e.as_ref() {
                finalizer::Error::ApplyFailed(inner) | finalizer::Error::CleanupFailed(inner) => {
                    inner.retry_after()
                }
                _ => None,
            },
            Self::Kube(_) => None,
        }
    }
}

async fn patch_status<K>(
    api: &Api<K>,
    name: &str,
    status: &(impl Serialize + Sync),
) -> Result<(), kube::Error>
where
    K: Resource<DynamicType = ()> + Clone + DeserializeOwned + Debug,
{
    let patch = json!({
        "apiVersion": K::api_version(&()),
        "kind": K::kind(&()),
        "status": status,
    });
    api.patch_status(
        name,
        &PatchParams::apply(MANAGER).force(),
        &Patch::Apply(&patch),
    )
    .await?;
    Ok(())
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "signature required by kube::runtime::Controller::run"
)]
pub fn error_policy<K: Resource<DynamicType = ()>>(
    obj: Arc<K>,
    err: &Error,
    _ctx: Arc<Context>,
) -> Action {
    let delay = err.retry_after().unwrap_or(ERROR_REQUEUE);
    warn!(
        kind = %K::kind(&()),
        name = %obj.name_any(),
        retry_in_seconds = delay.as_secs(),
        "Reconcile failed, {err}"
    );
    Action::requeue(delay)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate_limited() -> sync::Error {
        sync::Error::GitHub(github::Error::RateLimited {
            method: "GET".into(),
            path: "/".into(),
            retry_after: Duration::from_secs(9),
        })
    }

    #[test]
    fn retry_after_unwraps_the_finalizer() {
        let direct = Error::Sync(rate_limited());
        assert_eq!(direct.retry_after(), Some(Duration::from_secs(9)));
        let wrapped = Error::Finalizer(Box::new(finalizer::Error::ApplyFailed(Error::Sync(
            rate_limited(),
        ))));
        assert_eq!(wrapped.retry_after(), Some(Duration::from_secs(9)));
        let other = Error::Sync(sync::Error::ParentNotFound("eng".into()));
        assert_eq!(other.retry_after(), None);
        let unnamed = Error::Finalizer(Box::new(finalizer::Error::UnnamedObject));
        assert_eq!(unnamed.retry_after(), None);
        let cleanup = Error::Finalizer(Box::new(finalizer::Error::CleanupFailed(Error::Sync(
            rate_limited(),
        ))));
        assert_eq!(cleanup.retry_after(), Some(Duration::from_secs(9)));
    }

    #[tokio::test]
    async fn waiting_users_come_back_sooner_but_never_later() {
        let h = testing::harness(false).await;
        assert_eq!(h.ctx.requeue(false), Action::requeue(testing::RESYNC));
        assert_eq!(
            h.ctx.requeue(true),
            Action::requeue(testing::WAITING_RESYNC)
        );

        let mut slow = testing::harness(false).await;
        let ctx = Arc::get_mut(&mut slow.ctx).unwrap();
        ctx.waiting_resync = Duration::from_hours(1);
        assert_eq!(slow.ctx.requeue(true), Action::requeue(testing::RESYNC));
    }

    #[tokio::test]
    async fn error_policy_waits_for_the_rate_limit_or_one_minute() {
        let h = testing::harness(false).await;
        let team: Arc<Team> = Arc::new(
            serde_json::from_value(json!({
                "apiVersion": "ghes-site-admin-operator.sh/v1alpha1", "kind": "Team",
                "metadata": {"name": "platform"},
                "spec": {"organization": "acme"}
            }))
            .unwrap(),
        );
        let limited = Error::Sync(rate_limited());
        assert_eq!(
            error_policy(team.clone(), &limited, h.ctx.clone()),
            Action::requeue(Duration::from_secs(9))
        );
        let other = Error::Sync(sync::Error::ParentNotFound("eng".into()));
        assert_eq!(
            error_policy(team, &other, h.ctx),
            Action::requeue(ERROR_REQUEUE)
        );
    }
}
