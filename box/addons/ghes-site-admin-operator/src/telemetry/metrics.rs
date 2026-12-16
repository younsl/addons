use prometheus_client::encoding::EncodeLabelSet;
use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::gauge::Gauge;
use prometheus_client::metrics::histogram::{Histogram, exponential_buckets};
use prometheus_client::registry::Registry;

pub const PREFIX: &str = "ghes_site_admin_operator";

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct RequestLabels {
    pub method: String,
    pub code: String,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct ResultLabels {
    pub kind: String,
    pub result: String,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct KindLabels {
    pub kind: String,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct ActionLabels {
    pub action: String,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct ChangeLabels {
    pub resource: String,
    pub action: String,
}

type HistogramFamily = Family<KindLabels, Histogram, fn() -> Histogram>;

fn duration_histogram() -> Histogram {
    Histogram::new(exponential_buckets(0.05, 2.0, 10))
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, EncodeLabelSet)]
struct BuildInfoLabels {
    version: String,
    revision: String,
    rust_version: String,
    arch: String,
}

pub struct Metrics {
    pub reconcile_total: Family<ResultLabels, Counter>,
    pub reconcile_duration_seconds: HistogramFamily,
    pub membership_changes_total: Family<ChangeLabels, Counter>,
    pub github_requests_total: Family<RequestLabels, Counter>,
    pub mirror_changes_total: Family<ActionLabels, Counter>,
    pub gitlab_requests_total: Family<RequestLabels, Counter>,
    pub actions_sync_changes_total: Family<ActionLabels, Counter>,
}

impl Metrics {
    pub fn new(registry: &mut Registry) -> Self {
        let m = Self {
            reconcile_total: Family::default(),
            reconcile_duration_seconds: Family::new_with_constructor(duration_histogram),
            membership_changes_total: Family::default(),
            github_requests_total: Family::default(),
            mirror_changes_total: Family::default(),
            gitlab_requests_total: Family::default(),
            actions_sync_changes_total: Family::default(),
        };
        registry.register(
            "reconcile",
            "Reconciles by resource kind and result (success or error)",
            m.reconcile_total.clone(),
        );
        registry.register(
            "reconcile_duration_seconds",
            "Time spent reconciling one resource, by kind",
            m.reconcile_duration_seconds.clone(),
        );
        registry.register(
            "membership_changes",
            "Team memberships added or removed and organization roles set on GitHub",
            m.membership_changes_total.clone(),
        );
        registry.register(
            "github_requests",
            "GitHub REST API requests by method and HTTP status code",
            m.github_requests_total.clone(),
        );
        registry.register(
            "mirror_changes",
            "Repositories created and GitLab push mirrors created, updated, or deleted",
            m.mirror_changes_total.clone(),
        );
        registry.register(
            "gitlab_requests",
            "GitLab REST API requests by method and HTTP status code",
            m.gitlab_requests_total.clone(),
        );
        registry.register(
            "actions_sync_changes",
            "Organizations and repositories ActionsSync created and refs it pushed",
            m.actions_sync_changes_total.clone(),
        );
        m
    }

    pub fn reconciled(&self, kind: &str, ok: bool, seconds: f64) {
        self.reconcile_total
            .get_or_create(&ResultLabels {
                kind: kind.to_string(),
                result: if ok { "success" } else { "error" }.to_string(),
            })
            .inc();
        self.reconcile_duration_seconds
            .get_or_create(&KindLabels {
                kind: kind.to_string(),
            })
            .observe(seconds);
    }

    pub fn membership_changed(&self, resource: &str, action: &str, count: usize) {
        if count > 0 {
            self.membership_changes_total
                .get_or_create(&ChangeLabels {
                    resource: resource.to_string(),
                    action: action.to_string(),
                })
                .inc_by(u64::try_from(count).unwrap_or(u64::MAX));
        }
    }

    pub fn mirror_changed(&self, action: &str, count: usize) {
        Self::add(&self.mirror_changes_total, action, count);
    }

    pub fn actions_sync_changed(&self, action: &str, count: usize) {
        Self::add(&self.actions_sync_changes_total, action, count);
    }

    fn add(family: &Family<ActionLabels, Counter>, action: &str, count: usize) {
        if count > 0 {
            family
                .get_or_create(&ActionLabels {
                    action: action.to_string(),
                })
                .inc_by(u64::try_from(count).unwrap_or(u64::MAX));
        }
    }
}

pub fn register_build_info(registry: &mut Registry) {
    let info = Family::<BuildInfoLabels, Gauge>::default();
    info.get_or_create(&BuildInfoLabels {
        version: crate::VERSION.to_string(),
        revision: crate::COMMIT.to_string(),
        rust_version: crate::RUSTC_VERSION.to_string(),
        arch: crate::ARCH.to_string(),
    })
    .set(1);
    registry.register("build_info", "Build information", info);
}

pub fn encode(registry: &Registry) -> Result<String, std::fmt::Error> {
    let mut out = String::new();
    prometheus_client::encoding::text::encode(&mut out, registry)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_encode_with_the_prefix() {
        let mut registry = Registry::with_prefix(PREFIX);
        register_build_info(&mut registry);
        let m = Metrics::new(&mut registry);
        m.reconciled("Team", true, 0.2);
        m.reconciled("Organization", false, 0.1);
        m.membership_changed("team", "add", 2);
        m.membership_changed("team", "remove", 0);
        m.mirror_changed("create", 3);
        m.mirror_changed("delete", 0);
        m.actions_sync_changed("update_ref", 4);
        m.github_requests_total
            .get_or_create(&RequestLabels {
                method: "GET".into(),
                code: "200".into(),
            })
            .inc();

        let text = encode(&registry).unwrap();
        assert!(
            text.contains(
                r#"ghes_site_admin_operator_reconcile_total{kind="Team",result="success"} 1"#
            ),
            "{text}"
        );
        assert!(
            text.contains(r#"ghes_site_admin_operator_membership_changes_total{resource="team",action="add"} 2"#),
            "{text}"
        );
        assert!(!text.contains(r#"action="remove""#), "{text}");
        assert!(
            text.contains(r#"ghes_site_admin_operator_mirror_changes_total{action="create"} 3"#),
            "{text}"
        );
        assert!(!text.contains(r#"action="delete""#), "{text}");
        assert!(
            text.contains(
                r#"ghes_site_admin_operator_actions_sync_changes_total{action="update_ref"} 4"#
            ),
            "{text}"
        );
        assert!(
            text.contains(
                r#"ghes_site_admin_operator_github_requests_total{method="GET",code="200"} 1"#
            ),
            "{text}"
        );
        assert!(
            text.contains("ghes_site_admin_operator_build_info{"),
            "{text}"
        );
        assert!(
            text.contains(r#"ghes_site_admin_operator_reconcile_duration_seconds_count{kind="Organization"} 1"#),
            "{text}"
        );
    }
}
