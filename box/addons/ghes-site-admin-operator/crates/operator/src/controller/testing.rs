//! A `Context` whose Kubernetes, GHES, and GitLab APIs are one mock server.

use std::sync::Arc;
use std::time::Duration;

use kube::Resource;
use kube::runtime::reflector::{self, Store, store::Writer};
use kube::runtime::watcher;
use prometheus_client::registry::Registry;
use serde_json::{Value, json};
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::Context;
use super::team::FINALIZER;
use crate::console::Activity;
use crate::crd::{ActionsSync, Organization, PushMirror, Team};
use crate::github::{self, Viewer};
use crate::sync::actions_sync::Syncing;
use crate::sync::push_mirror::Mirroring;
use crate::telemetry::metrics::Metrics;
use crate::{git, gitlab};

pub const RESYNC: Duration = Duration::from_mins(10);
pub const WAITING_RESYNC: Duration = Duration::from_mins(2);
const GROUP: &str = "/apis/ghes-site-admin-operator.sh/v1alpha1";

pub struct Harness {
    pub server: MockServer,
    pub ctx: Arc<Context>,
    teams: Writer<Team>,
    organizations: Writer<Organization>,
    push_mirrors: Writer<PushMirror>,
}

fn store<K>() -> (Store<K>, Writer<K>)
where
    K: Resource<DynamicType = ()> + Clone + 'static,
{
    reflector::store()
}

/// `gitlab` false leaves `PushMirror` unconfigured.
pub async fn harness(gitlab: bool) -> Harness {
    crate::install_crypto_provider();
    let server = MockServer::start().await;
    let uri = server.uri();
    let client = kube::Client::try_from(kube::Config::new(uri.parse().unwrap())).unwrap();
    let mirroring = gitlab.then(|| {
        Arc::new(
            Mirroring::new(
                gitlab::testing::client(&format!("{uri}/gl")),
                github::testing::client(&uri),
                &uri,
                "mirror-bot".into(),
                "s3cret".into(),
            )
            .unwrap(),
        )
    });
    let remote = |base: String| {
        git::Remote::new(git::Config {
            url: base,
            username: "bot".into(),
            token: None,
            ca_file: None,
        })
        .unwrap()
    };
    let actions = Syncing::new(
        remote(format!("{uri}/src")),
        remote(uri.clone()),
        Viewer {
            login: "bot".into(),
            site_admin: true,
            scopes: None,
        },
    );
    let (teams, team_writer) = store();
    let (organizations, org_writer) = store();
    let (push_mirrors, mirror_writer) = store();
    let (actions_syncs, _) = store::<ActionsSync>();
    let ctx = Arc::new(Context {
        client,
        github: github::testing::client(&uri),
        teams,
        organizations,
        push_mirrors,
        actions_syncs,
        mirroring,
        actions: Arc::new(actions),
        metrics: Arc::new(Metrics::new(&mut Registry::default())),
        activity: Arc::new(Activity::default()),
        resync: RESYNC,
        waiting_resync: WAITING_RESYNC,
    });
    Harness {
        server,
        ctx,
        teams: team_writer,
        organizations: org_writer,
        push_mirrors: mirror_writer,
    }
}

impl Harness {
    pub fn know_team(&mut self, t: &Team) {
        self.teams
            .apply_watcher_event(&watcher::Event::Apply(t.clone()));
    }

    pub fn know_organization(&mut self, o: &Organization) {
        self.organizations
            .apply_watcher_event(&watcher::Event::Apply(o.clone()));
    }

    pub fn know_push_mirror(&mut self, m: &PushMirror) {
        self.push_mirrors
            .apply_watcher_event(&watcher::Event::Apply(m.clone()));
    }

    /// Answers status and finalizer patches on `plural` with `object`.
    pub async fn accept_patches(&self, plural: &str, object: &Value) {
        Mock::given(method("PATCH"))
            .and(path_regex(format!("^{GROUP}/{plural}/[^/]+(/status)?$")))
            .respond_with(ResponseTemplate::new(200).set_body_json(object))
            .mount(&self.server)
            .await;
    }

    /// Any GHES or GitLab request not mounted otherwise fails with `500`.
    pub async fn fail_upstream(&self) {
        Mock::given(path_regex("^/(api/v3|gl/api/v4)/"))
            .respond_with(ResponseTemplate::new(500).set_body_json(json!({"message": "boom"})))
            .with_priority(10)
            .mount(&self.server)
            .await;
    }

    async fn requests(&self) -> Vec<Request> {
        self.server.received_requests().await.unwrap_or_default()
    }

    /// The bodies of the status patches sent for `plural`, in order.
    pub async fn status_patches(&self, plural: &str) -> Vec<Value> {
        let want = format!("{GROUP}/{plural}/");
        self.requests()
            .await
            .into_iter()
            .filter(|r| {
                r.method.as_str() == "PATCH"
                    && r.url.path().starts_with(&want)
                    && r.url.path().ends_with("/status")
            })
            .map(|r| r.body_json::<Value>().unwrap()["status"].clone())
            .collect()
    }

    /// The JSON patches sent to the object itself, which carry finalizers.
    pub async fn finalizer_patches(&self, plural: &str) -> Vec<Value> {
        let want = format!("{GROUP}/{plural}/");
        self.requests()
            .await
            .into_iter()
            .filter(|r| {
                r.method.as_str() == "PATCH"
                    && r.url.path().starts_with(&want)
                    && !r.url.path().ends_with("/status")
            })
            .map(|r| r.body_json::<Value>().unwrap())
            .collect()
    }

    /// Requests that reached GHES or GitLab.
    pub async fn upstream_calls(&self) -> Vec<String> {
        self.requests()
            .await
            .into_iter()
            .filter(|r| {
                let p = r.url.path();
                p.starts_with("/api/v3/") || p.starts_with("/gl/api/v4/")
            })
            .map(|r| format!("{} {}", r.method, r.url.path()))
            .collect()
    }
}

/// Object metadata: `finalizer` adds ours, `deleting` sets a deletion time.
pub fn meta(name: &str, created: &str, finalizer: bool, deleting: bool) -> Value {
    let mut m = json!({"name": name, "creationTimestamp": created, "generation": 3});
    if finalizer {
        m["finalizers"] = json!([FINALIZER]);
    }
    if deleting {
        m["deletionTimestamp"] = json!("2026-12-16T00:00:00Z");
    }
    m
}

pub fn reason(status: &Value) -> &str {
    status["conditions"][0]["reason"]
        .as_str()
        .unwrap_or_default()
}
