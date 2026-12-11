//! Reconciles `PushMirror` resources. Deleting one removes its GitLab push
//! mirrors through a finalizer and keeps the GHES repositories.

use std::sync::Arc;
use std::time::{Duration, Instant};

use k8s_openapi::jiff::Timestamp;
use kube::runtime::controller::Action;
use kube::runtime::finalizer::{Event, finalizer};
use kube::{Api, ResourceExt as _};
use tracing::{info, warn};

use super::team::FINALIZER;
use super::{Context, Error, conflict, patch_status, status};
use crate::crd::PushMirror;
use crate::sync;

const NOT_CONFIGURED: &str =
    "GitLab is not configured: set GITLAB_URL, GITLAB_TOKEN, and GHES_MIRROR_TOKEN";

/// The next pass after `spec.resyncIntervalSeconds`.
fn requeue(mirror: &PushMirror) -> Action {
    Action::requeue(interval(mirror))
}

fn interval(mirror: &PushMirror) -> Duration {
    Duration::from_secs(u64::from(mirror.spec.resync_interval_seconds))
}

async fn apply(
    mirror: Arc<PushMirror>,
    ctx: &Context,
    api: &Api<PushMirror>,
) -> Result<Action, Error> {
    let name = mirror.name_any();
    let generation = mirror.metadata.generation;
    let prev = mirror.status.clone().unwrap_or_default();

    if let Some(owner) =
        conflict::owner_other_than(&*mirror, &ctx.push_mirrors.state(), conflict::mirror_key)
    {
        warn!(push_mirror = %name, owner = %owner, "Another PushMirror resource already mirrors into this organization");
        let mut s = status::mirror_failed(
            &prev,
            "Conflict",
            format!(
                "PushMirror {owner} already mirrors into {}",
                mirror.spec.ghes.organization
            ),
            generation,
            Timestamp::now(),
        );
        s.mirrors.clear();
        s.credential_fingerprint = None;
        if s != prev {
            patch_status(api, &name, &s).await?;
        }
        return Ok(requeue(&mirror));
    }

    let Some(mirroring) = ctx.mirroring.as_deref() else {
        let s = status::mirror_failed(
            &prev,
            "NotConfigured",
            NOT_CONFIGURED.to_string(),
            generation,
            Timestamp::now(),
        );
        if s != prev {
            patch_status(api, &name, &s).await?;
        }
        return Ok(requeue(&mirror));
    };

    match sync::push_mirror::apply(mirroring, &ctx.github, &mirror.spec, &prev).await {
        Ok(outcome) => {
            ctx.metrics
                .mirror_changed("create_repository", outcome.repositories_created);
            ctx.metrics.mirror_changed("create", outcome.created);
            ctx.metrics.mirror_changed("update", outcome.updated);
            ctx.metrics.mirror_changed("delete", outcome.removed);
            if outcome.repositories_created + outcome.created + outcome.updated + outcome.removed
                > 0
            {
                info!(
                    push_mirror = %name,
                    repositories_created = outcome.repositories_created,
                    created = outcome.created,
                    updated = outcome.updated,
                    removed = outcome.removed,
                    "Synced push mirrors"
                );
            }
            for f in &outcome.failed {
                warn!(push_mirror = %name, project = %f.project, reason = %f.reason, "Could not mirror project");
            }
            let s = status::mirror_synced(
                &prev,
                &outcome,
                mirror.spec.gitlab.group.as_deref().unwrap_or("every group"),
                mirroring.fingerprint(),
                generation,
                Timestamp::now(),
            );
            patch_status(api, &name, &s).await?;
            Ok(requeue(&mirror))
        }
        Err(e) => {
            let s = status::mirror_failed(
                &prev,
                e.reason(),
                e.to_string(),
                generation,
                Timestamp::now(),
            );
            if let Err(pe) = patch_status(api, &name, &s).await {
                warn!(push_mirror = %name, "Failed to record the sync error in status, {pe}");
            }
            Err(e.into())
        }
    }
}

async fn cleanup(mirror: Arc<PushMirror>, ctx: &Context) -> Result<Action, Error> {
    let name = mirror.name_any();
    let Some(prev) = mirror.status.as_ref().filter(|s| !s.mirrors.is_empty()) else {
        return Ok(Action::await_change());
    };
    let Some(mirroring) = ctx.mirroring.as_deref() else {
        warn!(push_mirror = %name, mirrors = prev.mirrors.len(), "GitLab is not configured, left the push mirrors in place");
        return Ok(Action::await_change());
    };
    let removed = sync::push_mirror::remove(mirroring, prev).await?;
    ctx.metrics.mirror_changed("delete", removed);
    info!(push_mirror = %name, removed, "Removed push mirrors, repositories stay on GHES");
    Ok(Action::await_change())
}

pub async fn reconcile(mirror: Arc<PushMirror>, ctx: Arc<Context>) -> Result<Action, Error> {
    let started = Instant::now();
    let api: Api<PushMirror> = Api::all(ctx.client.clone());
    let result = finalizer(&api, FINALIZER, mirror, |event| async {
        match event {
            Event::Apply(m) => apply(m, &ctx, &api).await,
            Event::Cleanup(m) => cleanup(m, &ctx).await,
        }
    })
    .await
    .map_err(|e| Error::Finalizer(Box::new(e)));
    ctx.metrics.reconciled(
        "PushMirror",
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
        let spec: crate::crd::PushMirrorSpec = serde_json::from_value(serde_json::json!({
            "gitlab": {"group": "platform"},
            "ghes": {"organization": "acme"}
        }))
        .unwrap();
        let mut m = PushMirror::new("platform", spec);
        assert_eq!(interval(&m), Duration::from_secs(300));
        m.spec.resync_interval_seconds = 3600;
        assert_eq!(interval(&m), Duration::from_secs(3600));
    }
}
