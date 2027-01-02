use std::sync::Arc;
use std::time::Duration;

use clap::Parser as _;
use futures::StreamExt as _;
use k8s_openapi::api::core::v1::Node;
use kube::core::PartialObjectMeta;
use kube::runtime::events::Recorder;
use kube::runtime::reflector::ObjectRef;
use kube::runtime::watcher::{Config, watcher};
use kube::runtime::{Controller, controller};
use kube::{Api, Client};
use system_configuration_common::boot;
use system_configuration_common::crd::NodeConfiguration;
use system_configuration_common::leader::lead;
use system_configuration_common::stall::{GRACE, Watchdog};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::cli::{ControllerArgs, ControllerCli};
use crate::controller::assignment::Assigned;
use crate::metrics::Metrics;
use crate::{BUILD, controller as operator};

pub async fn start() {
    let cli = ControllerCli::parse();
    let (args, leader) = (cli.controller, cli.leader);
    boot::start(&BUILD, &cli.common, |client, registry, shutdown| {
        let metrics = Arc::new(Metrics::new(registry));
        async move {
            let elector = leader.elector(client.clone(), BUILD.name, &args.namespace)?;
            lead(elector, &shutdown, async {
                metrics.leader.set(1);
                run(client, &args, metrics.clone(), &shutdown).await;
                metrics.leader.set(0);
            })
            .await;
            Ok(())
        }
    })
    .await;
}

async fn run(
    client: Client,
    args: &ControllerArgs,
    metrics: Arc<Metrics>,
    shutdown: &CancellationToken,
) {
    info!(
        namespace = args.namespace,
        agent_template = args.agent_template,
        "Starting the NodeConfiguration controller"
    );
    let controller = Controller::new(
        Api::<NodeConfiguration>::all(client.clone()),
        Config::default(),
    );
    let configurations = controller.store();
    metrics.rollouts.watch(configurations.clone());
    let watchdog = Watchdog::default();
    let watched = configurations.clone();
    let reconciles = watchdog.watch("node_configuration", move || {
        (!watched.is_empty()).then_some(operator::RESYNC + GRACE)
    });
    let agent_syncs = watchdog.watch("agent_daemon_set", || {
        Some(operator::agentset::RESYNC + GRACE)
    });
    let agents = tokio::spawn(operator::agentset::run(
        client.clone(),
        operator::agentset::Source {
            namespace: args.namespace.clone(),
            config_map: args.agent_template.clone(),
        },
        agent_syncs,
        metrics.agent_syncs.clone(),
        shutdown.clone(),
    ));
    let ctx = Arc::new(operator::Context {
        client: client.clone(),
        recorder: Recorder::new(client.clone(), env!("CARGO_PKG_NAME").to_string().into()),
        metrics,
        reconciles,
        sweeps: watchdog.watch("cleanup", || None),
    });
    watchdog.run(shutdown.clone());
    let cleanup = tokio::spawn(operator::cleanup::run(ctx.clone(), shutdown.clone()));
    controller
        // Nodes join in bursts, and one pass covers them all.
        .with_config(controller::Config::default().debounce(Duration::from_secs(2)))
        // A binding is owned by its node, so it names its resource in the spec.
        .watches(
            Api::<Assigned>::all(client.clone()),
            Config::default(),
            |binding| {
                Some(ObjectRef::<NodeConfiguration>::new(
                    &binding.spec.configuration,
                ))
            },
        )
        .watches_stream(
            operator::nodes::changes(watcher(
                Api::<PartialObjectMeta<Node>>::all(client),
                Config::default().labels(operator::NODE_GROUP_LABEL),
            )),
            move |_node| {
                configurations
                    .state()
                    .iter()
                    .map(|configuration| ObjectRef::from_obj(configuration.as_ref()))
                    .collect::<Vec<_>>()
            },
        )
        .graceful_shutdown_on(shutdown.clone().cancelled_owned())
        .run(operator::reconcile, operator::error_policy, ctx)
        .for_each(|result| async move {
            match result {
                Ok((object, _)) => debug!(name = object.name, "Reconciled"),
                Err(e) => warn!("Reconcile did not complete, {e}"),
            }
        })
        .await;
    for (task, result) in [
        ("Agent DaemonSet", agents.await),
        ("Cleanup", cleanup.await),
    ] {
        if let Err(e) = result {
            warn!("{task} loop did not stop cleanly, {e}");
        }
    }
}
