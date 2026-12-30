//! The console's JSON API and the server that also hosts its pages.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use k8s_openapi::jiff::Timestamp;
use kube::ResourceExt as _;
use kube::runtime::reflector::{ObjectRef, Store};
use rustls::ServerConfig;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tracing::info;
use utoipa::{IntoParams, OpenApi, ToSchema};

use super::activity::{Activity, Phase};
use super::migration::{Group, Level, Migration, Stage, Stages};
use super::search::Search;
use super::view::{self, Detail, Filter, Links, Summary, View};
use super::{Console, Kind, Live, trigger};
use crate::{BUILD_DATE, COMMIT, VERSION, github};

/// Cross-site forms cannot set a custom header, and the console answers no
/// CORS preflight, so requiring one keeps other sites from posting a sync.
pub const SYNC_HEADER: &str = "x-requested-by";
const DEFAULT_LIMIT: usize = 500;
const MAX_LIMIT: usize = 5000;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "ghes-site-admin-operator console API",
        description = "Sync status of Team, Organization, PushMirror, and ActionsSync resources, read from the operator's caches, and manual sync requests. POST routes need the `X-Requested-By` header. The console pages at `/` are not described here.",
        license(name = "Apache-2.0")
    ),
    paths(info, list, detail, sync_one, sync_kind, openapi),
    components(schemas(
        Info,
        ResourceList,
        Summary,
        Detail,
        SyncAccepted,
        ErrorBody,
        Kind,
        Phase,
        view::State,
        view::Tone,
        view::Count,
        view::ActivityView,
        view::Meta,
        view::Row,
        view::CiFiles,
        view::Columns,
        view::ConditionView,
        view::TeamPath,
        view::TeamNode,
        Stage,
        Stages,
        Migration,
        Level,
        Group
    ))
)]
pub struct ApiDoc;

#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    error: String,
}

#[derive(Debug)]
pub struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(ErrorBody { error: self.1 })).into_response()
    }
}

fn not_found(kind: Kind, name: &str) -> ApiError {
    ApiError(
        StatusCode::NOT_FOUND,
        format!("{} {name} not found", kind.label()),
    )
}

fn live(c: &Console) -> Result<&Live, ApiError> {
    c.live().ok_or_else(|| {
        ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "the operator is starting, its controllers are not running yet".into(),
        )
    })
}

fn kind(plural: &str) -> Result<Kind, ApiError> {
    Kind::from_plural(plural).ok_or_else(|| {
        ApiError(
            StatusCode::NOT_FOUND,
            format!(
                "unknown kind {plural}, expected teams, organizations, pushmirrors, or actionssyncs"
            ),
        )
    })
}

fn search(q: Option<&str>) -> Result<Search, ApiError> {
    Search::parse(q).map_err(|e| ApiError(StatusCode::BAD_REQUEST, e))
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    version: &'static str,
    commit: &'static str,
    build_date: &'static str,
    /// The GHES web address.
    ghes_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    gitlab_url: Option<String>,
    /// Whether this operator accepts manual sync requests.
    manual_sync: bool,
    /// Whether the controllers are running.
    ready: bool,
}

/// Operator version, endpoints, and whether manual sync is on.
#[utoipa::path(get, path = "/api/v1/info", responses((status = 200, body = Info)))]
async fn info(State(c): State<Arc<Console>>) -> Json<Info> {
    Json(Info {
        version: VERSION,
        commit: COMMIT,
        build_date: BUILD_DATE,
        ghes_url: github::web_root(&c.settings.ghes_url),
        gitlab_url: c.settings.gitlab_url.clone(),
        manual_sync: c.settings.manual_sync,
        ready: c.live().is_some(),
    })
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct ListQuery {
    /// Only this kind.
    kind: Option<Kind>,
    /// Plain text matches name, target, or reason as a substring, `/re/` as
    /// a case-insensitive regex.
    q: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ResourceList {
    items: Vec<Summary>,
    /// Resources before the search.
    total: usize,
}

fn summaries<R>(store: &Store<R>, activity: &Activity) -> Vec<Summary>
where
    R: View + Clone + 'static,
{
    store
        .state()
        .iter()
        .map(|r| view::summary(r.as_ref(), &activity.get(R::KIND, &r.name_any())))
        .collect()
}

fn teams(live: &Live, activity: &Activity) -> Vec<Summary> {
    let teams = live.teams.state();
    let mut paths = view::team_paths(&teams);
    teams
        .iter()
        .map(|t| {
            let name = t.name_any();
            let mut s = view::summary(t.as_ref(), &activity.get(Kind::Team, &name));
            s.team = paths.remove(&name);
            s
        })
        .collect()
}

fn all_of(live: &Live, activity: &Activity, kind: Kind) -> Vec<Summary> {
    match kind {
        Kind::Team => teams(live, activity),
        Kind::Organization => summaries(&live.organizations, activity),
        Kind::PushMirror => summaries(&live.push_mirrors, activity),
        Kind::ActionsSync => summaries(&live.actions_syncs, activity),
    }
}

/// Every resource, or those of one kind, as summaries.
#[utoipa::path(
    get,
    path = "/api/v1/resources",
    params(ListQuery),
    responses(
        (status = 200, body = ResourceList),
        (status = 400, description = "Invalid pattern", body = ErrorBody),
        (status = 503, description = "Controllers not running yet", body = ErrorBody)
    )
)]
async fn list(
    State(c): State<Arc<Console>>,
    Query(q): Query<ListQuery>,
) -> Result<Json<ResourceList>, ApiError> {
    let live = live(&c)?;
    let search = search(q.q.as_deref())?;
    let kinds = q.kind.map_or_else(|| Kind::ALL.to_vec(), |k| vec![k]);
    let mut items: Vec<Summary> = kinds
        .into_iter()
        .flat_map(|k| all_of(live, &c.activity, k))
        .collect();
    let total = items.len();
    items.retain(|s| s.matches(&search));
    items.sort_by(|a, b| {
        let rank = |k: Kind| Kind::ALL.iter().position(|x| *x == k);
        rank(a.kind)
            .cmp(&rank(b.kind))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(Json(ResourceList { items, total }))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct DetailQuery {
    /// Filters the rows: plain text as a substring, `/re/` as a
    /// case-insensitive regex.
    q: Option<String>,
    /// Push mirrors only: the GitLab group to open, the source by default.
    group: Option<String>,
    /// Push mirrors only: projects at this stage, from every group below.
    stage: Option<Stage>,
    /// Most rows returned, 500 by default and 5000 at most.
    limit: Option<usize>,
}

fn find<R>(store: &Store<R>, name: &str) -> Option<Arc<R>>
where
    R: View + Clone + 'static,
{
    store.get(&ObjectRef::new(name))
}

/// One resource with its settings, conditions, and row table.
#[utoipa::path(
    get,
    path = "/api/v1/resources/{kind}/{name}",
    params(
        ("kind" = Kind, Path, description = "teams, organizations, pushmirrors, or actionssyncs"),
        ("name" = String, Path, description = "metadata.name"),
        DetailQuery
    ),
    responses(
        (status = 200, body = Detail),
        (status = 400, description = "Invalid pattern", body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 503, description = "Controllers not running yet", body = ErrorBody)
    )
)]
async fn detail(
    State(c): State<Arc<Console>>,
    Path((plural, name)): Path<(String, String)>,
    Query(q): Query<DetailQuery>,
) -> Result<Json<Detail>, ApiError> {
    let kind = kind(&plural)?;
    let live = live(&c)?;
    let search = search(q.q.as_deref())?;
    let filter = Filter {
        search,
        group: q.group,
        stage: q.stage,
        limit: q.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT),
    };
    let entry = c.activity.get(kind, &name);
    let links = Links::new(&c.settings);
    let d = match kind {
        Kind::Team => find(&live.teams, &name).map(|r| {
            let mut d = view::detail(&*r, &entry, &links, &filter);
            d.summary.team = view::team_paths(&live.teams.state()).remove(&name);
            d
        }),
        Kind::Organization => {
            find(&live.organizations, &name).map(|r| view::detail(&*r, &entry, &links, &filter))
        }
        Kind::PushMirror => {
            find(&live.push_mirrors, &name).map(|r| view::detail(&*r, &entry, &links, &filter))
        }
        Kind::ActionsSync => {
            find(&live.actions_syncs, &name).map(|r| view::detail(&*r, &entry, &links, &filter))
        }
    };
    d.map(Json).ok_or_else(|| not_found(kind, &name))
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncAccepted {
    kind: Kind,
    /// The resources queued for a sync.
    names: Vec<String>,
}

fn may_sync(c: &Console, headers: &HeaderMap) -> Result<(), ApiError> {
    if !c.settings.manual_sync {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "manual sync is turned off on this operator".into(),
        ));
    }
    if !headers.contains_key(SYNC_HEADER) {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "a sync request needs the X-Requested-By header".into(),
        ));
    }
    Ok(())
}

fn queue(
    c: &Console,
    live: &Live,
    kind: Kind,
    names: Vec<String>,
) -> Result<SyncAccepted, ApiError> {
    let now = Timestamp::now();
    for name in &names {
        live.triggers.send(kind, name).map_err(|e| match e {
            trigger::Error::Full => ApiError(StatusCode::TOO_MANY_REQUESTS, e.to_string()),
            trigger::Error::Closed => ApiError(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
        })?;
        c.activity.requested(kind, name, now);
        info!(kind = kind.label(), name = %name, "Manual sync requested");
    }
    Ok(SyncAccepted { kind, names })
}

/// Queues one resource for a sync now, ahead of its resync interval.
#[utoipa::path(
    post,
    path = "/api/v1/resources/{kind}/{name}/sync",
    params(
        ("kind" = Kind, Path, description = "teams, organizations, pushmirrors, or actionssyncs"),
        ("name" = String, Path, description = "metadata.name"),
        ("X-Requested-By" = String, Header, description = "Any value")
    ),
    responses(
        (status = 202, body = SyncAccepted),
        (status = 403, description = "Manual sync turned off, or the header is missing", body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 429, description = "Sync queue full", body = ErrorBody),
        (status = 503, description = "Controllers not running", body = ErrorBody)
    )
)]
async fn sync_one(
    State(c): State<Arc<Console>>,
    Path((plural, name)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<SyncAccepted>), ApiError> {
    let kind = kind(&plural)?;
    may_sync(&c, &headers)?;
    let live = live(&c)?;
    let exists = match kind {
        Kind::Team => find(&live.teams, &name).is_some(),
        Kind::Organization => find(&live.organizations, &name).is_some(),
        Kind::PushMirror => find(&live.push_mirrors, &name).is_some(),
        Kind::ActionsSync => find(&live.actions_syncs, &name).is_some(),
    };
    if !exists {
        return Err(not_found(kind, &name));
    }
    let accepted = queue(&c, live, kind, vec![name])?;
    Ok((StatusCode::ACCEPTED, Json(accepted)))
}

/// Queues every resource of one kind for a sync now.
#[utoipa::path(
    post,
    path = "/api/v1/resources/{kind}/sync",
    params(
        ("kind" = Kind, Path, description = "teams, organizations, pushmirrors, or actionssyncs"),
        ("X-Requested-By" = String, Header, description = "Any value")
    ),
    responses(
        (status = 202, body = SyncAccepted),
        (status = 403, description = "Manual sync turned off, or the header is missing", body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 429, description = "Sync queue full", body = ErrorBody),
        (status = 503, description = "Controllers not running", body = ErrorBody)
    )
)]
async fn sync_kind(
    State(c): State<Arc<Console>>,
    Path(plural): Path<String>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<SyncAccepted>), ApiError> {
    let kind = kind(&plural)?;
    may_sync(&c, &headers)?;
    let live = live(&c)?;
    let names = all_of(live, &c.activity, kind)
        .into_iter()
        .map(|s| s.name)
        .collect();
    let accepted = queue(&c, live, kind, names)?;
    Ok((StatusCode::ACCEPTED, Json(accepted)))
}

/// This document.
#[utoipa::path(get, path = "/api/openapi.json", responses((status = 200, description = "OpenAPI 3.1 document")))]
async fn openapi() -> Json<utoipa::openapi::OpenApi> {
    let mut doc = ApiDoc::openapi();
    doc.info.version = VERSION.to_string();
    Json(doc)
}

async fn no_store(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

pub fn router(console: Arc<Console>) -> Router {
    let api = Router::new()
        .route("/api/v1/info", get(info))
        .route("/api/v1/resources", get(list))
        .route("/api/v1/resources/{kind}/sync", post(sync_kind))
        .route("/api/v1/resources/{kind}/{name}", get(detail))
        .route("/api/v1/resources/{kind}/{name}/sync", post(sync_one))
        .route("/api/openapi.json", get(openapi))
        .with_state(console)
        .layer(axum::middleware::map_response(no_store));
    api.merge(ghes_site_admin_operator_ui::router())
}

/// Serves plain HTTP, or TLS 1.3 preferring X25519MLKEM768 when `tls` is set.
pub async fn serve(
    listener: TcpListener,
    tls: Option<Arc<ServerConfig>>,
    console: Arc<Console>,
    shutdown: CancellationToken,
) -> std::io::Result<()> {
    let addr = listener.local_addr()?;
    let app = router(console);
    if let Some(config) = tls {
        info!(%addr, "Console listening on TLS 1.3, X25519MLKEM768 preferred");
        axum::serve(super::tls::listen(listener, config)?, app)
            .with_graceful_shutdown(shutdown.cancelled_owned())
            .await
    } else {
        info!(%addr, "Console listening on plain HTTP");
        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown.cancelled_owned())
            .await
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt as _;
    use kube::runtime::reflector::store::Writer;
    use kube::runtime::watcher;
    use serde_json::{Value, json};
    use tower::ServiceExt as _;

    use super::*;
    use crate::console::Settings;
    use crate::console::trigger::Receivers;
    use crate::crd::{ActionsSync, Organization, PushMirror, Team};

    fn console(manual_sync: bool) -> Arc<Console> {
        Console::new(Settings {
            ghes_url: "https://github.example.com/api/v3".into(),
            gitlab_url: None,
            actions_source_url: "https://github.com".into(),
            manual_sync,
        })
    }

    fn go_live(c: &Console) -> Receivers {
        let mut teams = Writer::<Team>::default();
        let team: Team = serde_json::from_value(json!({
            "apiVersion": "ghes-site-admin-operator.sh/v1alpha1", "kind": "Team",
            "metadata": {"name": "platform"},
            "spec": {"organization": "acme", "maintainers": ["alice"]}
        }))
        .unwrap();
        teams.apply_watcher_event(&watcher::Event::Apply(team));
        let (triggers, receivers) = trigger::channels();
        c.go_live(Live {
            teams: teams.as_reader(),
            organizations: Writer::<Organization>::default().as_reader(),
            push_mirrors: Writer::<PushMirror>::default().as_reader(),
            actions_syncs: Writer::<ActionsSync>::default().as_reader(),
            triggers,
        });
        receivers
    }

    async fn call(c: &Arc<Console>, req: Request<Body>) -> (StatusCode, Value) {
        let resp = router(c.clone()).oneshot(req).await.unwrap();
        let status = resp.status();
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    fn get(uri: &str) -> Request<Body> {
        Request::get(uri).body(Body::empty()).unwrap()
    }

    fn post(uri: &str, header: bool) -> Request<Body> {
        let mut req = Request::post(uri);
        if header {
            req = req.header(SYNC_HEADER, "test");
        }
        req.body(Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn answers_503_until_the_controllers_run() {
        let c = console(true);
        let (status, info) = call(&c, get("/api/v1/info")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(info["ready"], false);
        assert_eq!(info["manualSync"], true);
        assert_eq!(info["ghesUrl"], "https://github.example.com");
        let (status, body) = call(&c, get("/api/v1/resources")).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body["error"].as_str().unwrap().contains("starting"));
        assert_eq!(
            call(&c, post("/api/v1/resources/teams/platform/sync", true))
                .await
                .0,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn lists_searches_and_shows_resources() {
        let c = console(true);
        let _rx = go_live(&c);
        let (status, list) = call(&c, get("/api/v1/resources")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(list["total"], 1);
        assert_eq!(list["items"][0]["kind"], "teams");
        assert_eq!(list["items"][0]["state"], "pending");

        let (_, list) = call(&c, get("/api/v1/resources?kind=organizations")).await;
        assert_eq!(list["total"], 0);
        let (_, list) = call(&c, get("/api/v1/resources?q=/^plat/")).await;
        assert_eq!(list["items"].as_array().unwrap().len(), 1);
        let (status, body) = call(&c, get("/api/v1/resources?q=/(/")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"], "invalid pattern, unclosed group");

        let (status, detail) = call(&c, get("/api/v1/resources/teams/platform")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(detail["rows"][0]["name"], "alice");
        assert_eq!(detail["spec"]["organization"], "acme");
        assert_eq!(
            call(&c, get("/api/v1/resources/teams/missing")).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            call(&c, get("/api/v1/resources/widgets/platform")).await.0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn a_sync_needs_the_header_and_reaches_the_controller() {
        let c = console(true);
        let mut rx = go_live(&c);
        assert_eq!(
            call(&c, post("/api/v1/resources/teams/platform/sync", false))
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call(&c, post("/api/v1/resources/teams/missing/sync", true))
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        let (status, body) = call(&c, post("/api/v1/resources/teams/platform/sync", true)).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(body["names"], json!(["platform"]));
        assert_eq!(rx.teams.try_recv().unwrap().name, "platform");
        assert_eq!(
            c.activity.get(Kind::Team, "platform").phase(),
            Phase::Queued
        );

        let (status, body) = call(&c, post("/api/v1/resources/teams/sync", true)).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(body["names"], json!(["platform"]));
        let (_, body) = call(&c, post("/api/v1/resources/organizations/sync", true)).await;
        assert_eq!(body["names"], json!([]));
    }

    #[tokio::test]
    async fn a_read_only_console_refuses_syncs() {
        let c = console(false);
        let _rx = go_live(&c);
        let (status, body) = call(&c, post("/api/v1/resources/teams/platform/sync", true)).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body["error"].as_str().unwrap().contains("turned off"));
    }

    #[tokio::test]
    async fn every_api_route_is_documented_and_the_pages_are_served() {
        let c = console(true);
        let (status, doc) = call(&c, get("/api/openapi.json")).await;
        assert_eq!(status, StatusCode::OK);
        let paths: Vec<&str> = doc["paths"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        for route in [
            "/api/v1/info",
            "/api/v1/resources",
            "/api/v1/resources/{kind}/sync",
            "/api/v1/resources/{kind}/{name}",
            "/api/v1/resources/{kind}/{name}/sync",
            "/api/openapi.json",
        ] {
            assert!(paths.contains(&route), "{route} missing from {paths:?}");
        }
        assert_eq!(doc["info"]["version"], VERSION);
        let resp = router(c).oneshot(get("/")).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }
}
