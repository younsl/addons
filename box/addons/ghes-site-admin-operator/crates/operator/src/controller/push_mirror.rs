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
use crate::console::Kind;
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

async fn read_ci_files(
    mirror: &PushMirror,
    mirroring: &sync::push_mirror::Mirroring,
    ctx: &Context,
    sources: &[sync::ci::Source],
) {
    let name = mirror.name_any();
    let known = ctx.activity.get(Kind::PushMirror, &name).ci;
    let org = &mirror.spec.ghes.organization;
    let files = sync::ci::look_up(&mirroring.gitlab, &ctx.github, org, sources, &known).await;
    ctx.activity.ci(Kind::PushMirror, &name, files);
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
        Ok(mut outcome) => {
            ctx.activity.excluded(
                Kind::PushMirror,
                &name,
                std::mem::take(&mut outcome.excluded),
            );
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
            read_ci_files(&mirror, mirroring, ctx, &outcome.sources).await;
            Ok(requeue(&mirror))
        }
        Err(stopped) => {
            let e = stopped.error;
            let mut s = status::mirror_failed(
                &prev,
                e.reason(),
                e.to_string(),
                generation,
                Timestamp::now(),
            );
            s.mirrored = i32::try_from(stopped.mirrors.len()).unwrap_or(i32::MAX);
            s.mirrors = stopped.mirrors;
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
    use crate::controller::testing::{Harness, harness, meta, reason};
    use kube::runtime::finalizer;
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    const GL: &str = "/gl/api/v4";

    fn object(name: &str, created: &str, finalizer: bool, deleting: bool, status: Value) -> Value {
        let mut o = json!({
            "apiVersion": "ghes-site-admin-operator.sh/v1alpha1", "kind": "PushMirror",
            "metadata": meta(name, created, finalizer, deleting),
            "spec": {"gitlab": {"group": "platform"}, "ghes": {"organization": "acme"}}
        });
        o["status"] = status;
        o
    }

    fn recorded() -> Value {
        json!({"credentialFingerprint": "fp", "mirrored": 2, "mirrors": [
            {"project": "platform/app", "projectId": 1, "mirrorId": 11, "repository": "app"},
            {"project": "platform/lib", "projectId": 2, "mirrorId": 12, "repository": "lib"}
        ]})
    }

    async fn run(h: &Harness, o: &Value) -> Result<Action, Error> {
        h.accept_patches("pushmirrors", o).await;
        reconcile(
            Arc::new(serde_json::from_value(o.clone()).unwrap()),
            h.ctx.clone(),
        )
        .await
    }

    async fn delete_mirror(h: &Harness, project: i64, mirror: i64, status: u16) {
        Mock::given(method("DELETE"))
            .and(path(format!(
                "{GL}/projects/{project}/remote_mirrors/{mirror}"
            )))
            .respond_with(ResponseTemplate::new(status))
            .expect(1)
            .mount(&h.server)
            .await;
    }

    #[tokio::test]
    async fn adds_the_finalizer_before_touching_gitlab() {
        let h = harness(true).await;
        h.fail_upstream().await;
        let o = object("platform", "2026-12-01T00:00:00Z", false, false, json!({}));
        assert_eq!(run(&h, &o).await.unwrap(), Action::await_change());
        let patches = h.finalizer_patches("pushmirrors").await;
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0][1]["op"], "add");
        assert_eq!(patches[0][1]["value"], json!([FINALIZER]));
        assert_eq!(h.upstream_calls().await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn not_configured_keeps_the_mirrors_and_reports_it() {
        let h = harness(false).await;
        let o = object("platform", "2026-12-01T00:00:00Z", true, false, recorded());
        let action = run(&h, &o).await.unwrap();
        assert_eq!(action, Action::requeue(Duration::from_secs(300)));
        let patches = h.status_patches("pushmirrors").await;
        assert_eq!(reason(&patches[0]), "NotConfigured");
        assert_eq!(patches[0]["mirrors"].as_array().map(Vec::len), Some(2));
        assert_eq!(h.upstream_calls().await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn the_newer_resource_for_an_organization_drops_its_claim() {
        let mut h = harness(true).await;
        h.fail_upstream().await;
        let older = object("first", "2026-12-01T00:00:00Z", true, false, json!({}));
        let newer = object("second", "2026-12-02T00:00:00Z", true, false, recorded());
        h.know_push_mirror(&serde_json::from_value(older).unwrap());
        run(&h, &newer).await.unwrap();
        let patches = h.status_patches("pushmirrors").await;
        assert_eq!(reason(&patches[0]), "Conflict");
        assert!(
            patches[0]["conditions"][0]["message"]
                .as_str()
                .unwrap()
                .contains("first")
        );
        assert_eq!(patches[0].get("mirrors"), None);
        assert_eq!(patches[0].get("credentialFingerprint"), None);
        assert_eq!(h.upstream_calls().await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_failed_pass_is_recorded_and_retried() {
        let h = harness(true).await;
        Mock::given(method("GET"))
            .and(path(format!("{GL}/groups/platform")))
            .respond_with(ResponseTemplate::new(404))
            .mount(&h.server)
            .await;
        let o = object("platform", "2026-12-01T00:00:00Z", true, false, recorded());
        let err = run(&h, &o).await.unwrap_err();
        assert!(
            matches!(&err, Error::Finalizer(f) if matches!(**f, finalizer::Error::ApplyFailed(_))),
            "{err:?}"
        );
        let patches = h.status_patches("pushmirrors").await;
        assert_eq!(reason(&patches[0]), "GroupNotFound");
        assert_eq!(patches[0]["mirrors"].as_array().map(Vec::len), Some(2));
        assert_eq!(patches[0]["credentialFingerprint"], "fp");
    }

    #[tokio::test]
    async fn a_status_write_failure_does_not_hide_the_sync_error() {
        let h = harness(true).await;
        Mock::given(method("PATCH"))
            .and(path("/apis/ghes-site-admin-operator.sh/v1alpha1/pushmirrors/platform/status"))
            .respond_with(ResponseTemplate::new(500).set_body_json(json!({
                "kind": "Status", "apiVersion": "v1", "status": "Failure", "message": "etcd", "code": 500
            })))
            .with_priority(1)
            .mount(&h.server)
            .await;
        h.fail_upstream().await;
        let o = object("platform", "2026-12-01T00:00:00Z", true, false, json!({}));
        let err = run(&h, &o).await.unwrap_err();
        let Error::Finalizer(f) = &err else {
            panic!("{err:?}")
        };
        let finalizer::Error::ApplyFailed(Error::Sync(e)) = f.as_ref() else {
            panic!("{err:?}")
        };
        assert_eq!(e.reason(), "GitLabError");
    }

    #[tokio::test]
    async fn a_synced_pass_writes_the_counts() {
        let h = harness(true).await;
        Mock::given(method("GET"))
            .and(path(format!("{GL}/groups/platform")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"id": 9, "full_path": "platform"})),
            )
            .mount(&h.server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{GL}/groups/9/projects")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id": 5, "path": "old", "path_with_namespace": "platform/old"}
            ])))
            .mount(&h.server)
            .await;
        let mut o = object("platform", "2026-12-01T00:00:00Z", true, false, json!({}));
        o["spec"]["gitlab"]["exclude"] = json!(["old"]);
        let action = run(&h, &o).await.unwrap();
        assert_eq!(action, Action::requeue(Duration::from_secs(300)));
        let patches = h.status_patches("pushmirrors").await;
        assert_eq!(reason(&patches[0]), "Synced");
        assert_eq!(
            (
                patches[0]["projects"].clone(),
                patches[0]["mirrored"].clone()
            ),
            (json!(0), json!(0))
        );
        assert_eq!(patches[0]["observedGeneration"], 3);
        assert_eq!(patches[0]["groupId"], 9);
        assert!(patches[0]["credentialFingerprint"].is_string());
        let entry = h.ctx.activity.get(Kind::PushMirror, "platform");
        assert!(entry.ci["platform/old"].gitlab.is_some());
        let excluded = entry.excluded;
        let excluded: Vec<_> = excluded
            .iter()
            .flat_map(|e| e.iter())
            .map(|e| e.project.as_str())
            .collect();
        assert_eq!(excluded, ["platform/old"]);
    }

    #[tokio::test]
    async fn deleting_removes_every_mirror_then_the_finalizer() {
        let h = harness(true).await;
        delete_mirror(&h, 1, 11, 204).await;
        delete_mirror(&h, 2, 12, 404).await;
        let o = object("platform", "2026-12-01T00:00:00Z", true, true, recorded());
        assert_eq!(run(&h, &o).await.unwrap(), Action::await_change());
        let patches = h.finalizer_patches("pushmirrors").await;
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0][1]["op"], "remove");
    }

    #[tokio::test]
    async fn a_failed_mirror_removal_keeps_the_finalizer() {
        let h = harness(true).await;
        delete_mirror(&h, 1, 11, 500).await;
        let o = object("platform", "2026-12-01T00:00:00Z", true, true, recorded());
        let err = run(&h, &o).await.unwrap_err();
        assert!(
            matches!(&err, Error::Finalizer(f) if matches!(**f, finalizer::Error::CleanupFailed(_))),
            "{err:?}"
        );
        assert_eq!(
            h.finalizer_patches("pushmirrors").await,
            Vec::<Value>::new()
        );
    }

    #[tokio::test]
    async fn deleting_without_gitlab_or_mirrors_releases_the_finalizer() {
        for (gitlab, status) in [(false, recorded()), (true, json!({}))] {
            let h = harness(gitlab).await;
            h.fail_upstream().await;
            let o = object("platform", "2026-12-01T00:00:00Z", true, true, status);
            assert_eq!(run(&h, &o).await.unwrap(), Action::await_change());
            assert_eq!(h.upstream_calls().await, Vec::<String>::new());
            assert_eq!(h.finalizer_patches("pushmirrors").await.len(), 1);
        }
    }
}
