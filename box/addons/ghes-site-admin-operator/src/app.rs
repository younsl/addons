//! Wires the GitHub and GitLab clients, the HTTP server, and the `Team`,
//! `Organization`, and `PushMirror` controllers.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use clap::Parser;
use futures::StreamExt as _;
use kube::runtime::controller::Action;
use kube::runtime::{
    Controller, Predicate, PredicateConfig, WatchStreamExt as _, predicates, reflector, watcher,
};
use kube::{Api, Resource};
use prometheus_client::registry::Registry;
use serde::de::DeserializeOwned;
use tokio::net::TcpListener;
use tokio::signal;
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, warn};
use tracing_subscriber::{EnvFilter, fmt, prelude::*};

use crate::cli::{Cli, LogFormat};
use crate::controller::{self, Context};
use crate::crd::{Organization, PushMirror, Team};
use crate::sync::push_mirror::Mirroring;
use crate::telemetry::metrics::{self, Metrics};
use crate::telemetry::server::{self, AppState};
use crate::{
    ARCH, BUILD_DATE, COMMIT, RUSTC_VERSION, VERSION, github, gitlab, install_crypto_provider,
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

/// Runs one controller until shutdown.
async fn drive<K, R, Fut>(
    controller: Controller<K>,
    reconcile: R,
    ctx: Arc<Context>,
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
    controller
        .graceful_shutdown_on(shutdown.clone().cancelled_owned())
        .run(reconcile, controller::error_policy, ctx)
        .for_each(|res| async move {
            if let Ok((obj, _)) = res {
                debug!(kind = %K::kind(&()), name = %obj.name, "Reconciled");
            }
        })
        .await;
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
    timeout: Duration,
    attempts: u32,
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
) -> Result<github::Client> {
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
    Ok(github)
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

/// Runs the preflight in order, GitLab first, then GHES, and returns the
/// clients the controllers use. Any failure stops the process before a
/// controller starts.
async fn connect(s: Settings, metrics: &Metrics) -> Result<(github::Client, Option<Mirroring>)> {
    let gitlab = if let Some(g) = &s.gitlab {
        Some(connect_gitlab(g, s.timeout, s.attempts, metrics).await?)
    } else {
        info!(
            "GitLab is not configured, skipping its preflight, PushMirror resources stay NotConfigured"
        );
        None
    };
    let github = connect_ghes(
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
    Ok((github, mirroring))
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

    let gitlab = match (cli.gitlab_url, cli.gitlab_token, cli.ghes_mirror_token) {
        (Some(url), Some(token), Some(mirror_token)) => Some(GitLabSettings {
            url,
            token,
            ca_file: cli.gitlab_ca_file,
            mirror_token,
        }),
        _ => None,
    };
    let (github, mirroring) = connect(
        Settings {
            ghes_url: cli.ghes_url,
            ghes_token: cli.ghes_token,
            ghes_ca_file: cli.ghes_ca_file,
            gitlab,
            timeout: Duration::from_secs(cli.request_timeout_seconds),
            attempts: cli.preflight_attempts,
        },
        &metrics,
    )
    .await?;
    let mirroring = mirroring.map(Arc::new);

    let client = kube::Client::try_default()
        .await
        .context("build the Kubernetes client")?;
    match client.apiserver_version().await {
        Ok(v) => info!(k8s_git_version = %v.git_version, "Connected to Kubernetes API server"),
        Err(e) => warn!("Connected to Kubernetes API server but the version lookup failed, {e}"),
    }

    let teams = controller_for(
        Api::<Team>::all(client.clone()),
        predicates::generation.combine(predicates::finalizers),
    );
    let organizations = controller_for(
        Api::<Organization>::all(client.clone()),
        predicates::generation,
    );
    let push_mirrors = controller_for(
        Api::<PushMirror>::all(client.clone()),
        predicates::generation.combine(predicates::finalizers),
    );
    let ctx = Arc::new(Context {
        client,
        github,
        teams: teams.store(),
        organizations: organizations.store(),
        push_mirrors: push_mirrors.store(),
        mirroring,
        metrics,
        resync: Duration::from_secs(cli.resync_interval_seconds),
        waiting_resync: Duration::from_secs(cli.waiting_resync_interval_seconds),
    });

    state.set_ready(true);
    info!("Starting Team, Organization, and PushMirror controllers");
    futures::join!(
        drive(teams, controller::team::reconcile, ctx.clone(), &shutdown),
        drive(
            organizations,
            controller::organization::reconcile,
            ctx.clone(),
            &shutdown
        ),
        drive(
            push_mirrors,
            controller::push_mirror::reconcile,
            ctx,
            &shutdown
        ),
    );
    info!("Controllers stopped");

    state.set_ready(false);
    shutdown.cancel();
    match http.await {
        Ok(Err(e)) => warn!("HTTP server stopped with an error, {e}"),
        Err(e) => warn!("HTTP server task failed, {e}"),
        Ok(Ok(())) => {}
    }
    Ok(())
}
