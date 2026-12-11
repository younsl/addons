//! Reconciles `Organization` resources. Deleting one leaves every role on
//! GitHub as it is, so there is no finalizer.

use std::sync::Arc;
use std::time::Instant;

use k8s_openapi::jiff::Timestamp;
use kube::runtime::controller::Action;
use kube::{Api, ResourceExt as _};
use tracing::{info, warn};

use super::{Context, Error, conflict, patch_status, status};
use crate::crd::Organization;
use crate::sync;

async fn apply(
    org: &Organization,
    ctx: &Context,
    api: &Api<Organization>,
) -> Result<Action, Error> {
    let name = org.name_any();
    let generation = org.metadata.generation;
    let prev = org.status.clone().unwrap_or_default();

    if let Some(owner) =
        conflict::owner_other_than(org, &ctx.organizations.state(), conflict::org_key)
    {
        warn!(organization = %name, owner = %owner, "Another Organization resource already manages this organization");
        let mut s = status::org_failed(
            &prev,
            "Conflict",
            format!(
                "Organization {owner} already manages {}",
                org.spec.organization
            ),
            generation,
            Timestamp::now(),
        );
        s.applied_owners.clear();
        s.organization_roles.clear();
        if s != prev {
            patch_status(api, &name, &s).await?;
        }
        return Ok(ctx.requeue(false));
    }

    match sync::organization::apply(
        &ctx.github,
        &org.spec,
        &prev.applied_owners,
        &prev.organization_roles,
    )
    .await
    {
        Ok(outcome) => {
            ctx.metrics
                .membership_changed("organization", "set_role", outcome.changed);
            if outcome.changed > 0 {
                info!(organization = %name, changed = outcome.changed, "Synced organization roles");
            }
            for w in &outcome.waiting {
                info!(organization = %name, login = %w.login, reason = %w.reason, "Waiting for the account before adding it to the organization");
            }
            for f in &outcome.failed {
                warn!(organization = %name, login = %f.login, reason = %f.reason, "Could not apply organization role");
            }
            let s = status::org_synced(&prev, &outcome, generation, Timestamp::now());
            patch_status(api, &name, &s).await?;
            Ok(ctx.requeue(!outcome.waiting.is_empty()))
        }
        Err(e) => {
            let s = status::org_failed(
                &prev,
                e.reason(),
                e.to_string(),
                generation,
                Timestamp::now(),
            );
            if let Err(pe) = patch_status(api, &name, &s).await {
                warn!(organization = %name, "Failed to record the sync error in status, {pe}");
            }
            Err(e.into())
        }
    }
}

pub async fn reconcile(org: Arc<Organization>, ctx: Arc<Context>) -> Result<Action, Error> {
    let started = Instant::now();
    let api: Api<Organization> = Api::all(ctx.client.clone());
    let result = apply(&org, &ctx, &api).await;
    ctx.metrics.reconciled(
        "Organization",
        result.is_ok(),
        started.elapsed().as_secs_f64(),
    );
    result
}
