//! The Prometheus metrics of the storage controllers. They keep the
//! `volume_autoscaler_` prefix of the addon they come from, so dashboards and
//! alerts written for it keep working.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::gauge::Gauge as GaugeOf;
use prometheus_client::registry::{Metric, Registry};

use super::instance_snapshot::InstanceSnapshot;

// The unused volume series are split the way Prometheus splits identity from
// measurement: an _info gauge that is always 1 and carries every descriptive
// label, and value gauges keyed by nothing but the object's own name.
const UNUSED_PVC_INFO_LABELS: [&str; 6] = [
    "namespace",
    "name",
    "volume_name",
    "volume_id",
    "storage_class",
    "reason",
];
const UNUSED_PV_INFO_LABELS: [&str; 7] = [
    "name",
    "volume_id",
    "storage_class",
    "reason",
    "reclaim_policy",
    "claim_namespace",
    "claim_name",
];
const UNUSED_PVC_LABELS: [&str; 2] = ["namespace", "name"];
const UNUSED_PV_LABELS: [&str; 1] = ["name"];

/// The shared identity label set of the per-node throughput gauges.
const NODE_LABELS: [&str; 3] = ["node", "instance_id", "volume_id"];

/// The identity label set of the per-claim gauges.
const CLAIM_LABELS: [&str; 3] = ["namespace", "persistentvolumeclaim", "autoscaler"];
const CLAIM_RESOURCE_LABELS: [&str; 4] = [
    "namespace",
    "persistentvolumeclaim",
    "autoscaler",
    "resource",
];

type Gauge = GaugeOf<f64, AtomicU64>;
type Labels<const N: usize> = [(&'static str, String); N];

/// One metric per combination of label values.
struct Vector<M, const N: usize> {
    names: [&'static str; N],
    family: Family<Labels<N>, M>,
}

type GaugeVec<const N: usize> = Vector<Gauge, N>;
type CounterVec<const N: usize> = Vector<Counter, N>;

impl<M: Clone + Default, const N: usize> Vector<M, N> {
    fn labels(&self, values: &[&str; N]) -> Labels<N> {
        let mut labels = std::array::from_fn(|i| (self.names[i], values[i].to_string()));
        labels.sort_unstable_by_key(|(name, _)| *name);
        labels
    }

    fn with_label_values(&self, values: &[&str; N]) -> M {
        self.family.get_or_create(&self.labels(values)).clone()
    }

    fn remove_label_values(&self, values: &[&str; N]) {
        self.family.remove(&self.labels(values));
    }

    fn reset(&self) {
        self.family.clear();
    }
}

/// Holds the application's Prometheus collectors and implements every
/// subsystem's recorder trait.
pub struct Metrics {
    #[cfg(test)]
    registry: Registry,
    instances: InstanceSnapshot,
    resize_total: CounterVec<2>,
    skip_total: CounterVec<2>,
    error_total: CounterVec<1>,
    reconcile_total: Counter,
    policy_instances: GaugeVec<1>,
    protective_cordon_total: CounterVec<2>,

    node_current_mibps: GaugeVec<3>,
    node_peak_mibps: GaugeVec<3>,
    node_recommended_mibps: GaugeVec<3>,
    recommendation_total: CounterVec<2>,
    throughput_apply_total: CounterVec<1>,
    throughput_apply_skip_total: CounterVec<1>,
    recommender_reconcile_total: Counter,

    unused_pvc_info: GaugeVec<6>,
    unused_pv_info: GaugeVec<7>,
    unused_pvc_age: GaugeVec<2>,
    unused_pvc_capacity: GaugeVec<2>,
    unused_pv_age: GaugeVec<1>,
    unused_pv_capacity: GaugeVec<1>,
    unused_total: GaugeVec<2>,
    unused_capacity_total: GaugeVec<2>,
    unused_scan_total: Counter,
    unused_scan_failure_total: Counter,
    unused_scan_last_success: Gauge,
    unused_scan_duration: Gauge,
    orphan_pvc_cleanup_total: CounterVec<1>,
    orphan_pvc_cleanup_scheduled: Gauge,

    claim_utilization: GaugeVec<4>,
    claim_capacity: GaugeVec<3>,
    claim_resize_total: CounterVec<3>,
    claim_skip_total: CounterVec<3>,
    claim_reconcile_total: CounterVec<3>,
    leader: Gauge,
}

/// Registers under the name the sample carries. The encoder appends `_total`
/// to a counter and a period to every help text on its own.
fn register(registry: &mut Registry, name: &str, help: &str, metric: impl Metric) {
    registry.register(
        name.trim_end_matches("_total"),
        help.trim_end_matches('.'),
        metric,
    );
}

fn vector<M, const N: usize>(
    registry: &mut Registry,
    name: &str,
    help: &str,
    names: &[&'static str; N],
) -> Vector<M, N>
where
    M: Clone + Default,
    Family<Labels<N>, M>: Metric,
{
    let family = Family::default();
    register(registry, name, help, family.clone());
    Vector {
        names: *names,
        family,
    }
}

fn single<M: Clone + Default + Metric>(registry: &mut Registry, name: &str, help: &str) -> M {
    let metric = M::default();
    register(registry, name, help, metric.clone());
    metric
}

#[cfg(test)]
impl Default for Metrics {
    fn default() -> Self {
        let mut registry = Registry::default();
        let metrics = Self::new(&mut registry);
        Self {
            registry,
            ..metrics
        }
    }
}

impl Metrics {
    /// Builds the collectors and registers them.
    #[allow(clippy::too_many_lines)]
    pub fn new(r: &mut Registry) -> Self {
        let instances = InstanceSnapshot::default();
        r.register_collector(Box::new(instances.clone()));
        Self {
            instances,
            resize_total: vector(
                r,
                "volume_autoscaler_resize_total",
                "Total resize attempts by result and targeting InstanceVolumeAutoscaler (policy).",
                &["result", "policy"],
            ),
            skip_total: vector(
                r,
                "volume_autoscaler_skip_total",
                "Total instances skipped without a resize attempt, by reason and targeting InstanceVolumeAutoscaler (policy).",
                &["reason", "policy"],
            ),
            error_total: vector(
                r,
                "volume_autoscaler_error_total",
                "Total errors by reconcile stage.",
                &["stage"],
            ),
            reconcile_total: single(
                r,
                "volume_autoscaler_reconcile_total",
                "Total reconcile passes started.",
            ),
            policy_instances: vector(
                r,
                "volume_autoscaler_policy_instances",
                "Number of discovered instances each InstanceVolumeAutoscaler (the policy label) targets in the latest pass, 0 for one held back as ambiguous.",
                &["policy"],
            ),
            node_current_mibps: vector(
                r,
                "volume_autoscaler_node_throughput_current_mibps",
                "Provisioned EBS throughput in MiB/s of the volume attached to each Kubernetes node.",
                &NODE_LABELS,
            ),
            node_peak_mibps: vector(
                r,
                "volume_autoscaler_node_throughput_observed_peak_mibps",
                "Observed peak EBS throughput in MiB/s per Kubernetes node over the configured observation window.",
                &NODE_LABELS,
            ),
            node_recommended_mibps: vector(
                r,
                "volume_autoscaler_node_throughput_recommended_mibps",
                "Recommended EBS throughput in MiB/s per Kubernetes node. Equal to the current value when no change is recommended.",
                &NODE_LABELS,
            ),
            recommendation_total: vector(
                r,
                "volume_autoscaler_recommendation_total",
                "Total throughput recommendations published, by action (increase, decrease, none, unknown) and reason.",
                &["action", "reason"],
            ),
            protective_cordon_total: vector(
                r,
                "volume_autoscaler_protective_cordon_total",
                "Total protective cordon changes on Nodes whose root filesystem usage crossed the threshold, by action (cordon, uncordon) and result (success, failure).",
                &["action", "result"],
            ),
            throughput_apply_total: vector(
                r,
                "volume_autoscaler_throughput_apply_total",
                "Total throughput piggyback attempts on volume size modifications, by result (applied, fallback_size_only).",
                &["result"],
            ),
            throughput_apply_skip_total: vector(
                r,
                "volume_autoscaler_throughput_apply_skip_total",
                "Total volume size modifications that carried no throughput piggyback, by reason (no_recommendation, stale, not_increase).",
                &["reason"],
            ),
            recommender_reconcile_total: single(
                r,
                "volume_autoscaler_recommender_reconcile_total",
                "Total throughput recommender passes started.",
            ),
            unused_pvc_info: vector(
                r,
                "volume_autoscaler_unused_pvc_info",
                "Always 1, one series per reported unused PersistentVolumeClaim. Carries the descriptive labels the report is listed by (namespace, name, volume_name, volume_id, storage_class, reason); join it to unused_pvc_age_seconds and unused_pvc_capacity_bytes on namespace and name for the numbers.",
                &UNUSED_PVC_INFO_LABELS,
            ),
            unused_pv_info: vector(
                r,
                "volume_autoscaler_unused_pv_info",
                "Always 1, one series per reported unused PersistentVolume. Carries the descriptive labels the report is listed by (name, volume_id, storage_class, reason, reclaim_policy, claim_namespace, claim_name); join it to unused_pv_age_seconds and unused_pv_capacity_bytes on name for the numbers.",
                &UNUSED_PV_INFO_LABELS,
            ),
            unused_pvc_age: vector(
                r,
                "volume_autoscaler_unused_pvc_age_seconds",
                "How long each reported PersistentVolumeClaim has been continuously unused, in seconds. Only claims past unusedVolumeScan.minUnusedAge are exported. Descriptive labels live on unused_pvc_info.",
                &UNUSED_PVC_LABELS,
            ),
            unused_pvc_capacity: vector(
                r,
                "volume_autoscaler_unused_pvc_capacity_bytes",
                "Provisioned capacity in bytes of each reported unused PersistentVolumeClaim. Keyed identically to the age gauge so the two join without relabeling.",
                &UNUSED_PVC_LABELS,
            ),
            unused_pv_age: vector(
                r,
                "volume_autoscaler_unused_pv_age_seconds",
                "How long each reported PersistentVolume has been continuously unused, in seconds. Descriptive labels live on unused_pv_info.",
                &UNUSED_PV_LABELS,
            ),
            unused_pv_capacity: vector(
                r,
                "volume_autoscaler_unused_pv_capacity_bytes",
                "Provisioned capacity in bytes of each reported unused PersistentVolume. Keyed identically to the age gauge so the two join without relabeling.",
                &UNUSED_PV_LABELS,
            ),
            unused_total: vector(
                r,
                "volume_autoscaler_unused_objects",
                "Number of reported unused objects in the latest scan, by kind and reason. Every known reason is published on every pass, so a reason that has stopped occurring reads as zero rather than as no data.",
                &["kind", "reason"],
            ),
            unused_capacity_total: vector(
                r,
                "volume_autoscaler_unused_objects_capacity_bytes",
                "Total provisioned capacity in bytes held by reported unused objects in the latest scan, by kind and reason.",
                &["kind", "reason"],
            ),
            unused_scan_total: single(
                r,
                "volume_autoscaler_unused_scan_total",
                "Total unused volume scan passes started.",
            ),
            unused_scan_failure_total: single(
                r,
                "volume_autoscaler_unused_scan_failure_total",
                "Total unused volume scan passes that ended in an error. Subtract it from unused_scan_total for the number that succeeded; error_total counts per-object failures inside a pass, which is a different unit of work.",
            ),
            unused_scan_last_success: single(
                r,
                "volume_autoscaler_unused_scan_last_success_timestamp_seconds",
                "Unix timestamp of the last unused volume scan pass that completed without error. Zero until the first one does. Alert on time() minus this value rather than on a boolean up gauge: the findings gauges are republished every pass and hold their last value forever, so age is the only thing that distinguishes a fresh report from a frozen one.",
            ),
            orphan_pvc_cleanup_total: vector(
                r,
                "volume_autoscaler_orphan_pvc_cleanup_total",
                "Orphan PVC cleanup actions by action (scheduled, canceled, deleted, failed, deferred, skipped_in_use, snapshot_started, snapshot_pending, dry_run). Only claims are ever deleted, never a volume.",
                &["action"],
            ),
            orphan_pvc_cleanup_scheduled: single(
                r,
                "volume_autoscaler_orphan_pvc_cleanup_scheduled",
                "PersistentVolumeClaims scheduled for deletion and not yet deleted after the latest scan. Alert on it to review deletions before their notice runs out.",
            ),
            unused_scan_duration: single(
                r,
                "volume_autoscaler_unused_scan_duration_seconds",
                "Wall-clock duration of the most recent unused volume scan pass, successful or not. The pass reads the whole cluster in four list calls, so a rising value is the API server slowing down before it starts failing.",
            ),
            claim_utilization: vector(
                r,
                "volume_autoscaler_claim_utilization_percent",
                "Most recently measured utilization percent per PersistentVolumeClaim, by resource (storage or inodes).",
                &CLAIM_RESOURCE_LABELS,
            ),
            claim_capacity: vector(
                r,
                "volume_autoscaler_claim_capacity_bytes",
                "Most recently observed status.capacity.storage per PersistentVolumeClaim.",
                &CLAIM_LABELS,
            ),
            claim_resize_total: vector(
                r,
                "volume_autoscaler_claim_resize_total",
                "PersistentVolumeClaim resize requests by result (success or failure).",
                &["namespace", "autoscaler", "result"],
            ),
            claim_skip_total: vector(
                r,
                "volume_autoscaler_claim_skip_total",
                "PersistentVolumeClaims evaluated without a resize request, by reason.",
                &["namespace", "autoscaler", "reason"],
            ),
            claim_reconcile_total: vector(
                r,
                "volume_autoscaler_claim_reconcile_total",
                "PersistentVolumeClaimAutoscaler reconciles by result (success or error).",
                &["namespace", "autoscaler", "result"],
            ),
            leader: single(
                r,
                "volume_autoscaler_leader",
                "1 on the replica currently running the reconcile loops, 0 on every other replica. Scope liveness alerts to it: a follower publishes no scan or reconcile activity by design, and an alert that ignores this fires on every non-leader.",
            ),
            #[cfg(test)]
            registry: Registry::default(),
        }
    }

    #[cfg(test)]
    pub fn render(&self) -> String {
        let mut out = String::new();
        prometheus_client::encoding::text::encode(&mut out, &self.registry).unwrap();
        out
    }

    /// Clears the per-node throughput gauges at the start of a recommender
    /// pass. Nodes are short-lived under Karpenter, and without the reset a
    /// terminated node's last reading would stay exported forever.
    pub fn reset_node_throughput(&self) {
        self.node_current_mibps.reset();
        self.node_peak_mibps.reset();
        self.node_recommended_mibps.reset();
    }

    /// Records one node's provisioned, observed, and recommended throughput.
    pub fn observe_node_throughput(
        &self,
        node: &str,
        instance_id: &str,
        volume_id: &str,
        current: f64,
        peak: f64,
        recommended: f64,
    ) {
        let labels = [node, instance_id, volume_id];
        self.node_current_mibps
            .with_label_values(&labels)
            .set(current);
        self.node_peak_mibps.with_label_values(&labels).set(peak);
        self.node_recommended_mibps
            .with_label_values(&labels)
            .set(recommended);
    }

    /// Counts one published recommendation by action and reason.
    pub fn observe_recommendation(&self, action: &str, reason: &str) {
        self.recommendation_total
            .with_label_values(&[action, reason])
            .inc();
    }

    /// Records an instance's measured usage, exported once the pass is published.
    pub fn observe_usage(
        &self,
        instance_id: &str,
        device: &str,
        volume_id: &str,
        name: &str,
        percent: f64,
    ) {
        self.instances
            .record_usage(instance_id, device, volume_id, name, percent);
    }

    /// Records an instance's root volume size, exported once the pass is published.
    pub fn observe_volume_size(
        &self,
        instance_id: &str,
        device: &str,
        volume_id: &str,
        name: &str,
        size_gib: i32,
    ) {
        self.instances
            .record_size(instance_id, device, volume_id, name, f64::from(size_gib));
    }

    /// Ends an instance reconcile pass. The per-instance gauges switch to this
    /// pass's readings for the `live` instances and drop every other instance.
    pub fn publish_instances(&self, live: &HashSet<String>) {
        self.instances.publish(live);
    }

    /// Counts a resize attempt by outcome and matched policy.
    pub fn observe_resize(&self, success: bool, policy: &str) {
        let result = if success { "success" } else { "failure" };
        self.resize_total.with_label_values(&[result, policy]).inc();
    }

    /// Counts an instance skipped without a resize attempt.
    pub fn observe_skip(&self, reason: &str, policy: &str) {
        self.skip_total.with_label_values(&[reason, policy]).inc();
    }

    /// Records, per resize policy, how many discovered instances matched it in
    /// the latest reconcile pass. Policies that matched nothing this pass are
    /// set to 0 so stale counts do not linger.
    pub fn observe_policy_instances(&self, counts: &HashMap<String, usize>) {
        self.policy_instances.reset();
        for (policy, n) in counts {
            #[allow(clippy::cast_precision_loss)]
            self.policy_instances
                .with_label_values(&[policy])
                .set(*n as f64);
        }
    }

    /// Counts one protective cordon or uncordon attempt on a Node.
    pub fn observe_protective_cordon(&self, action: &str, result: &str) {
        self.protective_cordon_total
            .with_label_values(&[action, result])
            .inc();
    }

    /// Counts one attempted throughput piggyback: applied, or
    /// `fallback_size_only` when the combined request was rejected.
    pub fn observe_throughput_apply(&self, result: &str) {
        self.throughput_apply_total
            .with_label_values(&[result])
            .inc();
    }

    /// Counts one volume modification that proceeded without a throughput
    /// piggyback, by reason.
    pub fn observe_throughput_apply_skip(&self, reason: &str) {
        self.throughput_apply_skip_total
            .with_label_values(&[reason])
            .inc();
    }

    /// Counts a recommender pass start.
    pub fn observe_recommender_reconcile(&self) {
        self.recommender_reconcile_total.inc();
    }

    /// Clears every unused volume gauge at the start of a scan pass, so a
    /// deleted object's last reading does not stay exported forever.
    pub fn reset_unused_volumes(&self) {
        self.unused_pvc_info.reset();
        self.unused_pv_info.reset();
        self.unused_pvc_age.reset();
        self.unused_pvc_capacity.reset();
        self.unused_pv_age.reset();
        self.unused_pv_capacity.reset();
        self.unused_total.reset();
        self.unused_capacity_total.reset();
    }

    /// Counts one orphan PVC cleanup action.
    pub fn observe_orphan_pvc_cleanup(&self, action: &str) {
        self.orphan_pvc_cleanup_total
            .with_label_values(&[action])
            .inc();
    }

    /// Publishes how many claims are waiting out their deletion notice.
    #[allow(clippy::cast_precision_loss)]
    pub fn observe_orphan_pvc_cleanup_scheduled(&self, count: usize) {
        self.orphan_pvc_cleanup_scheduled.set(count as f64);
    }

    /// Records one reported unused `PersistentVolumeClaim`.
    #[allow(clippy::too_many_arguments)]
    pub fn observe_unused_pvc(
        &self,
        namespace: &str,
        name: &str,
        volume_name: &str,
        volume_id: &str,
        storage_class: &str,
        reason: &str,
        age_seconds: f64,
        capacity_bytes: f64,
    ) {
        self.unused_pvc_info
            .with_label_values(&[
                namespace,
                name,
                volume_name,
                volume_id,
                storage_class,
                reason,
            ])
            .set(1.0);
        self.unused_pvc_age
            .with_label_values(&[namespace, name])
            .set(age_seconds);
        self.unused_pvc_capacity
            .with_label_values(&[namespace, name])
            .set(capacity_bytes);
    }

    /// Records one reported unused `PersistentVolume`.
    #[allow(clippy::too_many_arguments)]
    pub fn observe_unused_pv(
        &self,
        name: &str,
        volume_id: &str,
        storage_class: &str,
        reason: &str,
        reclaim_policy: &str,
        claim_namespace: &str,
        claim_name: &str,
        age_seconds: f64,
        capacity_bytes: f64,
    ) {
        self.unused_pv_info
            .with_label_values(&[
                name,
                volume_id,
                storage_class,
                reason,
                reclaim_policy,
                claim_namespace,
                claim_name,
            ])
            .set(1.0);
        self.unused_pv_age
            .with_label_values(&[name])
            .set(age_seconds);
        self.unused_pv_capacity
            .with_label_values(&[name])
            .set(capacity_bytes);
    }

    /// Records the count and total capacity of one kind and reason.
    pub fn observe_unused_summary(
        &self,
        kind: &str,
        reason: &str,
        count: usize,
        capacity_bytes: i64,
    ) {
        #[allow(clippy::cast_precision_loss)]
        self.unused_total
            .with_label_values(&[kind, reason])
            .set(count as f64);
        #[allow(clippy::cast_precision_loss)]
        self.unused_capacity_total
            .with_label_values(&[kind, reason])
            .set(capacity_bytes as f64);
    }

    /// Counts a scan pass start.
    pub fn observe_unused_scan(&self) {
        self.unused_scan_total.inc();
    }

    /// Records how one scan pass ended. A pass that returned no error stamps
    /// the success timestamp. The duration is recorded either way.
    pub fn observe_unused_scan_result(&self, duration: Duration, failed: bool) {
        self.unused_scan_duration.set(duration.as_secs_f64());
        if failed {
            self.unused_scan_failure_total.inc();
            return;
        }
        #[allow(clippy::cast_precision_loss)]
        self.unused_scan_last_success
            .set(chrono::Utc::now().timestamp() as f64);
    }

    /// Records whether this replica is the one running the reconcile loops.
    pub fn set_leader(&self, leading: bool) {
        self.leader.set(if leading { 1.0 } else { 0.0 });
    }

    /// Counts an error in the given reconcile stage.
    pub fn observe_error(&self, stage: &str) {
        self.error_total.with_label_values(&[stage]).inc();
    }

    /// Counts a reconcile pass start.
    pub fn observe_reconcile(&self) {
        self.reconcile_total.inc();
    }

    /// Records one claim's capacity and utilization. A resource without a
    /// measurement has its series removed so a stale value does not linger.
    pub fn observe_claim(
        &self,
        id: [&str; 3],
        capacity_bytes: Option<f64>,
        utilization: [(&str, Option<i32>); 2],
    ) {
        match capacity_bytes {
            Some(b) => {
                self.claim_capacity.with_label_values(&id).set(b);
            }
            None => self.claim_capacity.remove_label_values(&id),
        }
        for (resource, value) in utilization {
            let labels = [id[0], id[1], id[2], resource];
            match value {
                Some(v) => {
                    self.claim_utilization
                        .with_label_values(&labels)
                        .set(f64::from(v));
                }
                None => self.claim_utilization.remove_label_values(&labels),
            }
        }
    }

    /// Counts a claim resize request by outcome.
    pub fn observe_claim_resize(&self, namespace: &str, autoscaler: &str, success: bool) {
        let result = if success { "success" } else { "failure" };
        self.claim_resize_total
            .with_label_values(&[namespace, autoscaler, result])
            .inc();
    }

    /// Counts a claim evaluated without a resize request.
    pub fn observe_claim_skip(&self, namespace: &str, autoscaler: &str, reason: &str) {
        self.claim_skip_total
            .with_label_values(&[namespace, autoscaler, reason])
            .inc();
    }

    /// Counts one autoscaler reconcile by outcome.
    pub fn observe_claim_reconcile(&self, namespace: &str, autoscaler: &str, failed: bool) {
        let result = if failed { "error" } else { "success" };
        self.claim_reconcile_total
            .with_label_values(&[namespace, autoscaler, result])
            .inc();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_observations_render() {
        let m = Metrics::default();
        let id = ["ns", "data-web-0", "web"];
        m.observe_claim(id, Some(1024.0), [("storage", Some(85)), ("inodes", None)]);
        m.observe_claim_resize("ns", "web", true);
        m.observe_claim_skip("ns", "web", "BelowTarget");
        m.observe_claim_reconcile("ns", "web", false);
        let out = m.render();
        assert!(out.contains(r#"volume_autoscaler_claim_utilization_percent{autoscaler="web",namespace="ns",persistentvolumeclaim="data-web-0",resource="storage"} 85"#), "{out}");
        assert!(!out.contains(r#"resource="inodes""#), "{out}");
        assert!(
            out.contains("volume_autoscaler_claim_capacity_bytes"),
            "{out}"
        );
        assert!(out.contains(r#"volume_autoscaler_claim_resize_total{autoscaler="web",namespace="ns",result="success"} 1"#), "{out}");
        assert!(out.contains(r#"reason="BelowTarget""#), "{out}");
        assert!(out.contains(r#"volume_autoscaler_claim_reconcile_total{autoscaler="web",namespace="ns",result="success"} 1"#), "{out}");
        m.observe_claim(id, None, [("storage", None), ("inodes", None)]);
        let out = m.render();
        assert!(
            !out.contains("volume_autoscaler_claim_utilization_percent{"),
            "{out}"
        );
        assert!(
            !out.contains("volume_autoscaler_claim_capacity_bytes{"),
            "{out}"
        );
    }

    #[test]
    fn resizer_observations_render() {
        let m = Metrics::default();
        m.observe_usage("i-1", "/dev/xvda", "vol-1", "web", 85.0);
        m.observe_volume_size("i-1", "/dev/xvda", "vol-1", "web", 100);
        m.publish_instances(&HashSet::from(["i-1".to_string()]));
        m.observe_resize(true, "default");
        m.observe_resize(false, "db");
        m.observe_skip("cooldown", "default");
        m.observe_error("measure");
        m.observe_reconcile();
        m.observe_policy_instances(&HashMap::from([
            ("default".to_string(), 2usize),
            ("db".to_string(), 0),
        ]));
        m.observe_throughput_apply("applied");
        m.observe_throughput_apply_skip("stale");
        m.observe_protective_cordon("cordon", "success");
        m.observe_recommender_reconcile();
        m.observe_orphan_pvc_cleanup("deleted");
        m.observe_orphan_pvc_cleanup_scheduled(3);
        let out = m.render();
        for want in [
            "volume_autoscaler_orphan_pvc_cleanup_total{action=\"deleted\"} 1",
            "volume_autoscaler_orphan_pvc_cleanup_scheduled 3",
            "volume_autoscaler_root_usage_percent{device=\"/dev/xvda\",instance_id=\"i-1\",name=\"web\",volume_id=\"vol-1\"} 85",
            "volume_autoscaler_root_volume_size_gib{device=\"/dev/xvda\",instance_id=\"i-1\",name=\"web\",volume_id=\"vol-1\"} 100",
            "volume_autoscaler_resize_total{policy=\"default\",result=\"success\"} 1",
            "volume_autoscaler_resize_total{policy=\"db\",result=\"failure\"} 1",
            "volume_autoscaler_skip_total{policy=\"default\",reason=\"cooldown\"} 1",
            "volume_autoscaler_error_total{stage=\"measure\"} 1",
            "volume_autoscaler_reconcile_total 1",
            "volume_autoscaler_policy_instances{policy=\"default\"} 2",
            "volume_autoscaler_policy_instances{policy=\"db\"} 0",
            "volume_autoscaler_throughput_apply_total{result=\"applied\"} 1",
            "volume_autoscaler_throughput_apply_skip_total{reason=\"stale\"} 1",
            "volume_autoscaler_protective_cordon_total{action=\"cordon\",result=\"success\"} 1",
            "volume_autoscaler_recommender_reconcile_total 1",
        ] {
            assert!(out.contains(want), "missing {want}\n{out}");
        }
        // A policy that vanishes from the next pass is reset, not left stale.
        m.observe_policy_instances(&HashMap::from([("default".to_string(), 1usize)]));
        let out = m.render();
        assert!(!out.contains("policy_instances{policy=\"db\"}"), "{out}");
    }

    #[test]
    fn instance_gauges_follow_published_pass() {
        let m = Metrics::default();
        let live = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<HashSet<_>>();
        m.observe_usage("i-1", "/dev/xvda", "vol-1", "web", 50.0);
        m.observe_volume_size("i-1", "/dev/xvda", "vol-1", "web", 30);
        m.observe_usage("i-2", "/dev/xvda", "vol-2", "db", 60.0);
        m.observe_volume_size("i-2", "/dev/xvda", "vol-2", "db", 40);
        assert!(
            !m.render().contains("instance_id="),
            "readings stay pending until the pass is published"
        );
        m.publish_instances(&live(&["i-1", "i-2"]));
        let out = m.render();
        assert!(out.contains("root_usage_percent{device=\"/dev/xvda\",instance_id=\"i-2\",name=\"db\",volume_id=\"vol-2\"} 60"), "{out}");

        // i-1 measured again, i-2 live but unmeasured, i-3 never discovered.
        m.observe_usage("i-1", "/dev/xvda", "vol-1", "web", 55.0);
        m.observe_volume_size("i-2", "/dev/xvda", "vol-2", "db", 40);
        m.observe_usage("i-3", "/dev/xvda", "vol-3", "x", 10.0);
        m.publish_instances(&live(&["i-1", "i-2"]));
        let out = m.render();
        assert!(out.contains("root_usage_percent{device=\"/dev/xvda\",instance_id=\"i-1\",name=\"web\",volume_id=\"vol-1\"} 55"), "{out}");
        assert!(
            !out.contains("root_usage_percent{device=\"/dev/xvda\",instance_id=\"i-2\""),
            "a failed measurement drops the series: {out}"
        );
        assert!(out.contains("root_volume_size_gib{device=\"/dev/xvda\",instance_id=\"i-2\",name=\"db\",volume_id=\"vol-2\"} 40"), "{out}");
        assert!(!out.contains("instance_id=\"i-3\""), "{out}");

        // i-2 terminated: gone from discovery, gone from the gauges.
        m.observe_usage("i-1", "/dev/xvda", "vol-1", "web", 56.0);
        m.publish_instances(&live(&["i-1"]));
        let out = m.render();
        assert!(!out.contains("instance_id=\"i-2\""), "{out}");
        assert!(out.contains("instance_id=\"i-1\""), "{out}");
    }

    #[test]
    fn node_throughput_gauges_reset() {
        let m = Metrics::default();
        m.observe_node_throughput("n1", "i-1", "vol-1", 125.0, 80.5, 250.0);
        m.observe_recommendation("increase", "observed_peak_above_provisioned");
        let out = m.render();
        assert!(out.contains("volume_autoscaler_node_throughput_current_mibps{instance_id=\"i-1\",node=\"n1\",volume_id=\"vol-1\"} 125"), "{out}");
        assert!(out.contains("node_throughput_observed_peak_mibps{instance_id=\"i-1\",node=\"n1\",volume_id=\"vol-1\"} 80.5"));
        assert!(out.contains("node_throughput_recommended_mibps{instance_id=\"i-1\",node=\"n1\",volume_id=\"vol-1\"} 250"));
        assert!(out.contains(
            "recommendation_total{action=\"increase\",reason=\"observed_peak_above_provisioned\"} 1"
        ));
        m.reset_node_throughput();
        assert!(!m.render().contains("node=\"n1\""));
    }

    #[test]
    fn unused_volume_gauges_and_scan_result() {
        let m = Metrics::default();
        m.observe_unused_pvc(
            "ns",
            "claim",
            "pv-1",
            "vol-1",
            "gp3",
            "no_consumer_pod",
            90000.0,
            1024.0,
        );
        m.observe_unused_pv(
            "pv-2", "vol-2", "gp3", "released", "Retain", "ns", "old", 5.0, 2048.0,
        );
        m.observe_unused_summary("persistentvolumeclaim", "no_consumer_pod", 1, 1024);
        m.observe_unused_scan();
        m.observe_unused_scan_result(Duration::from_millis(1500), false);
        m.set_leader(true);
        let out = m.render();
        for want in [
            "unused_pvc_info{name=\"claim\",namespace=\"ns\",reason=\"no_consumer_pod\",storage_class=\"gp3\",volume_id=\"vol-1\",volume_name=\"pv-1\"} 1",
            "unused_pvc_age_seconds{name=\"claim\",namespace=\"ns\"} 90000",
            "unused_pvc_capacity_bytes{name=\"claim\",namespace=\"ns\"} 1024",
            "unused_pv_info{claim_name=\"old\",claim_namespace=\"ns\",name=\"pv-2\",reason=\"released\",reclaim_policy=\"Retain\",storage_class=\"gp3\",volume_id=\"vol-2\"} 1",
            "unused_pv_age_seconds{name=\"pv-2\"} 5",
            "unused_pv_capacity_bytes{name=\"pv-2\"} 2048",
            "unused_objects{kind=\"persistentvolumeclaim\",reason=\"no_consumer_pod\"} 1",
            "unused_objects_capacity_bytes{kind=\"persistentvolumeclaim\",reason=\"no_consumer_pod\"} 1024",
            "unused_scan_total 1",
            "unused_scan_duration_seconds 1.5",
            "volume_autoscaler_leader 1",
        ] {
            assert!(out.contains(want), "missing {want}\n{out}");
        }
        assert!(!out.contains("unused_scan_last_success_timestamp_seconds 0"));
        m.observe_unused_scan_result(Duration::from_secs(2), true);
        m.set_leader(false);
        m.reset_unused_volumes();
        let out = m.render();
        assert!(out.contains("unused_scan_failure_total 1"));
        assert!(out.contains("unused_scan_duration_seconds 2"));
        assert!(out.contains("volume_autoscaler_leader 0"));
        assert!(!out.contains("name=\"claim\""));
    }
}
