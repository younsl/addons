//! Reconciles `Team` resources.

use std::sync::Arc;
use std::time::Instant;

use k8s_openapi::jiff::Timestamp;
use kube::runtime::controller::Action;
use kube::runtime::finalizer::{Event, finalizer};
use kube::{Api, ResourceExt as _};
use tracing::{info, warn};

use super::{Context, Error, conflict, patch_status, status};
use crate::crd::{DeletionPolicy, Team};
use crate::sync;

pub const FINALIZER: &str = "ghes-site-admin-operator.sh/cleanup";

async fn apply(team: Arc<Team>, ctx: &Context, api: &Api<Team>) -> Result<Action, Error> {
    let name = team.name_any();
    let generation = team.metadata.generation;
    let prev = team.status.clone().unwrap_or_default();

    if let Some(owner) = conflict::owner_other_than(&*team, &ctx.teams.state(), conflict::team_key)
    {
        warn!(team = %name, owner = %owner, "Another Team resource already manages this team");
        let mut s = status::team_failed(
            &prev,
            "Conflict",
            format!(
                "Team {owner} already manages {} in {}",
                team.team_name(),
                team.spec.organization
            ),
            generation,
            Timestamp::now(),
        );
        s.id = None;
        s.slug = None;
        s.url = None;
        if s != prev {
            patch_status(api, &name, &s).await?;
        }
        return Ok(ctx.requeue(false));
    }

    match sync::team::apply(
        &ctx.github,
        &team.spec,
        &team.team_name(),
        prev.slug.as_deref(),
    )
    .await
    {
        Ok(outcome) => {
            ctx.metrics.membership_changed("team", "add", outcome.added);
            ctx.metrics
                .membership_changed("team", "remove", outcome.removed);
            if outcome.created {
                info!(team = %name, slug = %outcome.team.slug, "Created team");
            } else if outcome.updated {
                info!(team = %name, slug = %outcome.team.slug, "Updated team settings");
            }
            if outcome.added + outcome.removed > 0 {
                info!(
                    team = %name,
                    slug = %outcome.team.slug,
                    added = outcome.added,
                    removed = outcome.removed,
                    "Synced team memberships"
                );
            }
            for w in &outcome.waiting {
                info!(team = %name, login = %w.login, reason = %w.reason, "Waiting for the account before adding it to the team");
            }
            for f in &outcome.failed {
                warn!(team = %name, login = %f.login, reason = %f.reason, "Could not apply team membership");
            }
            let s = status::team_synced(&prev, &outcome, generation, Timestamp::now());
            patch_status(api, &name, &s).await?;
            Ok(ctx.requeue(!outcome.waiting.is_empty()))
        }
        Err(e) => {
            let s = status::team_failed(
                &prev,
                e.reason(),
                e.to_string(),
                generation,
                Timestamp::now(),
            );
            if let Err(pe) = patch_status(api, &name, &s).await {
                warn!(team = %name, "Failed to record the sync error in status, {pe}");
            }
            Err(e.into())
        }
    }
}

async fn cleanup(team: Arc<Team>, ctx: &Context) -> Result<Action, Error> {
    let name = team.name_any();
    let slug = team.status.as_ref().and_then(|s| s.slug.as_deref());
    match (team.spec.deletion_policy, slug) {
        (DeletionPolicy::Delete, Some(slug)) => {
            ctx.github
                .delete_team(&team.spec.organization, slug)
                .await
                .map_err(sync::Error::from)?;
            info!(team = %name, slug = %slug, "Deleted team");
        }
        (DeletionPolicy::Orphan, Some(slug)) => {
            info!(team = %name, slug = %slug, "Left team in place, deletionPolicy is Orphan");
        }
        (_, None) => {}
    }
    Ok(Action::await_change())
}

pub async fn reconcile(team: Arc<Team>, ctx: Arc<Context>) -> Result<Action, Error> {
    let started = Instant::now();
    let api: Api<Team> = Api::all(ctx.client.clone());
    let result = finalizer(&api, FINALIZER, team, |event| async {
        match event {
            Event::Apply(t) => apply(t, &ctx, &api).await,
            Event::Cleanup(t) => cleanup(t, &ctx).await,
        }
    })
    .await
    .map_err(|e| Error::Finalizer(Box::new(e)));
    ctx.metrics
        .reconciled("Team", result.is_ok(), started.elapsed().as_secs_f64());
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::testing::{Harness, harness, meta, reason};
    use kube::runtime::finalizer;
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    fn object(name: &str, created: &str, deleting: bool, policy: &str, status: Value) -> Value {
        let mut o = json!({
            "apiVersion": "ghes-site-admin-operator.sh/v1alpha1", "kind": "Team",
            "metadata": meta(name, created, true, deleting),
            "spec": {"organization": "acme", "name": "Platform", "deletionPolicy": policy}
        });
        o["status"] = status;
        o
    }

    fn known() -> Value {
        json!({"id": 7, "slug": "platform", "url": "https://github.example.com/orgs/acme/teams/platform"})
    }

    async fn run(h: &Harness, o: &Value) -> Result<Action, Error> {
        h.accept_patches("teams", o).await;
        reconcile(
            Arc::new(serde_json::from_value(o.clone()).unwrap()),
            h.ctx.clone(),
        )
        .await
    }

    async fn delete_team(h: &Harness, status: u16, times: u64) {
        Mock::given(method("DELETE"))
            .and(path("/api/v3/orgs/acme/teams/platform"))
            .respond_with(ResponseTemplate::new(status))
            .expect(times)
            .mount(&h.server)
            .await;
    }

    #[tokio::test]
    async fn delete_policy_removes_the_team_then_the_finalizer() {
        let h = harness(false).await;
        delete_team(&h, 204, 1).await;
        let o = object("platform", "2026-12-01T00:00:00Z", true, "Delete", known());
        assert_eq!(run(&h, &o).await.unwrap(), Action::await_change());
        assert_eq!(h.finalizer_patches("teams").await.len(), 1);
    }

    #[tokio::test]
    async fn orphan_policy_and_unknown_teams_are_left_on_ghes() {
        for (policy, status) in [("Orphan", known()), ("Delete", json!({}))] {
            let h = harness(false).await;
            h.fail_upstream().await;
            let o = object("platform", "2026-12-01T00:00:00Z", true, policy, status);
            assert_eq!(run(&h, &o).await.unwrap(), Action::await_change());
            assert_eq!(h.upstream_calls().await, Vec::<String>::new());
            assert_eq!(h.finalizer_patches("teams").await.len(), 1);
        }
    }

    #[tokio::test]
    async fn a_failed_team_deletion_keeps_the_finalizer() {
        let h = harness(false).await;
        delete_team(&h, 502, 1).await;
        let o = object("platform", "2026-12-01T00:00:00Z", true, "Delete", known());
        let err = run(&h, &o).await.unwrap_err();
        assert!(
            matches!(&err, Error::Finalizer(f) if matches!(**f, finalizer::Error::CleanupFailed(_))),
            "{err:?}"
        );
        assert_eq!(h.finalizer_patches("teams").await, Vec::<Value>::new());
    }

    #[tokio::test]
    async fn the_newer_resource_for_a_team_forgets_it_and_never_deletes_it() {
        let mut h = harness(false).await;
        h.fail_upstream().await;
        let older = object("first", "2026-12-01T00:00:00Z", false, "Delete", json!({}));
        h.know_team(&serde_json::from_value(older).unwrap());
        let newer = object("second", "2026-12-02T00:00:00Z", false, "Delete", known());
        assert_eq!(
            run(&h, &newer).await.unwrap(),
            Action::requeue(crate::controller::testing::RESYNC)
        );
        let patches = h.status_patches("teams").await;
        assert_eq!(reason(&patches[0]), "Conflict");
        for field in ["id", "slug", "url"] {
            assert_eq!(patches[0].get(field), None, "{field}");
        }
        assert_eq!(h.upstream_calls().await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_failed_sync_is_recorded_and_retried() {
        let h = harness(false).await;
        h.fail_upstream().await;
        let o = object("platform", "2026-12-01T00:00:00Z", false, "Orphan", known());
        let err = run(&h, &o).await.unwrap_err();
        assert!(
            matches!(&err, Error::Finalizer(f) if matches!(**f, finalizer::Error::ApplyFailed(_))),
            "{err:?}"
        );
        let patches = h.status_patches("teams").await;
        assert_eq!(reason(&patches[0]), "GitHubError");
        assert_eq!(patches[0]["slug"], "platform");
    }
}
