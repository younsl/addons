use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use clap::Parser as _;
use kube::Client;
use system_configuration_common::boot;
use system_configuration_common::leader::{LeaderArgs, lead};
use system_configuration_common::telemetry::metrics::register_build;
use tokio_util::sync::CancellationToken;

use crate::cli::{Command, StorageArgs, StorageCli};
use crate::daemon::Storage;
use crate::observability::Metrics;
use crate::{BUILD, commands, config};

pub async fn start() {
    let cli = StorageCli::parse();
    let (args, leader) = (cli.storage, cli.leader);
    if let Some(command) = cli.command {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        if let Err(e) = run_command(command, &args.config).await {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
        return;
    }
    boot::start(&BUILD, &cli.common, |client, registry, shutdown| {
        register_build(registry, "volume_autoscaler_build", &BUILD);
        let metrics = Arc::new(Metrics::new(registry));
        async move { run(client, args, leader, metrics, &shutdown).await }
    })
    .await;
}

async fn run_command(command: Command, config: &Path) -> Result<()> {
    let env = config::Env::from_process();
    let mut out = std::io::stdout();
    match command {
        Command::Validate => commands::run_validate(config, &env, &mut out),
        Command::Unused { all } => commands::run_unused(config, &env, all, &mut out).await,
    }
}

async fn run(
    client: Client,
    args: StorageArgs,
    leader: LeaderArgs,
    metrics: Arc<Metrics>,
    shutdown: &CancellationToken,
) -> Result<()> {
    args.check(&leader).context("check the flags")?;
    let elector = leader.elector(client.clone(), BUILD.name, &args.namespace)?;
    let config = config::load(&args.config, &config::Env::from_process())
        .context("load the storage config")?;
    let storage = Storage::start(config, args.enabled(), client, metrics, shutdown)
        .await
        .context("start the storage controllers")?;
    lead(elector, shutdown, storage.lead(shutdown)).await;
    storage.shutdown().await;
    Ok(())
}
