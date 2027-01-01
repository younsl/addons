use std::sync::Arc;
use std::time::Duration;

use clap::Parser as _;
use futures::StreamExt as _;
use k8s_openapi::api::core::v1::Node;
use kube::runtime::events::Recorder;
use kube::runtime::reflector::ObjectRef;
use kube::runtime::watcher::Config;
use kube::runtime::{Controller, controller};
use kube::{Api, Client};
use system_configuration_common::boot;
use system_configuration_common::crd::NodeConfiguration;
use system_configuration_common::crd::binding::NodeConfigurationBinding;
use system_configuration_common::leader::lead;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::cli::{ControllerArgs, ControllerCli};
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
    let agents = tokio::spawn(operator::agentset::run(
        client.clone(),
        operator::agentset::Source {
            namespace: args.namespace.clone(),
            config_map: args.agent_template.clone(),
        },
        shutdown.clone(),
    ));
    let ctx = Arc::new(operator::Context {
        client: client.clone(),
        recorder: Recorder::new(client.clone(), env!("CARGO_PKG_NAME").to_string().into()),
        metrics,
    });
    let cleanup = tokio::spawn(operator::cleanup::run(ctx.clone(), shutdown.clone()));
    let controller = Controller::new(
        Api::<NodeConfiguration>::all(client.clone()),
        Config::default(),
    );
    let configurations = controller.store();
    controller
        // Node heartbeats arrive in bursts, and one pass covers them all.
        .with_config(controller::Config::default().debounce(Duration::from_secs(2)))
        // A binding is owned by its node, so it names its resource in the spec.
        .watches(
            Api::<NodeConfigurationBinding>::all(client.clone()),
            Config::default(),
            |binding| {
                Some(ObjectRef::<NodeConfiguration>::new(
                    &binding.spec.configuration,
                ))
            },
        )
        .watches(
            Api::<Node>::all(client),
            Config::default().labels(operator::NODE_GROUP_LABEL),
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
