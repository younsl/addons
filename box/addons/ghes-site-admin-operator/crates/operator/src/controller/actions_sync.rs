//! Reconciles `ActionsSync` resources. Deleting one leaves every GHES
//! repository it copied into in place, so it needs no finalizer.

use std::sync::Arc;
use std::time::{Duration, Instant};

use k8s_openapi::jiff::Timestamp;
use kube::runtime::controller::Action;
use kube::{Api, ResourceExt as _};
use tracing::{info, warn};

use super::{Context, Error, conflict, patch_status, status};
use crate::crd::ActionsSync;
use crate::sync;

fn interval(s: &ActionsSync) -> Duration {
    Duration::from_secs(u64::from(s.spec.resync_interval_seconds))
}

async fn apply(
    actions: Arc<ActionsSync>,
    ctx: &Context,
    api: &Api<ActionsSync>,
) -> Result<Action, Error> {
    let name = actions.name_any();
    let generation = actions.metadata.generation;
    let prev = actions.status.clone().unwrap_or_default();
    let requeue = Action::requeue(interval(&actions));

    let missing = ctx.actions.missing_scopes();
    if !missing.is_empty() {
        let s = status::actions_failed(
            &prev,
            "MissingScopes",
            format!(
                "the GHES token lacks the {} scope needed to push actions",
                missing.join(" and ")
            ),
            generation,
            Timestamp::now(),
        );
        if s != prev {
            patch_status(api, &name, &s).await?;
        }
        return Ok(requeue);
    }

    let claimed = conflict::claimed_repositories(&actions, &ctx.actions_syncs.state());
    match sync::actions_sync::apply(
        &ctx.actions,
        &ctx.github,
        &actions.spec,
        &prev,
        &claimed,
        Timestamp::now(),
    )
    .await
    {
        Ok(outcome) => {
            ctx.metrics
                .actions_sync_changed("create_organization", outcome.organizations_created);
            ctx.metrics
                .actions_sync_changed("create_repository", outcome.repositories_created);
            ctx.metrics
                .actions_sync_changed("update_ref", outcome.refs_updated);
            if outcome.organizations_created + outcome.repositories_created + outcome.refs_updated
                > 0
            {
                info!(
                    actions_sync = %name,
                    organizations_created = outcome.organizations_created,
                    repositories_created = outcome.repositories_created,
                    refs_updated = outcome.refs_updated,
                    "Synced actions"
                );
            }
            for f in &outcome.failed {
                warn!(actions_sync = %name, repository = %f.repository, reason = %f.reason, "Could not sync repository");
            }
            let s = status::actions_synced(&prev, &outcome, generation, Timestamp::now());
            patch_status(api, &name, &s).await?;
            Ok(requeue)
        }
        Err(e) => {
            let s = status::actions_failed(
                &prev,
                e.reason(),
                e.to_string(),
                generation,
                Timestamp::now(),
            );
            if let Err(pe) = patch_status(api, &name, &s).await {
                warn!(actions_sync = %name, "Failed to record the sync error in status, {pe}");
            }
            Err(e.into())
        }
    }
}

pub async fn reconcile(actions: Arc<ActionsSync>, ctx: Arc<Context>) -> Result<Action, Error> {
    let started = Instant::now();
    let api: Api<ActionsSync> = Api::all(ctx.client.clone());
    let result = apply(actions, &ctx, &api).await;
    ctx.metrics.reconciled(
        "ActionsSync",
        result.is_ok(),
        started.elapsed().as_secs_f64(),
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_comes_from_the_spec() {
        let spec: crate::crd::ActionsSyncSpec = serde_json::from_value(serde_json::json!({
            "repositories": [{"name": "actions/checkout"}]
        }))
        .unwrap();
        let mut s = ActionsSync::new("actions", spec);
        assert_eq!(interval(&s), Duration::from_hours(1));
        s.spec.resync_interval_seconds = 600;
        assert_eq!(interval(&s), Duration::from_secs(600));
    }
}
