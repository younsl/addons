//! Wires the GitHub client, the HTTP server, and the `Team` and
//! `Organization` controllers.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use clap::Parser;
use futures::StreamExt as _;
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
use crate::crd::{Organization, Team};
use crate::telemetry::metrics::{self, Metrics};
use crate::telemetry::server::{self, AppState};
use crate::{
    ARCH, BUILD_DATE, COMMIT, RUSTC_VERSION, VERSION, github, install_crypto_provider, preflight,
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

async fn run(cli: Cli, shutdown: CancellationToken) -> Result<()> {
    let mut registry = Registry::with_prefix(metrics::PREFIX);
    metrics::register_build_info(&mut registry);
    let metrics = Arc::new(Metrics::new(&mut registry));

    let state = AppState::new(Arc::new(registry));
    let listener = TcpListener::bind(("0.0.0.0", cli.http_port))
        .await
        .with_context(|| format!("bind port {}", cli.http_port))?;
    let http = tokio::spawn(server::serve(listener, state.clone(), shutdown.clone()));

    let github = github::Client::new(
        github::Config {
            url: cli.ghes_url.clone(),
            token: cli.ghes_token,
            ca_file: cli.ghes_ca_file,
            timeout: Duration::from_secs(cli.request_timeout_seconds),
        },
        metrics.github_requests_total.clone(),
    )
    .context("build the GitHub client")?;
    let api_url = github::api_root(&cli.ghes_url);
    let report = preflight::run(&github, cli.preflight_attempts, PREFLIGHT_BACKOFF).await?;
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
    for w in report.warnings() {
        warn!("GHES preflight warning, {w}");
    }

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
    let ctx = Arc::new(Context {
        client,
        github,
        teams: teams.store(),
        organizations: organizations.store(),
        metrics,
        resync: Duration::from_secs(cli.resync_interval_seconds),
        waiting_resync: Duration::from_secs(cli.waiting_resync_interval_seconds),
    });

    state.set_ready(true);
    info!("Starting Team and Organization controllers");
    let teams = teams
        .graceful_shutdown_on(shutdown.clone().cancelled_owned())
        .run(
            controller::team::reconcile,
            controller::error_policy,
            ctx.clone(),
        )
        .for_each(|res| async move {
            if let Ok((obj, _)) = res {
                debug!(team = %obj.name, "Reconciled");
            }
        });
    let organizations = organizations
        .graceful_shutdown_on(shutdown.clone().cancelled_owned())
        .run(
            controller::organization::reconcile,
            controller::error_policy,
            ctx,
        )
        .for_each(|res| async move {
            if let Ok((obj, _)) = res {
                debug!(organization = %obj.name, "Reconciled");
            }
        });
    futures::join!(teams, organizations);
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
