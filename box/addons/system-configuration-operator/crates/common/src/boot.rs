use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use clap::Args;
use kube::Client;
use prometheus_client::registry::Registry;
use tokio::signal;
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};
use tracing_subscriber::{EnvFilter, fmt, prelude::*};

use crate::telemetry::server::{self, Health};
use crate::tls;

const SLOW_STOP: Duration = Duration::from_secs(20);

/// Flags every binary takes, each backed by an environment
/// variable so the Helm chart configures the binary through `env`.
#[derive(Args, Debug, Clone)]
pub struct CommonArgs {
    /// Log level (`trace`, `debug`, `info`, `warn`, `error`). `RUST_LOG` overrides it.
    #[arg(long, env = "LOG_LEVEL", default_value = "info")]
    pub log_level: String,

    /// Log format (`json` or `text`).
    #[arg(long, env = "LOG_FORMAT", default_value = "json")]
    pub log_format: String,

    /// Port of the health and metrics server.
    #[arg(long, env = "HTTP_PORT", default_value_t = 8080)]
    pub http_port: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct Build {
    pub name: &'static str,
    pub version: &'static str,
    pub commit: &'static str,
    pub build_date: &'static str,
    pub rustc_version: &'static str,
}

impl Build {
    #[doc(hidden)]
    pub const TEST: Self = Self {
        name: "test",
        version: "0.0.0",
        commit: "test",
        build_date: "1970-01-01",
        rustc_version: "0.0.0",
    };
}

pub async fn start<F, Fut>(build: &Build, common: &CommonArgs, work: F)
where
    F: FnOnce(Client, &mut Registry, CancellationToken) -> Fut,
    Fut: Future<Output = Result<()>>,
{
    tls::install();
    init_tracing(&common.log_level, &common.log_format);
    let name = build.name;
    let started = Instant::now();
    log_panics(name);
    info!(
        version = build.version,
        commit = build.commit,
        build_date = build.build_date,
        rustc_version = build.rustc_version,
        arch = std::env::consts::ARCH,
        tls_key_exchange = tls::first_group().and_then(|group| group.as_str()),
        "Starting {name}"
    );

    let shutdown = CancellationToken::new();
    let signal_token = shutdown.clone();
    let signaled = Arc::new(AtomicBool::new(false));
    let on_signal = signaled.clone();
    tokio::spawn(async move {
        let signal = wait_for_signal().await;
        on_signal.store(true, Ordering::SeqCst);
        info!(
            signal,
            uptime_seconds = started.elapsed().as_secs(),
            "Shutdown signal received, stopping"
        );
        signal_token.cancel();
        tokio::time::sleep(SLOW_STOP).await;
        warn!(
            waited_seconds = SLOW_STOP.as_secs(),
            "Still stopping, the kubelet kills the container at the end of its grace period"
        );
    });

    let result = run(common.http_port, work, shutdown).await;
    let uptime_seconds = started.elapsed().as_secs();
    if let Err(e) = result {
        error!(uptime_seconds, "{name} failed, {e:#}");
        std::process::exit(1);
    }
    if signaled.load(Ordering::SeqCst) {
        info!(uptime_seconds, "{name} stopped");
    } else {
        error!(uptime_seconds, "{name} stopped without a shutdown signal");
    }
}

/// The default hook prints plain text, which a JSON log pipeline drops.
fn log_panics(name: &'static str) {
    std::panic::set_hook(Box::new(move |panic| {
        let location = panic.location().map(ToString::to_string);
        error!(
            thread = std::thread::current().name(),
            location,
            "{name} panicked, {}",
            panic.payload_as_str().unwrap_or("no message")
        );
    }));
}

fn init_tracing(level: &str, format: &str) {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(log_level(level)));
    let registry = tracing_subscriber::registry().with(filter);
    if format.eq_ignore_ascii_case("text") {
        registry.with(fmt::layer().with_target(true)).init();
    } else {
        registry.with(fmt::layer().json().with_target(true)).init();
    }
}

fn log_level(level: &str) -> &'static str {
    match level.to_ascii_lowercase().as_str() {
        "trace" => "trace",
        "debug" => "debug",
        "warn" => "warn",
        "error" => "error",
        _ => "info",
    }
}

async fn wait_for_signal() -> &'static str {
    let ctrl_c = async {
        let _ = signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) = signal::unix::signal(signal::unix::SignalKind::terminate()) {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => "SIGINT",
        () = terminate => "SIGTERM",
    }
}

async fn run<F, Fut>(http_port: u16, work: F, shutdown: CancellationToken) -> Result<()>
where
    F: FnOnce(Client, &mut Registry, CancellationToken) -> Fut,
    Fut: Future<Output = Result<()>>,
{
    let client = Client::try_default()
        .await
        .context("build the Kubernetes client")?;

    let mut registry = Registry::default();
    let work = work(client, &mut registry, shutdown.clone());
    let health = Health::default();
    let serving = server::serve(
        http_port,
        health.clone(),
        Arc::new(registry),
        shutdown.clone(),
    );
    let http = tokio::spawn(async move {
        serving.await.inspect_err(|e| {
            error!(
                port = http_port,
                "HTTP server failed, the health probes fail until the kubelet restarts the container, {e}"
            );
        })
    });

    health.set_ready(true);
    work.await?;
    health.set_ready(false);

    shutdown.cancel();
    http.await
        .context("join the HTTP server")?
        .context("serve HTTP")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Output(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Output {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_panic_is_logged_as_json() {
        let output = Output::default();
        let writer = output.clone();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(move || writer.clone())
            .finish();
        let before = std::panic::take_hook();
        tracing::subscriber::with_default(subscriber, || {
            log_panics("test");
            let _ = std::panic::catch_unwind(|| panic!("boom"));
        });
        std::panic::set_hook(before);
        let line = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
        let entry: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(entry["level"], "ERROR");
        assert_eq!(entry["fields"]["message"], "test panicked, boom");
        assert!(
            entry["fields"]["location"]
                .as_str()
                .unwrap()
                .contains("boot.rs")
        );
    }

    #[test]
    fn unknown_log_levels_fall_back_to_info() {
        assert_eq!(log_level("DEBUG"), "debug");
        assert_eq!(log_level("trace"), "trace");
        assert_eq!(log_level("warn"), "warn");
        assert_eq!(log_level("error"), "error");
        assert_eq!(log_level("verbose"), "info");
    }
}
