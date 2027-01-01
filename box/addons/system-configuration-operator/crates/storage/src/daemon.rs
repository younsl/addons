//! Wires the collaborators together and runs the storage controllers while
//! this replica leads.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

use crate::autoscaler::instance_volume::api::{AutoscalerApi, KubeAutoscalers, run_validator};
use crate::autoscaler::instance_volume::policy::Resolver;
use crate::autoscaler::instance_volume::resizer::{self, Options as ResizerOptions, Resizer};
use crate::autoscaler::persistent_volume_claim::api::KubeClaims;
use crate::autoscaler::persistent_volume_claim::cache::Caches;
use crate::autoscaler::persistent_volume_claim::reconciler::Context as ClaimContext;
use crate::awsx::Clients;
use crate::config::Config;
use crate::controller;
use crate::humanize::{go_duration, round_duration};
use crate::k8s::cordon::{CONDITION_TYPE, CordonApi, CordonNode, KubeCordon, annotation_key};
use crate::k8s::events::{Emitter, KubeEvents};
use crate::k8s::nodes::KubeNodes;
use crate::observability::Metrics;
use crate::promql;
use crate::pvscan::{self, Scanner};
use crate::recstore::Store;
use crate::sinks::{Sinks, build_sinks, run_preflight};
use crate::throughput::{self, Probe, Recommender};

/// The timeout of one claim utilization query.
const CLAIM_QUERY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// The storage controllers enabled on this process.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Controllers {
    pub instance_volume_autoscaler: bool,
    pub persistent_volume_claim_autoscaler: bool,
    pub unused_volume_scan: bool,
}

impl Controllers {
    #[must_use]
    pub const fn any(self) -> bool {
        self.instance_volume_autoscaler
            || self.persistent_volume_claim_autoscaler
            || self.unused_volume_scan
    }
}

/// The enabled storage controllers, built and ready to lead.
pub struct Storage {
    cfg: Arc<Config>,
    client: kube::Client,
    metrics: Arc<Metrics>,
    object_events: Emitter,
    instance: Option<InstanceLoops>,
    claim: Option<Arc<ClaimContext>>,
    scanner: Option<Arc<Scanner>>,
}

fn log_start(cfg: &Config, enabled: Controllers) -> Result<()> {
    info!(
        region = %cfg.region,
        reconcile_interval = %go_duration(cfg.reconcile_interval),
        claim_reconcile_interval = %go_duration(cfg.claim_reconcile_interval),
        dry_run = cfg.dry_run,
        instance_volume_autoscaler = enabled.instance_volume_autoscaler,
        persistent_volume_claim_autoscaler = enabled.persistent_volume_claim_autoscaler,
        unused_volume_scan = enabled.unused_volume_scan,
        "Starting the storage controllers"
    );
    for w in &cfg.warnings {
        warn!(warning = %w, "configuration value corrected, the controller starts anyway");
    }
    if enabled.persistent_volume_claim_autoscaler && cfg.metrics.url.is_empty() {
        anyhow::bail!(
            "metrics.url is required by the persistent-volume-claim-autoscaler controller"
        );
    }
    if enabled.instance_volume_autoscaler {
        log_piggyback_policy(cfg);
    }
    if enabled.unused_volume_scan {
        log_unused_volume_scan_policy(cfg);
    } else if cfg.orphan_pvc_cleanup.enabled {
        warn!(
            "orphanPvcCleanup.enabled is true but the unused-volume-scan controller is disabled by --controllers, so no orphan PVC will be deleted"
        );
    }
    Ok(())
}

impl Storage {
    /// Builds the collaborators and checks the backends they read. It runs on
    /// every replica, before leader election, so a missing grant or an
    /// unreachable backend shows at startup rather than at failover.
    pub async fn start(
        cfg: Config,
        enabled: Controllers,
        client: kube::Client,
        metrics: Arc<Metrics>,
        shutdown: &CancellationToken,
    ) -> Result<Self> {
        log_start(&cfg, enabled)?;
        let cfg = Arc::new(cfg);
        // One emitter serves every loop that writes Events about an object the
        // addon does not own: it can reach a Node, a cluster-scoped volume, and
        // a namespaced claim alike.
        let object_events = Emitter::new(Arc::new(KubeEvents::new(client.clone())));

        let instance = if enabled.instance_volume_autoscaler {
            Some(
                build_instance_volume_autoscaler(
                    &cfg,
                    &client,
                    metrics.clone(),
                    Some(object_events.clone()),
                    shutdown,
                )
                .await,
            )
        } else {
            None
        };
        let claim = if enabled.persistent_volume_claim_autoscaler {
            Some(
                build_persistent_volume_claim_autoscaler(
                    &cfg,
                    &client,
                    metrics.clone(),
                    Some(object_events.clone()),
                    shutdown,
                )
                .await,
            )
        } else {
            None
        };
        let scanner = enabled
            .unused_volume_scan
            .then(|| {
                build_scanner(
                    &cfg,
                    Some(&client),
                    metrics.clone(),
                    Some(object_events.clone()),
                )
            })
            .flatten()
            .map(Arc::new);
        Ok(Self {
            cfg,
            client,
            metrics,
            object_events,
            instance,
            claim,
            scanner,
        })
    }

    /// Runs every loop on its own interval until `term` fires. The caller
    /// holds the leader Lease, so only one replica writes to AWS or the
    /// cluster. A pass in progress is dropped the moment `term` fires, because
    /// a resize can outlast the Lease.
    pub async fn lead(&self, term: &CancellationToken) {
        self.metrics.set_leader(true);
        let mut tasks = tokio::task::JoinSet::new();
        if let Some(inst) = self.instance.clone() {
            spawn_instance_loops(
                &mut tasks,
                &self.cfg,
                &self.metrics,
                inst,
                self.client.clone(),
                term,
            );
        }
        if let Some(ctx) = self.claim.clone() {
            tasks.spawn(crate::autoscaler::persistent_volume_claim::reconciler::run(
                self.client.clone(),
                ctx,
                term.clone(),
            ));
        }
        if let Some(scn) = self.scanner.clone() {
            spawn_scanner(&mut tasks, &self.metrics, scn, term);
        }
        tokio::select! {
            () = term.cancelled() => {}
            () = async { while tasks.join_next().await.is_some() {} } => {}
        }
        tasks.shutdown().await;
        self.metrics.set_leader(false);
    }

    /// Flushes the Events, alerts, and annotations still in flight.
    pub async fn shutdown(self) {
        if let Some(inst) = &self.instance {
            if let Some(events) = inst.recommender.as_ref().and_then(|r| r.events()) {
                events.shutdown().await;
            }
            inst.sinks.shutdown().await;
        }
        self.object_events.shutdown().await;
    }
}

fn spawn_scanner(
    tasks: &mut tokio::task::JoinSet<()>,
    metrics: &Arc<Metrics>,
    scanner: Arc<Scanner>,
    term: &CancellationToken,
) {
    let (m, t) = (metrics.clone(), term.clone());
    tasks.spawn(async move {
        controller::run(
            pvscan::INTERVAL,
            t,
            || {
                let (m, scn) = (m.clone(), scanner.clone());
                async move {
                    // Counted before the pass, so it counts attempts, not outcomes.
                    m.observe_unused_scan();
                    let start = Instant::now();
                    let result = scn.reconcile().await;
                    m.observe_unused_scan_result(start.elapsed(), result.is_err());
                    result
                }
            },
            "unused_volume_scan",
        )
        .await;
    });
}

/// The collaborators of the `InstanceVolumeAutoscaler` controller.
#[derive(Clone)]
struct InstanceLoops {
    resizer: Arc<Resizer>,
    recommender: Option<Arc<Recommender>>,
    sinks: Arc<Sinks>,
}

async fn build_instance_volume_autoscaler(
    cfg: &Arc<Config>,
    client: &kube::Client,
    metrics: Arc<Metrics>,
    object_events: Option<Emitter>,
    shutdown: &CancellationToken,
) -> InstanceLoops {
    let mut clients = Clients::new(&cfg.region).await;
    clients.poll_interval = cfg.ssm_poll_interval;
    let clients = Arc::new(clients);
    let autoscalers: Arc<dyn AutoscalerApi> = Arc::new(KubeAutoscalers::new(client.clone()));
    log_autoscalers(autoscalers.as_ref(), cfg).await;
    let kube = Some(client.clone());
    let sinks = Arc::new(build_sinks(cfg, kube.as_ref(), shutdown).await);

    // The hand-off store exists whenever the recommender does: it is how the
    // resize loop learns which Kubernetes Node a volume belongs to (for Node
    // events) and what throughput it should have (for applyOnResize).
    // Whether a recommendation is ever applied stays gated by
    // throughputRecommendation.applyOnResize inside the resizer.
    let store = cfg
        .throughput_recommendation
        .enabled
        .then(|| Arc::new(Store::new()));

    let cordon = build_cordon(cfg, kube.as_ref());
    if let Some(api) = &cordon {
        log_cordon_detection(api.as_ref()).await;
    }
    let resizer = Arc::new(Resizer::new(
        cfg.clone(),
        clients.clone(),
        clients.clone(),
        metrics.clone(),
        ResizerOptions {
            autoscalers: Some(autoscalers),
            events: sinks.events.clone(),
            notifier: sinks.notifier.clone(),
            annotator: sinks.annotator.clone(),
            recs: store.clone(),
            node_events: object_events.clone(),
            autoscaler_events: object_events.clone(),
            cordon,
        },
    ));
    let recommender = build_recommender(
        cfg,
        kube.as_ref(),
        clients,
        metrics,
        store,
        object_events,
        shutdown,
    )
    .await
    .map(Arc::new);
    InstanceLoops {
        resizer,
        recommender,
        sinks,
    }
}

/// Spawns the spec validator, the resize loop, and the recommender.
fn spawn_instance_loops(
    tasks: &mut tokio::task::JoinSet<()>,
    cfg: &Arc<Config>,
    metrics: &Arc<Metrics>,
    inst: InstanceLoops,
    client: kube::Client,
    term: &CancellationToken,
) {
    tasks.spawn(run_validator(client, term.clone()));
    if let Some(rcm) = inst.recommender {
        let (m, t) = (metrics.clone(), term.clone());
        let interval = cfg.throughput_recommendation.interval;
        tasks.spawn(async move {
            controller::run(
                interval,
                t,
                || {
                    let (m, rcm) = (m.clone(), rcm.clone());
                    async move {
                        m.observe_recommender_reconcile();
                        rcm.reconcile().await
                    }
                },
                "throughput_recommender",
            )
            .await;
        });
    }
    let (m, t, rsz, interval) = (
        metrics.clone(),
        term.clone(),
        inst.resizer,
        cfg.reconcile_interval,
    );
    tasks.spawn(async move {
        controller::run(
            interval,
            t,
            || {
                let (m, rsz) = (m.clone(), rsz.clone());
                async move {
                    m.observe_reconcile();
                    rsz.reconcile().await
                }
            },
            "resizer",
        )
        .await;
    });
}

/// Builds the `PersistentVolumeClaimAutoscaler` controller context and checks
/// the metrics backend once. A failed check is not fatal: every reconcile
/// queries again and reports `FailedGetResourceMetric` meanwhile.
async fn build_persistent_volume_claim_autoscaler(
    cfg: &Config,
    client: &kube::Client,
    metrics: Arc<Metrics>,
    events: Option<Emitter>,
    shutdown: &CancellationToken,
) -> Arc<ClaimContext> {
    let prom = metrics_client(cfg, CLAIM_QUERY_TIMEOUT);
    info!(
        metrics_url = %cfg.metrics.url,
        tenant_id = %cfg.metrics.tenant_id,
        label_selector = ?cfg.metrics.label_selector,
        bearer_token_set = !cfg.metrics.bearer_token.is_empty(),
        interval = %go_duration(cfg.claim_reconcile_interval),
        dry_run = cfg.dry_run,
        "PersistentVolumeClaimAutoscaler controller enabled"
    );
    run_preflight(
        "prometheus",
        || prom.preflight(),
        shutdown,
        std::time::Duration::from_secs(2),
    )
    .await;
    Arc::new(ClaimContext {
        api: Arc::new(KubeClaims::new(
            client.clone(),
            Caches::start(client, shutdown),
        )),
        usage: Arc::new(prom),
        label_selector: cfg.metrics.label_selector.clone(),
        dry_run: cfg.dry_run,
        interval: cfg.claim_reconcile_interval,
        metrics,
        events,
    })
}

/// Logs, from the resize loop's perspective, whether volume modifications
/// will carry throughput recommendations. Silent when the recommender is
/// disabled: there is nothing to apply and its own startup line already says
/// so.
fn log_piggyback_policy(cfg: &Config) {
    let tr = &cfg.throughput_recommendation;
    if !tr.enabled {
        return;
    }
    if !tr.apply_on_resize {
        info!(
            "Resizer will not apply throughput recommendations; they stay advisory annotations (throughputRecommendation.applyOnResize is disabled)"
        );
        return;
    }
    info!(
        max_recommendation_age = %go_duration(resizer::recommendation_max_age(tr.interval)),
        recommender_interval = %go_duration(tr.interval),
        "Resizer will piggyback fresh throughput increase recommendations onto volume size modifications, spending the same EBS modification slot"
    );
}

/// Logs the scanner's effective settings at INFO. It exists precisely because
/// the scanner has no configuration surface: an operator reading the mounted
/// config file finds nothing about it at all.
fn log_unused_volume_scan_policy(cfg: &Config) {
    info!(
        enabled = true,
        configurable = false,
        interval = %go_duration(pvscan::INTERVAL),
        min_unused_age = %go_duration(pvscan::MIN_UNUSED_AGE),
        namespace_scope = "all",
        reads = ?["persistentvolumeclaims", "persistentvolumes", "pods", "statefulsets"],
        writes = ?["annotations", "events"],
        annotation_prefix = crate::annotations::PREFIX,
        event_reasons = ?["UnusedVolumeDetected", "UnusedVolumeCleared"],
        dry_run = cfg.dry_run,
        "Unused volume scan is enabled and will identify PersistentVolumeClaims and PersistentVolumes that no workload is using, publishing each verdict as object annotations, Kubernetes Events, and Prometheus metrics. It never deletes a volume"
    );
}

/// Logs at INFO whether orphan PVC cleanup will run, with every effective
/// setting. It is called once the scanner exists, so an enabled line means
/// cleanup will actually run on the leader.
fn log_orphan_pvc_cleanup_policy(cfg: &Config, events: bool) {
    let c = &cfg.orphan_pvc_cleanup;
    if !c.enabled {
        info!(
            enabled = false,
            "Orphan PVC cleanup is disabled: unused claims are reported, never deleted, and any deletion scheduled earlier is canceled"
        );
        return;
    }
    let include = if c.include_namespaces.is_empty() {
        "all".to_string()
    } else {
        c.include_namespaces.join(",")
    };
    info!(
        enabled = true,
        scan_interval = %go_duration(pvscan::INTERVAL),
        min_unused_age = %go_duration(c.min_unused_age),
        reasons = %c.reasons.join(","),
        include_namespaces = %include,
        exclude_namespaces = %c.exclude_namespaces.join(","),
        max_deletions_per_pass = c.max_deletions_per_pass,
        protect_annotation = %format!("{}=disabled", crate::annotations::key(pvscan::annotations::KEY_ORPHAN_PVC_CLEANUP)),
        deadline_annotation = %crate::annotations::key(pvscan::annotations::KEY_ORPHAN_PVC_DELETE_AFTER),
        workload_guards = "deployments,replicasets,daemonsets,statefulsets,jobs,cronjobs",
        deletes = "persistentvolumeclaims",
        never_deletes = "persistentvolumes,ebs-volumes",
        events,
        state_configmap = %format!("{}/{}", cfg.pod_namespace, c.state_config_map),
        alerts = orphan_pvc_alerts_on(cfg),
        alert_before = %go_duration(c.alert_before),
        alert_enabled = c.alert_enabled,
        alertmanager_enabled = cfg.alertmanager_enabled,
        final_snapshot = c.final_snapshot.enabled,
        final_snapshot_namespace = %c.final_snapshot.namespace,
        final_snapshot_ttl = %go_duration(c.final_snapshot.ttl),
        final_snapshot_move_data = c.final_snapshot.snapshot_move_data,
        dry_run = cfg.dry_run,
        "Orphan PVC cleanup is enabled: PersistentVolumeClaims are scheduled alertBefore ahead and deleted once unused for minUnusedAge. PersistentVolumes and EBS volumes follow their own reclaim policy"
    );
}

/// Whether orphan PVC cleanup sends Alertmanager alerts: cleanup and its
/// `alertEnabled` on, behind the controller-wide `alertmanager.enabled`.
const fn orphan_pvc_alerts_on(cfg: &Config) -> bool {
    let c = &cfg.orphan_pvc_cleanup;
    c.enabled && c.alert_enabled && cfg.alertmanager_enabled
}

fn orphan_pvc_alerts(
    cfg: &Config,
) -> Option<Arc<dyn crate::autoscaler::instance_volume::resizer::AlertNotifier>> {
    orphan_pvc_alerts_on(cfg).then(|| {
        Arc::new(crate::alertmanager::Client::new(
            &cfg.alertmanager_url,
            cfg.alertmanager_timeout,
            cfg.alertmanager_labels.clone(),
            &cfg.alertmanager_dashboard_url,
        )) as Arc<dyn crate::autoscaler::instance_volume::resizer::AlertNotifier>
    })
}

/// The Velero backup every bound claim needs before its deletion, or `None`
/// while final snapshots or cleanup itself are disabled.
fn final_snapshot_settings(cfg: &Config) -> Option<pvscan::FinalSnapshotSettings> {
    let c = &cfg.orphan_pvc_cleanup;
    let s = &c.final_snapshot;
    (c.enabled && s.enabled).then(|| pvscan::FinalSnapshotSettings {
        namespace: s.namespace.clone(),
        ttl: s.ttl,
        storage_location: s.storage_location.clone(),
        volume_snapshot_locations: s.volume_snapshot_locations.clone(),
        snapshot_move_data: s.snapshot_move_data,
    })
}

/// The scanner's orphan PVC cleanup policy, or `None` while it is disabled.
fn orphan_pvc_cleanup_policy(cfg: &Config) -> Option<pvscan::OrphanPvcCleanupPolicy> {
    let c = &cfg.orphan_pvc_cleanup;
    c.enabled.then(|| pvscan::OrphanPvcCleanupPolicy {
        min_unused_age: c.min_unused_age,
        reasons: c.reasons.clone(),
        include_namespaces: c.include_namespaces.clone(),
        exclude_namespaces: c.exclude_namespaces.clone(),
        max_deletions_per_pass: c.max_deletions_per_pass,
        alert_before: c.alert_before,
    })
}

/// Lists the autoscalers once at startup and logs what the resize loop will
/// act on. Like the cordon check it runs on every replica before leader
/// election, so a missing CRD or RBAC grant shows at startup. A failure is not
/// fatal: every pass lists again.
async fn log_autoscalers(api: &dyn AutoscalerApi, cfg: &Config) {
    match api.list().await {
        Ok(ivas) => {
            let r = Resolver::new(&ivas);
            let alert_muted: Vec<String> = r
                .autoscalers
                .iter()
                .filter(|c| !c.effective.alert_enabled)
                .map(|c| c.effective.policy.clone())
                .collect();
            let targets: Vec<String> = r
                .autoscalers
                .iter()
                .map(|c| format!("{}={}", c.effective.policy, c.target))
                .collect();
            info!(count = ivas.len(), valid = r.autoscalers.len(), invalid = r.invalid.len(), targets = ?targets,
                alertmanager_enabled = cfg.alertmanager_enabled, alert_muted = ?alert_muted,
                "InstanceVolumeAutoscalers loaded; instances no autoscaler targets are left alone");
        }
        Err(err) => {
            error!(error = %err, "failed to list InstanceVolumeAutoscalers; check that the CRD is installed and the ClusterRole grants list");
        }
    }
}

/// Constructs the protective cordon client. It is always on for every
/// targeted instance that is a Node, so `None` only means there is no
/// cluster to cordon in.
fn build_cordon(cfg: &Config, kube: Option<&kube::Client>) -> Option<Arc<dyn CordonApi>> {
    let Some(client) = kube else {
        error!(
            enabled = false,
            reason = "no in-cluster Kubernetes access",
            "Protective cordon disabled: EKS nodes are resized but cannot be cordoned"
        );
        return None;
    };
    info!(enabled = true, annotation = %annotation_key(), condition = CONDITION_TYPE, dry_run = cfg.dry_run,
        "Protective cordon enabled: a Node whose root filesystem usage is at or above its policy threshold is cordoned, and uncordoned once usage falls back under it. Only cordons the addon applied are ever lifted");
    Some(Arc::new(KubeCordon::new(client.clone())))
}

/// What the startup Node list found.
#[derive(Debug, Default, PartialEq, Eq)]
struct Detection {
    /// EC2-backed Nodes, the ones an instance can map to.
    nodes: usize,
    /// Nodes holding the addon's cordon mark, sorted.
    held: Vec<String>,
    /// Nodes cordoned by someone else, which the addon leaves alone.
    cordoned_by_others: usize,
    /// Nodes whose `ProtectiveCordon` condition is missing or disagrees with
    /// the mark, written on the first pass that measures them.
    condition_out_of_sync: usize,
}

impl Detection {
    fn of<'a>(nodes: impl IntoIterator<Item = &'a CordonNode>) -> Self {
        let mut d = Self::default();
        for n in nodes {
            d.nodes += 1;
            if n.protective {
                d.held.push(n.name.clone());
            } else if n.unschedulable {
                d.cordoned_by_others += 1;
            }
            if n.condition != Some(n.protective) {
                d.condition_out_of_sync += 1;
            }
        }
        d.held.sort();
        d
    }
}

/// Lists the cluster's Nodes once at startup and logs what the protective
/// cordon starts watching. Like the metrics check it runs on every replica
/// before leader election, so a missing `nodes` grant shows at startup
/// rather than at failover. A failure is not fatal: every pass lists again.
async fn log_cordon_detection(api: &dyn CordonApi) {
    match api.list().await {
        Ok(nodes) => {
            let d = Detection::of(nodes.values());
            info!(nodes_detected = d.nodes, held_by_addon = d.held.len(), held_nodes = ?d.held,
                cordoned_by_others = d.cordoned_by_others, condition_out_of_sync = d.condition_out_of_sync,
                "Protective cordon monitoring started");
        }
        Err(err) => error!(error = %err,
            "Protective cordon monitoring started, but the initial Node detection failed; it is retried every pass"),
    }
}

/// Constructs the recommender, or `None` when it is disabled or cannot run.
/// A `None` is not an error: the recommender is auxiliary, so a process
/// without in-cluster access still runs the resize loop.
async fn build_recommender(
    cfg: &Config,
    kube: Option<&kube::Client>,
    ec2: Arc<Clients>,
    rec: Arc<Metrics>,
    sink: Option<Arc<Store>>,
    node_events: Option<Emitter>,
    shutdown: &CancellationToken,
) -> Option<Recommender> {
    let tr = &cfg.throughput_recommendation;
    if !tr.enabled {
        info!("EBS throughput recommendation disabled");
        return None;
    }
    let Some(client) = kube else {
        error!("EBS throughput recommendation disabled: no in-cluster Kubernetes access");
        return None;
    };
    let prom = metrics_client(cfg, throughput::QUERY_TIMEOUT);
    info!(
        metrics_url = %cfg.metrics.url,
        tenant_id = %cfg.metrics.tenant_id,
        label_selector = ?cfg.metrics.label_selector,
        bearer_token_set = !cfg.metrics.bearer_token.is_empty(),
        interval = %go_duration(tr.interval),
        lookback_window = %tr.lookback_window,
        metric_node_name_label = %tr.metric_node_name_label,
        annotation_prefix = throughput::ANNOTATION_PREFIX,
        apply_on_resize = tr.apply_on_resize,
        dry_run = cfg.dry_run,
        "EBS throughput recommendation enabled"
    );
    // The preflight both verifies connectivity and pins the API path prefix,
    // which is what makes the same prometheusUrl work against Prometheus and
    // Mimir.
    run_preflight(
        "prometheus",
        || prom.preflight(),
        shutdown,
        std::time::Duration::from_secs(2),
    )
    .await;

    let recommender = Recommender::new(
        recommender_config(cfg),
        Arc::new(KubeNodes::new(client.clone())),
        Arc::new(prom),
        ec2,
        rec,
        node_events,
        sink,
    );
    // The probe logs the query it actually ran, which is the one an operator
    // pastes into Grafana. It cannot be logged before this point: the query
    // is scoped to this cluster's node names.
    log_probe(&recommender, &tr.metric_node_name_label).await;
    Some(recommender)
}

/// The client for the shared metrics backend, cluster-local Prometheus or
/// central Mimir alike.
fn metrics_client(cfg: &Config, timeout: std::time::Duration) -> promql::Client {
    promql::Client::new(
        &cfg.metrics.url,
        &cfg.metrics.tenant_id,
        timeout,
        query_headers(&cfg.metrics.bearer_token),
    )
}

/// The static headers for every query. The only one is the bearer token for
/// a gateway fronting the metrics backend, which arrives from a Secret
/// through `PROMETHEUS_BEARER_TOKEN` rather than the config file.
fn query_headers(bearer_token: &str) -> BTreeMap<String, String> {
    if bearer_token.is_empty() {
        BTreeMap::new()
    } else {
        BTreeMap::from([(
            "Authorization".to_string(),
            format!("Bearer {bearer_token}"),
        )])
    }
}

/// Runs the one-time metrics check and logs what came back. It never blocks
/// startup: a backend that is briefly unavailable is no reason to keep the
/// recommender from retrying on its own interval. It runs on every replica,
/// before leader election, deliberately: a standby that cannot read the
/// metrics backend is a problem worth seeing at startup rather than at
/// failover.
async fn log_probe(r: &Recommender, metric_node_name_label: &str) {
    let result = tokio::time::timeout(throughput::QUERY_TIMEOUT, r.probe()).await;
    let (probe, err) = match result {
        Ok(Ok(p)) => (p, None),
        Ok(Err((p, err))) => (p, Some(err)),
        Err(_) => (Probe::default(), Some("timed out".to_string())),
    };
    let latency = go_duration(round_duration(
        probe.latency,
        std::time::Duration::from_millis(1),
    ));
    if let Some(err) = err {
        error!(error = %err, latency = %latency, query = %probe.query,
            "EBS throughput recommendation metrics check failed; the recommender will retry on its interval");
        return;
    }
    let busiest_peak = (probe.max_peak_mibps * 10.0).round() / 10.0;
    if probe.nodes == 0 && probe.series > 0 {
        // Series came back but none carried the node label, which is the one
        // misconfiguration every connectivity check passes.
        error!(nodes = probe.nodes, series = probe.series, latency = %latency, metric_node_name_label,
            hint = "set throughputRecommendation.metricNodeNameLabel to the label carrying the Kubernetes node name (kube-prometheus-stack relabels it to \"node\"; a plain node exporter scrape leaves only \"instance\")",
            "EBS throughput recommendation metrics check returned no usable series: the configured node label is missing from every result");
    } else if probe.nodes == 0 {
        warn!(nodes = probe.nodes, series = probe.series, latency = %latency, backend_series = probe.backend_series,
            hint = "check that node exporter is scraped into this backend and that deviceRegex matches this cluster's block devices",
            "EBS throughput recommendation metrics check returned no data");
    } else {
        info!(nodes = probe.nodes, series = probe.series, latency = %latency, busiest_node = %probe.max_node, busiest_node_peak_mibps = busiest_peak,
            "EBS throughput recommendation metrics check succeeded");
    }
}

/// Maps the config file block onto the recommender's own configuration. The
/// recommender inherits the global dry run: it never mutates AWS, but
/// annotating Nodes is still a cluster write.
fn recommender_config(cfg: &Config) -> throughput::Config {
    let tr = &cfg.throughput_recommendation;
    throughput::Config {
        metric_node_name_label: tr.metric_node_name_label.clone(),
        lookback: tr.lookback_window.clone(),
        lookback_duration: tr.lookback_duration,
        dry_run: cfg.dry_run,
        label_selector: cfg.metrics.label_selector.clone(),
    }
}

/// Constructs the scanner, or `None` when it cannot run. The scanner has no
/// enable switch: identification never mutates a claim or a volume, its cost
/// is four list calls an hour, and an addon that already runs inside the
/// cluster is the natural place for the report. Deleting claims is the
/// separate, opt-in `orphanPvcCleanup`.
fn build_scanner(
    cfg: &Config,
    kube: Option<&kube::Client>,
    rec: Arc<Metrics>,
    events: Option<Emitter>,
) -> Option<Scanner> {
    let Some(client) = kube else {
        error!(
            "Unused volume scan will not run: no in-cluster Kubernetes access. The resize loop is unaffected"
        );
        if cfg.orphan_pvc_cleanup.enabled {
            error!("Orphan PVC cleanup will not run: it needs the unused volume scan");
        }
        return None;
    };
    info!(
        events = events.is_some(),
        dry_run = cfg.dry_run,
        "Unused volume scan loop ready"
    );
    log_orphan_pvc_cleanup_policy(cfg, events.is_some());
    let mut kube = pvscan::KubeClient::new(client.clone());
    let mut policy = orphan_pvc_cleanup_policy(cfg);
    if policy.is_some() {
        if cfg.pod_namespace.is_empty() {
            error!(
                "Orphan PVC cleanup will not run: POD_NAMESPACE is unset, so there is no namespace for its state ConfigMap"
            );
            policy = None;
        } else {
            kube = kube
                .with_orphan_state(&cfg.pod_namespace, &cfg.orphan_pvc_cleanup.state_config_map);
        }
    }
    Some(
        Scanner::new(cfg.dry_run, Arc::new(kube), rec, events)
            .with_orphan_pvc_cleanup(policy)
            .with_final_snapshot(final_snapshot_settings(cfg))
            .with_orphan_pvc_alerts(orphan_pvc_alerts(cfg)),
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::autoscaler::instance_volume::policy::tests::{by_id, iva};

    fn cfg() -> Config {
        Config {
            region: "r".into(),
            alertmanager_enabled: true,
            alertmanager_notify_on: "success".into(),
            ..Config::default()
        }
    }

    struct Listed(
        Result<Vec<crate::autoscaler::instance_volume::crd::InstanceVolumeAutoscaler>, String>,
    );

    #[async_trait::async_trait]
    impl AutoscalerApi for Listed {
        async fn list(
            &self,
        ) -> Result<Vec<crate::autoscaler::instance_volume::crd::InstanceVolumeAutoscaler>, String>
        {
            self.0.clone()
        }
        async fn patch_status(
            &self,
            _: &str,
            _: &crate::autoscaler::instance_volume::crd::InstanceVolumeAutoscalerStatus,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn claims_need_a_metrics_backend() {
        let claims = Controllers {
            persistent_volume_claim_autoscaler: true,
            ..Controllers::default()
        };
        assert!(claims.any() && !Controllers::default().any());
        let err = log_start(&cfg(), claims).unwrap_err();
        assert!(err.to_string().contains("metrics.url is required"), "{err}");
        let mut c = cfg();
        c.metrics.url = "http://prometheus".into();
        c.warnings = vec!["corrected".into()];
        c.orphan_pvc_cleanup.enabled = true;
        log_start(&c, claims).unwrap();
    }

    fn client(uri: &str) -> kube::Client {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        kube::Client::try_from(kube::Config::new(uri.parse().unwrap())).unwrap()
    }

    #[tokio::test]
    async fn lead_drops_a_pass_in_progress_when_the_term_ends() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::any())
            .respond_with(wiremock::ResponseTemplate::new(200).set_delay(Duration::from_hours(1)))
            .mount(&server)
            .await;
        let metrics = Arc::new(Metrics::default());
        let scan = Controllers {
            unused_volume_scan: true,
            ..Controllers::default()
        };
        let term = CancellationToken::new();
        let storage = Storage::start(cfg(), scan, client(&server.uri()), metrics.clone(), &term)
            .await
            .unwrap();
        assert!(storage.instance.is_none() && storage.claim.is_none());
        let stop = async {
            while server.received_requests().await.unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(metrics.render().contains("volume_autoscaler_leader 1"));
            term.cancel();
        };
        tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(storage.lead(&term), stop);
        })
        .await
        .expect("the hanging scan is dropped");
        assert!(metrics.render().contains("volume_autoscaler_leader 0"));
        storage.shutdown().await;
    }

    #[tokio::test]
    async fn startup_logging() {
        let mut c = cfg();
        let mut muted = iva("muted", by_id("i-12345678"));
        muted.spec.alert_enabled = false;
        log_autoscalers(&Listed(Ok(vec![muted, iva("bad", by_id("x"))])), &c).await;
        log_autoscalers(&Listed(Err("forbidden".into())), &c).await;
        log_piggyback_policy(&c);
        c.throughput_recommendation.enabled = true;
        c.throughput_recommendation.apply_on_resize = false;
        log_piggyback_policy(&c);
        c.throughput_recommendation.apply_on_resize = true;
        c.throughput_recommendation.interval = Duration::from_mins(30);
        log_piggyback_policy(&c);
        log_unused_volume_scan_policy(&c);
        log_orphan_pvc_cleanup_policy(&c, false);
        c.orphan_pvc_cleanup.enabled = true;
        c.orphan_pvc_cleanup.reasons = vec!["no_consumer_pod".into()];
        c.orphan_pvc_cleanup.max_deletions_per_pass = 5;
        log_orphan_pvc_cleanup_policy(&c, true);
        c.orphan_pvc_cleanup.include_namespaces = vec!["legacy".into()];
        log_orphan_pvc_cleanup_policy(&c, true);
        let p = orphan_pvc_cleanup_policy(&c).unwrap();
        assert_eq!(p.reasons, vec!["no_consumer_pod"]);
        assert_eq!(p.max_deletions_per_pass, 5);
        c.orphan_pvc_cleanup.alert_enabled = true;
        c.alertmanager_url = "http://am:9093".into();
        assert!(
            orphan_pvc_alerts(&c).is_some(),
            "cfg() enables alertmanager"
        );
        c.orphan_pvc_cleanup.alert_enabled = false;
        assert!(orphan_pvc_alerts(&c).is_none());
        assert!(final_snapshot_settings(&c).is_none(), "off by default");
        c.orphan_pvc_cleanup.final_snapshot.enabled = true;
        c.orphan_pvc_cleanup.final_snapshot.namespace = "velero".into();
        assert_eq!(final_snapshot_settings(&c).unwrap().namespace, "velero");
        c.orphan_pvc_cleanup.enabled = false;
        assert!(orphan_pvc_cleanup_policy(&c).is_none());
        assert!(final_snapshot_settings(&c).is_none(), "needs cleanup");
    }

    #[test]
    fn recommender_config_and_headers() {
        let mut c = cfg();
        c.dry_run = true;
        c.throughput_recommendation.metric_node_name_label = "instance".into();
        c.throughput_recommendation.lookback_window = "12h".into();
        c.throughput_recommendation.lookback_duration = Duration::from_hours(12);
        let rc = recommender_config(&c);
        assert_eq!(rc.metric_node_name_label, "instance");
        assert_eq!(rc.lookback, "12h");
        assert_eq!(rc.lookback_duration, Duration::from_hours(12));
        assert!(rc.dry_run);
        assert!(query_headers("").is_empty());
        assert_eq!(query_headers("tok")["Authorization"], "Bearer tok");
    }

    #[tokio::test]
    async fn builders_without_a_cluster() {
        let c = cfg();
        let metrics = Arc::new(Metrics::default());
        assert!(build_scanner(&c, None, metrics.clone(), None).is_none());
        let mut enabled = cfg();
        enabled.orphan_pvc_cleanup.enabled = true;
        assert!(build_scanner(&enabled, None, metrics.clone(), None).is_none());
        assert!(build_cordon(&c, None).is_none(), "no cluster");
        let clients = Arc::new(Clients::from_parts(
            Box::new(crate::awsx::fake::FakeEc2::default()),
            Box::new(crate::awsx::fake::FakeSsm::default()),
        ));
        assert!(
            build_recommender(
                &c,
                None,
                clients.clone(),
                metrics.clone(),
                None,
                None,
                &CancellationToken::new()
            )
            .await
            .is_none(),
            "disabled"
        );
        let mut c = cfg();
        c.throughput_recommendation.enabled = true;
        assert!(
            build_recommender(
                &c,
                None,
                clients,
                metrics,
                None,
                None,
                &CancellationToken::new()
            )
            .await
            .is_none(),
            "no cluster"
        );
    }

    #[test]
    fn cordon_detection_summary() {
        let node = |name: &str, unschedulable: bool, protective: bool, condition: Option<bool>| {
            CordonNode {
                name: name.into(),
                uid: String::new(),
                unschedulable,
                protective,
                condition,
            }
        };
        let nodes = [
            node("b", true, true, Some(true)),
            node("a", true, true, None),
            node("c", true, false, None),
            node("d", false, false, Some(true)),
            node("e", false, false, None),
        ];
        assert_eq!(
            Detection::of(&nodes),
            Detection {
                nodes: 5,
                held: vec!["a".into(), "b".into()],
                cordoned_by_others: 1,
                condition_out_of_sync: 4,
            }
        );
        assert_eq!(Detection::of(&[]), Detection::default());
    }

    #[tokio::test]
    async fn log_cordon_detection_outcomes() {
        use crate::autoscaler::instance_volume::resizer::tests::FakeCordon;
        log_cordon_detection(&FakeCordon::default()).await;
        log_cordon_detection(&FakeCordon {
            list_error: Some("forbidden".into()),
            ..FakeCordon::default()
        })
        .await;
    }

    #[tokio::test]
    async fn log_probe_outcomes() {
        use crate::throughput::tests_support::{probe_recommender, sample};
        // Every branch of the startup log is exercised against a fake backend.
        let (r, _) = probe_recommender(
            vec![("quantile_over_time", Ok(vec![sample("a", 10.0)]))],
            true,
        );
        log_probe(&r, "node").await;
        let (r, _) = probe_recommender(
            vec![(
                "quantile_over_time",
                Ok(vec![crate::promql::Sample {
                    labels: BTreeMap::new(),
                    value: 1.0,
                }]),
            )],
            true,
        );
        log_probe(&r, "node").await;
        let (r, _) = probe_recommender(vec![], true);
        log_probe(&r, "node").await;
        let (r, _) = probe_recommender(vec![("quantile_over_time", Err("timeout".into()))], true);
        log_probe(&r, "node").await;
    }
}
