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
