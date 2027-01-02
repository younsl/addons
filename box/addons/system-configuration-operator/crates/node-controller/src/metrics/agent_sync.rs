use std::sync::atomic::AtomicI64;

use prometheus_client::encoding::EncodeLabelSet;
use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::gauge::Gauge;
use prometheus_client::registry::Registry;

pub const DAEMON_SET: &str = "DaemonSet";
pub const POD_MONITOR: &str = "PodMonitor";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncResult {
    Success,
    /// The request failed, so the same object may pass on a retry.
    Error,
    /// The object itself is invalid, so a retry cannot pass.
    Rejected,
}

impl SyncResult {
    const ALL: [Self; 3] = [Self::Success, Self::Error, Self::Rejected];

    const fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Error => "error",
            Self::Rejected => "rejected",
        }
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct SyncLabels {
    kind: &'static str,
    result: &'static str,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct KindLabels {
    kind: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct AgentSyncs {
    total: Family<SyncLabels, Counter>,
    last_success: Family<KindLabels, Gauge<i64, AtomicI64>>,
}

impl AgentSyncs {
    pub fn new(registry: &mut Registry) -> Self {
        let syncs = Self::default();
        // increase() misses the first failure of a series that starts at 1.
        for kind in [DAEMON_SET, POD_MONITOR] {
            for result in SyncResult::ALL {
                drop(syncs.total.get_or_create(&SyncLabels {
                    kind,
                    result: result.as_str(),
                }));
            }
        }
        registry.register(
            "node_configuration_controller_agent_sync",
            "Syncs of the agent DaemonSet and its PodMonitor with the chart template by kind and result",
            syncs.total.clone(),
        );
        registry.register(
            "node_configuration_controller_agent_sync_last_success_timestamp_seconds",
            "Unix time of the last successful sync by kind, also when nothing changed",
            syncs.last_success.clone(),
        );
        syncs
    }

    pub fn record(&self, kind: &'static str, result: SyncResult) {
        self.total
            .get_or_create(&SyncLabels {
                kind,
                result: result.as_str(),
            })
            .inc();
        if result == SyncResult::Success {
            self.last_success
                .get_or_create(&KindLabels { kind })
                .set(chrono::Utc::now().timestamp());
        }
    }

    #[cfg(test)]
    pub fn count(&self, kind: &'static str, result: SyncResult) -> u64 {
        self.total
            .get_or_create(&SyncLabels {
                kind,
                result: result.as_str(),
            })
            .get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::testing::scrape;

    const LAST_SUCCESS: &str =
        "node_configuration_controller_agent_sync_last_success_timestamp_seconds{kind=";

    #[test]
    fn only_a_success_moves_the_timestamp() {
        let mut registry = Registry::default();
        let syncs = AgentSyncs::new(&mut registry);
        syncs.record(POD_MONITOR, SyncResult::Error);
        syncs.record(POD_MONITOR, SyncResult::Rejected);
        let body = scrape(&registry);
        assert!(!body.contains(LAST_SUCCESS), "{body}");
        for needle in [
            "agent_sync_total{kind=\"PodMonitor\",result=\"error\"} 1",
            "agent_sync_total{kind=\"PodMonitor\",result=\"rejected\"} 1",
            "agent_sync_total{kind=\"DaemonSet\",result=\"success\"} 0",
        ] {
            assert!(body.contains(needle), "missing {needle:?} in:\n{body}");
        }

        syncs.record(DAEMON_SET, SyncResult::Success);
        let body = scrape(&registry);
        assert!(
            body.contains(&format!("{LAST_SUCCESS}\"DaemonSet\"}}")),
            "{body}"
        );
        assert!(
            !body.contains(&format!("{LAST_SUCCESS}\"PodMonitor\"}}")),
            "{body}"
        );
    }
}
