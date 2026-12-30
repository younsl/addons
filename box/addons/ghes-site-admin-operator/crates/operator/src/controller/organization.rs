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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::testing::{Harness, RESYNC, harness, meta, reason};
    use serde_json::{Value, json};

    fn object(name: &str, created: &str, status: Value) -> Value {
        let mut o = json!({
            "apiVersion": "ghes-site-admin-operator.sh/v1alpha1", "kind": "Organization",
            "metadata": meta(name, created, false, false),
            "spec": {"organization": "acme", "owners": ["alice"]}
        });
        o["status"] = status;
        o
    }

    fn applied() -> Value {
        json!({"appliedOwners": ["alice"], "organizationRoles": [{"role": "security-manager", "users": ["bob"]}]})
    }

    async fn run(h: &Harness, o: &Value) -> Result<Action, Error> {
        h.accept_patches("organizations", o).await;
        reconcile(
            Arc::new(serde_json::from_value(o.clone()).unwrap()),
            h.ctx.clone(),
        )
        .await
    }

    #[tokio::test]
    async fn the_newer_resource_forgets_the_roles_it_applied() {
        let mut h = harness(false).await;
        h.fail_upstream().await;
        h.know_organization(
            &serde_json::from_value(object("first", "2026-12-01T00:00:00Z", json!({}))).unwrap(),
        );
        let newer = object("second", "2026-12-02T00:00:00Z", applied());
        assert_eq!(run(&h, &newer).await.unwrap(), Action::requeue(RESYNC));
        let patches = h.status_patches("organizations").await;
        assert_eq!(reason(&patches[0]), "Conflict");
        assert_eq!(patches[0].get("appliedOwners"), None);
        assert_eq!(patches[0].get("organizationRoles"), None);
        assert_eq!(h.upstream_calls().await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_failed_sync_keeps_what_was_applied() {
        let h = harness(false).await;
        h.fail_upstream().await;
        let o = object("acme", "2026-12-01T00:00:00Z", applied());
        let err = run(&h, &o).await.unwrap_err();
        assert!(matches!(err, Error::Sync(_)), "{err:?}");
        let patches = h.status_patches("organizations").await;
        assert_eq!(reason(&patches[0]), "GitHubError");
        assert_eq!(patches[0]["appliedOwners"], json!(["alice"]));
    }
}
