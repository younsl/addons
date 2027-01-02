use std::fmt;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use kube::ResourceExt as _;
use kube::runtime::reflector::Store;
use prometheus_client::collector::Collector;
use prometheus_client::encoding::{DescriptorEncoder, EncodeLabelSet};
use prometheus_client::metrics::MetricType;
use prometheus_client::metrics::histogram::Histogram;
use prometheus_client::registry::Registry;
use system_configuration_common::crd::{NodeConfiguration, NodeConfigurationStatus};

use crate::controller::status::{PROGRESSING, PROGRESSING_REASONS, find};

const CONVERGENCE_BUCKETS: [f64; 11] = [
    10.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0, 7200.0, 21600.0, 86400.0,
];

type NodeGauge = (
    &'static str,
    &'static str,
    fn(&NodeConfigurationStatus) -> i32,
);

const NODE_GAUGES: [NodeGauge; 5] = [
    (
        "node_configuration_controller_desired_nodes",
        "Nodes the configuration targets",
        |status| status.desired_nodes,
    ),
    (
        "node_configuration_controller_updated_nodes",
        "Nodes assigned the current revision",
        |status| status.updated_nodes,
    ),
    (
        "node_configuration_controller_configured_nodes",
        "Nodes whose last run applied their revision without a failed rule",
        |status| status.configured_nodes,
    ),
    (
        "node_configuration_controller_available_nodes",
        "Configured nodes that stayed so for minReadySeconds",
        |status| status.available_nodes,
    ),
    (
        "node_configuration_controller_failed_nodes",
        "Nodes whose last run failed at least one rule",
        |status| status.failed_nodes,
    ),
];

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct ConfigurationLabels {
    configuration: String,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct StateLabels {
    configuration: String,
    reason: &'static str,
}

/// Reads the status of every cached resource on each scrape, so the metrics
/// equal what `kubectl` shows and go away with the resource.
#[derive(Clone, Debug, Default)]
struct StatusCollector(Arc<OnceLock<Store<NodeConfiguration>>>);

impl Collector for StatusCollector {
    fn encode(&self, mut encoder: DescriptorEncoder) -> Result<(), fmt::Error> {
        let mut configurations = self.0.get().map_or_default(Store::state);
        configurations.sort_by_key(|configuration| configuration.name_any());
        let observed: Vec<(String, &NodeConfigurationStatus)> = configurations
            .iter()
            .filter_map(|c| c.status.as_ref().map(|status| (c.name_any(), status)))
            .collect();
        if observed.is_empty() {
            return Ok(());
        }
        for (name, help, value) in NODE_GAUGES {
            let mut family = encoder.encode_descriptor(name, help, None, MetricType::Gauge)?;
            for (configuration, status) in &observed {
                family
                    .encode_family(&ConfigurationLabels {
                        configuration: configuration.clone(),
                    })?
                    .encode_gauge(&i64::from(value(status)))?;
            }
        }
        let mut family = encoder.encode_descriptor(
            "node_configuration_controller_rollout_state",
            "1 for the current reason of the Progressing condition, 0 for every other reason",
            None,
            MetricType::Gauge,
        )?;
        for (configuration, status) in &observed {
            let current = find(Some(status), PROGRESSING).map(|c| c.reason.as_str());
            for reason in PROGRESSING_REASONS {
                family
                    .encode_family(&StateLabels {
                        configuration: configuration.clone(),
                        reason,
                    })?
                    .encode_gauge(&i64::from(current == Some(reason)))?;
            }
        }
        Ok(())
    }
}

pub struct Rollouts {
    collector: StatusCollector,
    convergence: Histogram,
}

impl Default for Rollouts {
    fn default() -> Self {
        Self {
            collector: StatusCollector::default(),
            convergence: Histogram::new(CONVERGENCE_BUCKETS),
        }
    }
}

impl Rollouts {
    pub fn new(registry: &mut Registry) -> Self {
        let rollouts = Self::default();
        registry.register_collector(Box::new(rollouts.collector.clone()));
        registry.register(
            "node_configuration_controller_convergence_seconds",
            "Time from a configuration that stops being Ready until every node is configured again",
            rollouts.convergence.clone(),
        );
        rollouts
    }

    pub fn watch(&self, configurations: Store<NodeConfiguration>) {
        // One process leads once, so there is never a second store.
        let _ = self.collector.0.set(configurations);
    }

    pub fn converged(&self, took: Duration) {
        self.convergence.observe(took.as_secs_f64());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::testing::scrape;
    use kube::runtime::{reflector, watcher::Event};
    use system_configuration_common::crd::testing::resource;
    use system_configuration_common::crd::{Condition, Rules};

    fn rolling(name: &str, reason: &str) -> NodeConfiguration {
        let mut obj = resource(Rules::default());
        obj.metadata.name = Some(name.to_string());
        obj.status = Some(NodeConfigurationStatus {
            desired_nodes: 5,
            updated_nodes: 4,
            configured_nodes: 3,
            available_nodes: 2,
            failed_nodes: 1,
            conditions: vec![Condition {
                type_: PROGRESSING.to_string(),
                reason: reason.to_string(),
                ..Condition::default()
            }],
            ..NodeConfigurationStatus::default()
        });
        obj
    }

    #[test]
    fn a_scrape_follows_the_cached_status() {
        let mut registry = Registry::default();
        let rollouts = Rollouts::new(&mut registry);
        assert!(!scrape(&registry).contains("desired_nodes"));

        let (reader, mut writer) = reflector::store::<NodeConfiguration>();
        rollouts.watch(reader);
        let stalled = rolling("b", "ProgressDeadlineExceeded");
        writer.apply_watcher_event(&Event::Apply(stalled.clone()));
        writer.apply_watcher_event(&Event::Apply(rolling("a", "RolloutComplete")));
        let mut unobserved = rolling("new", "RollingOut");
        unobserved.status = None;
        writer.apply_watcher_event(&Event::Apply(unobserved));

        let body = scrape(&registry);
        for needle in [
            "node_configuration_controller_desired_nodes{configuration=\"b\"} 5",
            "node_configuration_controller_updated_nodes{configuration=\"b\"} 4",
            "node_configuration_controller_configured_nodes{configuration=\"b\"} 3",
            "node_configuration_controller_available_nodes{configuration=\"b\"} 2",
            "node_configuration_controller_failed_nodes{configuration=\"b\"} 1",
            "node_configuration_controller_rollout_state{configuration=\"b\",reason=\"ProgressDeadlineExceeded\"} 1",
            "node_configuration_controller_rollout_state{configuration=\"b\",reason=\"RolloutComplete\"} 0",
            "node_configuration_controller_rollout_state{configuration=\"a\",reason=\"RolloutComplete\"} 1",
        ] {
            assert!(body.contains(needle), "missing {needle:?} in:\n{body}");
        }
        assert!(!body.contains("configuration=\"new\""), "{body}");

        writer.apply_watcher_event(&Event::Delete(stalled));
        let body = scrape(&registry);
        assert!(!body.contains("configuration=\"b\""), "{body}");
        assert!(body.contains("configuration=\"a\""), "{body}");
    }

    #[test]
    fn a_convergence_lands_in_its_bucket() {
        let mut registry = Registry::default();
        Rollouts::new(&mut registry).converged(Duration::from_secs(90));
        let body = scrape(&registry);
        for needle in [
            "node_configuration_controller_convergence_seconds_sum 90",
            "node_configuration_controller_convergence_seconds_bucket{le=\"60.0\"} 0",
            "node_configuration_controller_convergence_seconds_bucket{le=\"120.0\"} 1",
        ] {
            assert!(body.contains(needle), "missing {needle:?} in:\n{body}");
        }
    }
}
