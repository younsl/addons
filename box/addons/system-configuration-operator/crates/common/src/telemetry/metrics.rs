use prometheus_client::encoding::EncodeLabelSet;
use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::info::Info;
use prometheus_client::registry::Registry;

use crate::boot::Build;

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct ReconcileLabels {
    pub result: &'static str,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct BuildLabels {
    version: &'static str,
    revision: &'static str,
    rust_version: &'static str,
}

pub fn register_build(registry: &mut Registry, name: &str, build: &Build) {
    registry.register(
        name,
        "Build information",
        Info::new(BuildLabels {
            version: build.version,
            revision: build.commit,
            rust_version: build.rustc_version,
        }),
    );
}

#[derive(Clone, Default)]
pub struct Reconciles(Family<ReconcileLabels, Counter>);

impl Reconciles {
    pub fn new(registry: &mut Registry, build: &Build) -> Self {
        let reconciles = Self::default();
        register_build(registry, "node_configuration_build", build);
        registry.register(
            "node_configuration_reconcile",
            "Reconciles in the controller and runs in the agent by result",
            reconciles.0.clone(),
        );
        reconciles
    }

    pub fn record(&self, ok: bool) {
        let result = if ok { "success" } else { "error" };
        self.0.get_or_create(&ReconcileLabels { result }).inc();
    }
}
