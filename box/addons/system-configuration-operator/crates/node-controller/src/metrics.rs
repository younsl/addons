pub mod agent_sync;
pub mod rollout;

use std::sync::atomic::AtomicI64;

use prometheus_client::metrics::gauge::Gauge;
use prometheus_client::registry::Registry;
use system_configuration_common::telemetry::metrics::Reconciles;

use agent_sync::AgentSyncs;
use rollout::Rollouts;

#[derive(Default)]
pub struct Metrics {
    reconciles: Reconciles,
    pub leader: Gauge<i64, AtomicI64>,
    pub rollouts: Rollouts,
    pub agent_syncs: AgentSyncs,
}

impl Metrics {
    pub fn new(registry: &mut Registry) -> Self {
        let metrics = Self {
            reconciles: Reconciles::new(registry, &crate::BUILD),
            leader: Gauge::default(),
            rollouts: Rollouts::new(registry),
            agent_syncs: AgentSyncs::new(registry),
        };
        registry.register(
            "node_configuration_controller_leader",
            "1 while this controller replica acts, which is always without leader election",
            metrics.leader.clone(),
        );
        metrics
    }

    pub fn reconciled(&self, ok: bool) {
        self.reconciles.record(ok);
    }
}

#[cfg(test)]
pub mod testing {
    use prometheus_client::encoding::text::encode;
    use prometheus_client::registry::Registry;

    pub fn scrape(registry: &Registry) -> String {
        let mut body = String::new();
        encode(&mut body, registry).unwrap();
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_controller_exposes_its_own_metrics_only() {
        let mut registry = Registry::default();
        let metrics = Metrics::new(&mut registry);
        metrics.reconciled(true);
        metrics.leader.set(1);
        let body = testing::scrape(&registry);
        for needle in [
            "node_configuration_build_info{version=",
            "node_configuration_reconcile_total{result=\"success\"} 1",
            "node_configuration_controller_leader 1",
            "node_configuration_controller_agent_sync_total{kind=\"DaemonSet\",result=\"error\"} 0",
            "node_configuration_controller_convergence_seconds_count 0",
        ] {
            assert!(body.contains(needle), "missing {needle:?} in:\n{body}");
        }
        assert!(!body.contains("node_configuration_agent"), "{body}");
    }
}
