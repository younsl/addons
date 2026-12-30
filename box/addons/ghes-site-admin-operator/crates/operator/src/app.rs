//! Wires the GitHub, GitLab, and Git clients, the HTTP and console servers,
//! and the `Team`, `Organization`, `PushMirror`, and `ActionsSync`
//! controllers.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use clap::Parser;
use futures::StreamExt as _;
use k8s_openapi::jiff::Timestamp;
use kube::runtime::controller::{self as runtime_controller, Action};
use kube::runtime::{
    Controller, Predicate, PredicateConfig, WatchStreamExt as _, predicates, reflector, watcher,
};
use kube::{Api, Resource, ResourceExt as _};
use prometheus_client::registry::Registry;
use serde::de::DeserializeOwned;
use tokio::net::TcpListener;
use tokio::signal;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, warn};
use tracing_subscriber::{EnvFilter, fmt, prelude::*};

use crate::cli::{Cli, LogFormat};
use crate::console::{self, Activity, Console, Kind, trigger};
use crate::controller::{self, Context};
use crate::crd::{ActionsSync, Organization, PushMirror, Team};
use crate::github::Viewer;
use crate::sync::actions_sync::Syncing;
use crate::sync::push_mirror::Mirroring;
use crate::telemetry::metrics::{self, Metrics};
use crate::telemetry::server::{self, AppState};
use crate::{
    ARCH, BUILD_DATE, COMMIT, RUSTC_VERSION, VERSION, git, github, gitlab, install_crypto_provider,
    preflight,
};

const PREFLIGHT_BACKOFF: Duration = Duration::from_secs(2);

pub async fn start() {
    install_crypto_provider();
    let cli = Cli::parse();
    init_tracing(&cli.log_level, cli.log_format);

    info!(
        version = VERSION,
        commit = COMMIT,
        build_date = BUILD_DATE,
        rustc_version = RUSTC_VERSION,
        arch = ARCH,
        "Starting ghes-site-admin-operator"
    );

    let shutdown = CancellationToken::new();
    let token = shutdown.clone();
    tokio::spawn(async move {
        wait_for_signal().await;
        info!("Shutdown signal received, stopping");
        token.cancel();
    });

    if let Err(e) = run(cli, shutdown).await {
        error!("Operator failed: {e:#}");
        std::process::exit(1);
    }
    info!("ghes-site-admin-operator stopped");
}

fn init_tracing(level: &str, format: LogFormat) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(level));
    let registry = tracing_subscriber::registry().with(filter);
    match format {
        LogFormat::Text => registry.with(fmt::layer().with_target(true)).init(),
        LogFormat::Json => registry.with(fmt::layer().json().with_target(true)).init(),
    }
}

async fn wait_for_signal() {
    let ctrl_c = async {
        let _ = signal::ctrl_c().await;
    };
    let terminate = async {
        if let Ok(mut sig) = signal::unix::signal(signal::unix::SignalKind::terminate()) {
            sig.recv().await;
        }
    };
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}

/// Status writes do not change `metadata.generation`, so filtering on it
/// keeps the operator's own status patches from triggering another pass.
fn controller_for<K, P>(api: Api<K>, predicate: P) -> Controller<K>
where
    K: Resource<DynamicType = ()>
        + Clone
        + DeserializeOwned
        + std::fmt::Debug
        + Send
        + Sync
        + 'static,
    P: Predicate<K> + Send + 'static,
{
    let (store, writer) = reflector::store();
    let changes = watcher(api, watcher::Config::default())
        .default_backoff()
        .reflect(writer)
        .applied_objects()
        .predicate_filter(predicate, PredicateConfig::default());
    Controller::for_stream(changes, store)
}

/// Runs one controller until shutdown, recording when each pass starts and
/// finishes for the console.
async fn drive<K, R, Fut>(
    controller: Controller<K>,
    mut reconcile: R,
    ctx: Arc<Context>,
    activity: Arc<Activity>,
    kind: Kind,
    shutdown: &CancellationToken,
) where
    K: Resource<DynamicType = ()>
        + Clone
        + DeserializeOwned
        + std::fmt::Debug
        + Send
        + Sync
        + 'static,
    R: FnMut(Arc<K>, Arc<Context>) -> Fut,
    Fut: std::future::Future<Output = Result<Action, controller::Error>> + Send + 'static,
{
    let starts = activity.clone();
    controller
        .graceful_shutdown_on(shutdown.clone().cancelled_owned())
        .run(
            move |obj: Arc<K>, ctx| {
                starts.started(kind, &obj.name_any(), Timestamp::now());
                reconcile(obj, ctx)
            },
            controller::error_policy,
            ctx,
        )
        .for_each(|res| {
            let activity = activity.clone();
            async move {
                match res {
                    Ok((obj, _)) => {
                        activity.finished(kind, &obj.name, Timestamp::now(), None);
                        debug!(kind = %K::kind(&()), name = %obj.name, "Reconciled");
                    }
                    Err(runtime_controller::Error::ReconcilerFailed(e, obj)) => {
                        activity.finished(kind, &obj.name, Timestamp::now(), Some(e.to_string()));
                    }
                    Err(_) => {}
                }
            }
        })
        .await;
}

async fn drive_all(
    teams: Controller<Team>,
    organizations: Controller<Organization>,
    push_mirrors: Controller<PushMirror>,
    actions_syncs: Controller<ActionsSync>,
    ctx: Arc<Context>,
    activity: &Arc<Activity>,
    shutdown: &CancellationToken,
) {
    futures::join!(
        drive(
            teams,
            controller::team::reconcile,
            ctx.clone(),
            activity.clone(),
            Kind::Team,
            shutdown
        ),
        drive(
            organizations,
            controller::organization::reconcile,
            ctx.clone(),
            activity.clone(),
            Kind::Organization,
            shutdown
        ),
        drive(
            push_mirrors,
            controller::push_mirror::reconcile,
            ctx.clone(),
            activity.clone(),
            Kind::PushMirror,
            shutdown
        ),
        drive(
            actions_syncs,
            controller::actions_sync::reconcile,
            ctx,
            activity.clone(),
            Kind::ActionsSync,
            shutdown
        ),
    );
}

struct GitLabSettings {
    url: String,
    token: String,
    ca_file: Option<PathBuf>,
    mirror_token: String,
}

struct Settings {
    ghes_url: String,
    ghes_token: String,
    ghes_ca_file: Option<PathBuf>,
    gitlab: Option<GitLabSettings>,
    actions_source_url: String,
    actions_source_token: Option<String>,
    timeout: Duration,
    attempts: u32,
}

impl Settings {
    fn from_cli(cli: &Cli) -> Self {
        let gitlab = match (&cli.gitlab_url, &cli.gitlab_token, &cli.ghes_mirror_token) {
            (Some(url), Some(token), Some(mirror_token)) => Some(GitLabSettings {
                url: url.clone(),
                token: token.clone(),
                ca_file: cli.gitlab_ca_file.clone(),
                mirror_token: mirror_token.clone(),
            }),
            _ => None,
        };
        Self {
            ghes_url: cli.ghes_url.clone(),
            ghes_token: cli.ghes_token.clone(),
            ghes_ca_file: cli.ghes_ca_file.clone(),
            gitlab,
            actions_source_url: cli.actions_sync_source_url.clone(),
            actions_source_token: cli
                .actions_sync_source_token
                .clone()
                .filter(|t| !t.is_empty()),
            timeout: Duration::from_secs(cli.request_timeout_seconds),
            attempts: cli.preflight_attempts,
        }
    }
}

/// The clients the controllers use once the preflight passed.
struct Clients {
    github: github::Client,
    mirroring: Option<Mirroring>,
    actions: Syncing,
}

fn passed(what: &str, warnings: Result<Vec<String>, preflight::Error>) -> Result<()> {
    for w in warnings? {
        warn!("{what} preflight warning, {w}");
    }
    Ok(())
}

/// Step 1: GitLab is reachable and its token has the `api` scope.
async fn connect_gitlab(
    g: &GitLabSettings,
    timeout: Duration,
    attempts: u32,
    metrics: &Metrics,
) -> Result<gitlab::Client> {
    let gitlab = gitlab::Client::new(
        gitlab::Config {
            url: g.url.clone(),
            token: g.token.clone(),
            ca_file: g.ca_file.clone(),
            timeout,
        },
        metrics.gitlab_requests_total.clone(),
    )
    .context("build the GitLab client")?;
    let report = preflight::gitlab(&gitlab, attempts, PREFLIGHT_BACKOFF).await?;
    passed("GitLab", report.check())?;
    info!(
        url = %gitlab::api_root(&g.url),
        gitlab_version = report.version.as_deref().unwrap_or("unknown"),
        username = %report.user.username,
        admin = report.user.is_admin,
        scopes = report.scopes.as_ref().map_or_else(|| "unknown".to_string(), |s| s.join(",")),
        attempts = report.attempts,
        latency_ms = report.latency.as_millis(),
        "GitLab preflight passed"
    );
    Ok(gitlab)
}

/// Step 2: GHES is reachable and the operator token has `admin:org`, and
/// `repo` too when `PushMirror` is configured.
async fn connect_ghes(
    config: github::Config,
    attempts: u32,
    mirroring: bool,
    metrics: &Metrics,
) -> Result<(github::Client, Viewer)> {
    let api_url = github::api_root(&config.url);
    let github = github::Client::new(config, metrics.github_requests_total.clone())
        .context("build the GitHub client")?;
    let report = preflight::ghes(&github, attempts, PREFLIGHT_BACKOFF).await?;
    passed("GHES", report.check(mirroring))?;
    info!(
        url = %api_url,
        ghes_version = report.version.as_deref().unwrap_or("unknown"),
        login = %report.viewer.login,
        site_admin = report.viewer.site_admin,
        scopes = report.viewer.scopes.as_ref().map_or_else(|| "unknown".to_string(), |s| s.join(",")),
        attempts = report.attempts,
        latency_ms = report.latency.as_millis(),
        "GHES preflight passed"
    );
    Ok((github, report.viewer))
}

/// Step 3, with `PushMirror` only: the mirror token reaches GHES with `repo`
/// and `workflow`, and its login goes into every push URL.
async fn connect_pusher(
    s: &Settings,
    g: &GitLabSettings,
    gitlab: gitlab::Client,
    metrics: &Metrics,
) -> Result<Mirroring> {
    let pusher = github::Client::new(
        github::Config {
            url: s.ghes_url.clone(),
            token: g.mirror_token.clone(),
            ca_file: s.ghes_ca_file.clone(),
            timeout: s.timeout,
        },
        metrics.github_requests_total.clone(),
    )
    .context("build the GHES mirror client")?;
    let report = preflight::mirror_token(&pusher, s.attempts, PREFLIGHT_BACKOFF).await?;
    passed("GHES mirror token", report.check())?;
    info!(
        login = %report.viewer.login,
        scopes = report.viewer.scopes.as_ref().map_or_else(|| "unknown".to_string(), |s| s.join(",")),
        attempts = report.attempts,
        "GHES mirror token preflight passed"
    );
    Mirroring::new(
        gitlab,
        pusher,
        &s.ghes_url,
        report.viewer.login,
        g.mirror_token.clone(),
    )
    .context("build the push mirror settings")
}

/// The Git remotes `ActionsSync` copies between. GHES takes the operator
/// token under its own login, so the token needs `repo` and `workflow` to
/// push, which `ActionsSync` resources check and report.
fn actions_syncing(s: &Settings, viewer: Viewer) -> Result<Syncing> {
    let source = git::Remote::new(git::Config {
        url: s.actions_source_url.clone(),
        username: "x-access-token".into(),
        token: s.actions_source_token.clone(),
        ca_file: None,
    })
    .context("build the ActionsSync source client")?;
    let destination = git::Remote::new(git::Config {
        url: github::web_root(&s.ghes_url),
        username: viewer.login.clone(),
        token: Some(s.ghes_token.clone()),
        ca_file: s.ghes_ca_file.clone(),
    })
    .context("build the GHES Git client")?;
    let syncing = Syncing::new(source, destination, viewer);
    let missing = syncing.missing_scopes();
    if !missing.is_empty() {
        warn!(
            "GHES token lacks the {} scope, ActionsSync resources report MissingScopes",
            missing.join(", ")
        );
    }
    info!(
        source = %s.actions_source_url,
        authenticated = s.actions_source_token.is_some(),
        "ActionsSync source configured"
    );
    Ok(syncing)
}

/// Runs the preflight in order, GitLab first, then GHES, and returns the
/// clients the controllers use. Any failure stops the process before a
/// controller starts.
async fn connect(s: Settings, metrics: &Metrics) -> Result<Clients> {
    let gitlab = if let Some(g) = &s.gitlab {
        Some(connect_gitlab(g, s.timeout, s.attempts, metrics).await?)
    } else {
        info!(
            "GitLab is not configured, skipping its preflight, PushMirror resources stay NotConfigured"
        );
        None
    };
    let (github, viewer) = connect_ghes(
        github::Config {
            url: s.ghes_url.clone(),
            token: s.ghes_token.clone(),
            ca_file: s.ghes_ca_file.clone(),
            timeout: s.timeout,
        },
        s.attempts,
        gitlab.is_some(),
        metrics,
    )
    .await?;
    let mirroring = match (gitlab, &s.gitlab) {
        (Some(gl), Some(g)) => Some(connect_pusher(&s, g, gl, metrics).await?),
        _ => None,
    };
    let actions = actions_syncing(&s, viewer)?;
    Ok(Clients {
        github,
        mirroring,
        actions,
    })
}

/// The console serves from before the preflight, so it shows the operator
/// starting, and answers 503 until the controllers run.
async fn start_console(
    cli: &Cli,
    console: &Arc<Console>,
    shutdown: &CancellationToken,
) -> Result<Option<JoinHandle<std::io::Result<()>>>> {
    if !cli.console_enabled {
        info!("Console is turned off");
        return Ok(None);
    }
    let tls = match (&cli.console_tls_cert_file, &cli.console_tls_key_file) {
        (Some(cert), Some(key)) => Some(console::tls::config(console::tls::Paths {
            cert: cert.clone(),
            key: key.clone(),
        })?),
        _ => None,
    };
    let listener = TcpListener::bind(("0.0.0.0", cli.console_port))
        .await
        .with_context(|| format!("bind console port {}", cli.console_port))?;
    Ok(Some(tokio::spawn(console::serve(
        listener,
        tls,
        console.clone(),
        shutdown.clone(),
    ))))
}

async fn stopped(what: &str, task: JoinHandle<std::io::Result<()>>) {
    match task.await {
        Ok(Err(e)) => warn!("{what} stopped with an error, {e}"),
        Err(e) => warn!("{what} task failed, {e}"),
        Ok(Ok(())) => {}
    }
}

async fn run(cli: Cli, shutdown: CancellationToken) -> Result<()> {
    let mut registry = Registry::with_prefix(metrics::PREFIX);
    metrics::register_build_info(&mut registry);
    let metrics = Arc::new(Metrics::new(&mut registry));

    let state = AppState::new(Arc::new(registry));
    let listener = TcpListener::bind(("0.0.0.0", cli.http_port))
        .await
        .with_context(|| format!("bind port {}", cli.http_port))?;
    let http = tokio::spawn(server::serve(listener, state.clone(), shutdown.clone()));

    let console = Console::new(console::Settings {
        ghes_url: cli.ghes_url.clone(),
        gitlab_url: cli.gitlab_url.clone(),
        actions_source_url: cli.actions_sync_source_url.clone(),
        manual_sync: cli.console_manual_sync,
    });
    let console_server = start_console(&cli, &console, &shutdown).await?;

    let clients = connect(Settings::from_cli(&cli), &metrics).await?;

    let client = kube::Client::try_default()
        .await
        .context("build the Kubernetes client")?;
    match client.apiserver_version().await {
        Ok(v) => info!(k8s_git_version = %v.git_version, "Connected to Kubernetes API server"),
        Err(e) => warn!("Connected to Kubernetes API server but the version lookup failed, {e}"),
    }

    let (triggers, requests) = trigger::channels();
    let teams = controller_for(
        Api::<Team>::all(client.clone()),
        predicates::generation.combine(predicates::finalizers),
    )
    .reconcile_on(trigger::stream(requests.teams));
    let organizations = controller_for(
        Api::<Organization>::all(client.clone()),
        predicates::generation,
    )
    .reconcile_on(trigger::stream(requests.organizations));
    let push_mirrors = controller_for(
        Api::<PushMirror>::all(client.clone()),
        predicates::generation.combine(predicates::finalizers),
    )
    .reconcile_on(trigger::stream(requests.push_mirrors));
    let actions_syncs = controller_for(
        Api::<ActionsSync>::all(client.clone()),
        predicates::generation,
    )
    .reconcile_on(trigger::stream(requests.actions_syncs));
    console.go_live(console::Live {
        teams: teams.store(),
        organizations: organizations.store(),
        push_mirrors: push_mirrors.store(),
        actions_syncs: actions_syncs.store(),
        triggers,
    });
    let ctx = Arc::new(Context {
        client,
        github: clients.github,
        teams: teams.store(),
        organizations: organizations.store(),
        push_mirrors: push_mirrors.store(),
        actions_syncs: actions_syncs.store(),
        mirroring: clients.mirroring.map(Arc::new),
        actions: Arc::new(clients.actions),
        metrics,
        activity: console.activity.clone(),
        resync: Duration::from_secs(cli.resync_interval_seconds),
        waiting_resync: Duration::from_secs(cli.waiting_resync_interval_seconds),
    });

    state.set_ready(true);
    info!("Starting Team, Organization, PushMirror, and ActionsSync controllers");
    drive_all(
        teams,
        organizations,
        push_mirrors,
        actions_syncs,
        ctx,
        &console.activity,
        &shutdown,
    )
    .await;
    info!("Controllers stopped");

    state.set_ready(false);
    shutdown.cancel();
    stopped("HTTP server", http).await;
    if let Some(server) = console_server {
        stopped("Console server", server).await;
    }
    Ok(())
}
