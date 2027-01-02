use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use k8s_openapi::api::apps::v1::DaemonSet;
use k8s_openapi::api::core::v1::{
    Affinity, ConfigMap, NodeAffinity, NodeSelector, NodeSelectorRequirement, NodeSelectorTerm,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use kube::api::{Api, ApiResource, DeleteParams, DynamicObject, Patch, PatchParams, TypeMeta};
use kube::runtime::{WatchStreamExt as _, reflector, watcher};
use kube::{Client, ResourceExt as _};
use serde::Deserialize;
use system_configuration_common::stall::Pulse;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use super::{KARPENTER_LABEL, NODE_GROUP_LABEL, PASS_LIMIT};
use crate::metrics::agent_sync::{AgentSyncs, DAEMON_SET, POD_MONITOR, SyncResult};
use system_configuration_common::crd::{NodeConfiguration, Target};
use system_configuration_common::partial::Partial;

pub const TEMPLATE_KEY: &str = "daemonset.yaml";
pub const MONITOR_KEY: &str = "podmonitor.yaml";
const MONITOR_API_VERSION: &str = "monitoring.coreos.com/v1";
const FIELD_MANAGER: &str = "system-configuration-operator";
pub const RESYNC: Duration = Duration::from_secs(60);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Kubernetes API request failed, {0}")]
    Kube(#[from] kube::Error),
    #[error("ConfigMap {0} has no {TEMPLATE_KEY} key")]
    MissingTemplate(String),
    #[error("agent template is not a DaemonSet, {0}")]
    Parse(#[from] serde_yaml::Error),
    #[error("agent template has no {0}")]
    Incomplete(&'static str),
    #[error("ConfigMap key {MONITOR_KEY} is not a PodMonitor, {0}")]
    Monitor(serde_yaml::Error),
    #[error("the PodMonitor API of the Prometheus Operator is not installed")]
    MonitorApiMissing,
}

impl Error {
    const fn result(&self) -> SyncResult {
        match self {
            Self::Kube(kube::Error::Api(status)) if matches!(status.code, 400 | 422) => {
                SyncResult::Rejected
            }
            Self::Kube(_) | Self::MonitorApiMissing => SyncResult::Error,
            Self::MissingTemplate(_) | Self::Parse(_) | Self::Incomplete(_) | Self::Monitor(_) => {
                SyncResult::Rejected
            }
        }
    }
}

fn result_of<T>(synced: &Result<T, Error>) -> SyncResult {
    synced
        .as_ref()
        .map_or_else(Error::result, |_| SyncResult::Success)
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Targets {
    #[serde(default)]
    target: Target,
}

/// A `NodeConfiguration` without its rules.
type Targeting = Partial<NodeConfiguration, Targets>;

#[derive(Clone, Debug)]
pub struct Source {
    pub namespace: String,
    pub config_map: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Created,
    Updated,
    Unchanged,
    Removed,
    Absent,
}

impl Outcome {
    const fn present(self) -> bool {
        matches!(self, Self::Created | Self::Updated | Self::Unchanged)
    }

    /// The status is left out, so the rollout of the pods is never a change.
    fn of_apply(before: Option<&ObjectMeta>, after: &ObjectMeta) -> Self {
        match before {
            None => Self::Created,
            Some(before)
                if before.generation != after.generation
                    || before.labels != after.labels
                    || before.annotations != after.annotations
                    || before.owner_references != after.owner_references =>
            {
                Self::Updated
            }
            Some(_) => Self::Unchanged,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Targets,
    Resync,
}

impl Trigger {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Targets => "targets",
            Self::Resync => "resync",
        }
    }
}

fn report(kind: &str, source: &Source, name: &str, outcome: Outcome, trigger: Trigger) {
    let namespace = source.namespace.as_str();
    let trigger_name = trigger.as_str();
    match (outcome, trigger) {
        (Outcome::Created, Trigger::Targets) => {
            info!(
                kind,
                namespace,
                name,
                trigger = trigger_name,
                "Created the agent {kind}"
            );
        }
        (Outcome::Created, Trigger::Resync) => info!(
            kind,
            namespace,
            name,
            trigger = trigger_name,
            "Created the agent {kind}, it was missing"
        ),
        (Outcome::Updated, Trigger::Targets) => info!(
            kind,
            namespace,
            name,
            trigger = trigger_name,
            "Updated the agent {kind}"
        ),
        (Outcome::Updated, Trigger::Resync) => info!(
            kind,
            namespace,
            name,
            trigger = trigger_name,
            "Repaired the agent {kind}, it differed from the template"
        ),
        (Outcome::Removed, _) => {
            info!(
                kind,
                namespace,
                name,
                trigger = trigger_name,
                "Deleted the agent {kind}"
            );
        }
        (Outcome::Unchanged | Outcome::Absent, _) => debug!(
            kind,
            namespace,
            name,
            trigger = trigger_name,
            ?outcome,
            "Agent {kind} needs no change"
        ),
    }
}

fn requirement(key: &str, operator: &str, values: Option<Vec<String>>) -> NodeSelectorRequirement {
    NodeSelectorRequirement {
        key: key.to_string(),
        operator: operator.to_string(),
        values,
    }
}

fn term(target: &Target) -> NodeSelectorTerm {
    let mut expressions = vec![requirement(KARPENTER_LABEL, "DoesNotExist", None)];
    if target.node_groups.is_empty() {
        expressions.push(requirement(NODE_GROUP_LABEL, "Exists", None));
    } else {
        let groups: BTreeSet<_> = target.node_groups.iter().cloned().collect();
        expressions.push(requirement(
            NODE_GROUP_LABEL,
            "In",
            Some(groups.into_iter().collect()),
        ));
    }
    expressions.extend(
        target
            .node_selector
            .iter()
            .map(|(key, value)| requirement(key, "In", Some(vec![value.clone()]))),
    );
    NodeSelectorTerm {
        match_expressions: Some(expressions),
        match_fields: None,
    }
}

/// Stable order, so an unchanged set of targets never changes the pod template.
pub fn terms<'a>(targets: impl IntoIterator<Item = &'a Target>) -> Vec<NodeSelectorTerm> {
    let mut unique: Vec<(String, NodeSelectorTerm)> = targets
        .into_iter()
        .map(term)
        .map(|term| (serde_json::to_string(&term).unwrap_or_default(), term))
        .collect();
    unique.sort_by(|a, b| a.0.cmp(&b.0));
    unique.dedup_by(|a, b| a.0 == b.0);
    unique.into_iter().map(|(_, term)| term).collect()
}

// Removing the chart removes the template, and what it owns goes with it.
fn owner(source: &Source, config_map: &ConfigMap) -> Option<Vec<OwnerReference>> {
    config_map.metadata.uid.clone().map(|uid| {
        vec![OwnerReference {
            api_version: "v1".to_string(),
            kind: "ConfigMap".to_string(),
            name: source.config_map.clone(),
            uid,
            controller: None,
            block_owner_deletion: None,
        }]
    })
}

fn monitor(
    source: &Source,
    config_map: &ConfigMap,
    name: &str,
) -> Result<Option<DynamicObject>, Error> {
    let Some(yaml) = config_map
        .data
        .as_ref()
        .and_then(|data| data.get(MONITOR_KEY))
    else {
        return Ok(None);
    };
    let mut monitor: DynamicObject = serde_yaml::from_str(yaml).map_err(Error::Monitor)?;
    monitor.types = Some(TypeMeta {
        api_version: MONITOR_API_VERSION.to_string(),
        kind: POD_MONITOR.to_string(),
    });
    monitor.metadata.name = Some(name.to_string());
    monitor.metadata.namespace = Some(source.namespace.clone());
    monitor.metadata.owner_references = owner(source, config_map);
    Ok(Some(monitor))
}

async fn sync_monitor(
    client: &Client,
    source: &Source,
    config_map: &ConfigMap,
    name: &str,
    agents: Outcome,
) -> Result<Outcome, Error> {
    let resource = ApiResource {
        group: "monitoring.coreos.com".to_string(),
        version: "v1".to_string(),
        api_version: MONITOR_API_VERSION.to_string(),
        kind: POD_MONITOR.to_string(),
        plural: "podmonitors".to_string(),
    };
    let api = Api::<DynamicObject>::namespaced_with(client.clone(), &source.namespace, &resource);
    let wanted = monitor(source, config_map, name)?.filter(|_| agents.present());
    let Some(monitor) = wanted else {
        return match api.delete(name, &DeleteParams::default()).await {
            Ok(_) => Ok(Outcome::Removed),
            Err(kube::Error::Api(status)) if matches!(status.code, 403 | 404) => {
                Ok(Outcome::Absent)
            }
            Err(e) => Err(e.into()),
        };
    };
    let before = live(&api, name).await?;
    match api
        .patch(
            name,
            &PatchParams::apply(FIELD_MANAGER).force(),
            &Patch::Apply(&monitor),
        )
        .await
    {
        Ok(after) => Ok(Outcome::of_apply(
            before.as_ref().map(|monitor| &monitor.metadata),
            &after.metadata,
        )),
        Err(kube::Error::Api(status)) if status.code == 404 => Err(Error::MonitorApiMissing),
        Err(e) => Err(e.into()),
    }
}

async fn live<K>(api: &Api<K>, name: &str) -> Result<Option<K>, kube::Error>
where
    K: Clone + std::fmt::Debug + serde::de::DeserializeOwned,
{
    match api.get(name).await {
        Ok(object) => Ok(Some(object)),
        Err(kube::Error::Api(status)) if status.code == 404 => Ok(None),
        Err(e) => Err(e),
    }
}

fn template(source: &Source, config_map: &ConfigMap) -> Result<DaemonSet, Error> {
    let yaml = config_map
        .data
        .as_ref()
        .and_then(|data| data.get(TEMPLATE_KEY))
        .ok_or_else(|| Error::MissingTemplate(source.config_map.clone()))?;
    let mut daemon_set: DaemonSet = serde_yaml::from_str(yaml)?;
    if daemon_set.metadata.name.is_none() {
        return Err(Error::Incomplete("metadata.name"));
    }
    daemon_set.metadata.namespace = Some(source.namespace.clone());
    daemon_set.metadata.owner_references = owner(source, config_map);
    Ok(daemon_set)
}

fn render(mut daemon_set: DaemonSet, terms: Vec<NodeSelectorTerm>) -> Result<DaemonSet, Error> {
    let pod = daemon_set
        .spec
        .as_mut()
        .and_then(|spec| spec.template.spec.as_mut())
        .ok_or(Error::Incomplete("spec.template.spec"))?;
    pod.affinity
        .get_or_insert_with(Affinity::default)
        .node_affinity
        .get_or_insert_with(NodeAffinity::default)
        .required_during_scheduling_ignored_during_execution = Some(NodeSelector {
        node_selector_terms: terms,
    });
    Ok(daemon_set)
}

pub async fn sync(
    client: &Client,
    source: &Source,
    terms: Vec<NodeSelectorTerm>,
    trigger: Trigger,
    syncs: &AgentSyncs,
) -> Result<Outcome, Error> {
    let synced = sync_agents(client, source, terms, trigger).await;
    syncs.record(DAEMON_SET, result_of(&synced));
    let (config_map, name, agents) = synced?;
    let monitored = sync_monitor(client, source, &config_map, &name, agents).await;
    syncs.record(POD_MONITOR, result_of(&monitored));
    match monitored {
        Ok(outcome) => report(POD_MONITOR, source, &name, outcome, trigger),
        Err(e) => warn!(
            kind = POD_MONITOR,
            namespace = source.namespace,
            name,
            "Agent PodMonitor sync failed, {e}"
        ),
    }
    Ok(agents)
}

async fn sync_agents(
    client: &Client,
    source: &Source,
    terms: Vec<NodeSelectorTerm>,
    trigger: Trigger,
) -> Result<(ConfigMap, String, Outcome), Error> {
    let config_map = Api::<ConfigMap>::namespaced(client.clone(), &source.namespace)
        .get(&source.config_map)
        .await?;
    let daemon_set = template(source, &config_map)?;
    let name = daemon_set.name_any();
    let agents = sync_daemon_set(client, source, daemon_set, terms).await?;
    report(DAEMON_SET, source, &name, agents, trigger);
    Ok((config_map, name, agents))
}

async fn sync_daemon_set(
    client: &Client,
    source: &Source,
    daemon_set: DaemonSet,
    terms: Vec<NodeSelectorTerm>,
) -> Result<Outcome, Error> {
    let name = daemon_set.name_any();
    let api = Api::<DaemonSet>::namespaced(client.clone(), &source.namespace);

    if terms.is_empty() {
        return match api.delete(&name, &DeleteParams::default()).await {
            Ok(_) => Ok(Outcome::Removed),
            Err(kube::Error::Api(status)) if status.code == 404 => Ok(Outcome::Absent),
            Err(e) => Err(e.into()),
        };
    }
    let daemon_set = render(daemon_set, terms)?;
    let before = live(&api, &name).await?;
    let after = api
        .patch(
            &name,
            &PatchParams::apply(FIELD_MANAGER).force(),
            &Patch::Apply(&daemon_set),
        )
        .await?;
    Ok(Outcome::of_apply(
        before.as_ref().map(|daemon_set| &daemon_set.metadata),
        &after.metadata,
    ))
}

fn targets(configurations: &[Arc<Targeting>]) -> Vec<NodeSelectorTerm> {
    terms(configurations.iter().map(|c| &c.spec.target))
}

pub async fn run(
    client: Client,
    source: Source,
    passes: Pulse,
    syncs: AgentSyncs,
    shutdown: CancellationToken,
) {
    let (reader, writer) = reflector::store::<Targeting>();
    let api = Api::<Targeting>::all(client.clone());
    let mut events = reflector(writer, watcher(api, watcher::Config::default()))
        .default_backoff()
        .boxed();
    let mut resync = tokio::time::interval(RESYNC);
    let mut listed = false;
    let mut applied: Option<Vec<NodeSelectorTerm>> = None;

    loop {
        let force = tokio::select! {
            () = shutdown.cancelled() => break,
            _ = resync.tick() => true,
            event = events.next() => match event {
                Some(Ok(watcher::Event::Init | watcher::Event::InitApply(_))) => continue,
                Some(Ok(_)) => {
                    listed = true;
                    false
                }
                Some(Err(e)) => {
                    warn!("NodeConfiguration watch failed, {e}");
                    continue;
                }
                None => break,
            },
        };
        // An empty store before the first list would remove a live DaemonSet.
        if !listed {
            continue;
        }
        let _pass = passes.start(PASS_LIMIT);
        let desired = targets(&reader.state());
        if !force && applied.as_ref() == Some(&desired) {
            continue;
        }
        let trigger = if applied.as_ref() == Some(&desired) {
            Trigger::Resync
        } else {
            Trigger::Targets
        };
        match sync(&client, &source, desired.clone(), trigger, &syncs).await {
            Ok(outcome) => {
                debug!(targets = desired.len(), ?outcome, "Agent DaemonSet synced");
                applied = Some(desired);
            }
            Err(e) => {
                warn!(
                    kind = DAEMON_SET,
                    namespace = source.namespace,
                    config_map = source.config_map,
                    targets = desired.len(),
                    trigger = trigger.as_str(),
                    "Agent DaemonSet sync failed, {e}"
                );
                applied = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{body_partial_json, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TEMPLATE: &str = r"
apiVersion: apps/v1
kind: DaemonSet
metadata:
  name: nco-agent
spec:
  selector:
    matchLabels:
      app: agent
  template:
    metadata:
      labels:
        app: agent
    spec:
      affinity:
        podAntiAffinity: {}
      containers:
        - name: agent
          image: example.com/agent:1
          resizePolicy:
            - resourceName: cpu
              restartPolicy: NotRequired
            - resourceName: memory
              restartPolicy: RestartContainer
";

    fn source() -> Source {
        Source {
            namespace: "kube-system".into(),
            config_map: "nco-agent-template".into(),
        }
    }

    fn client(server: &MockServer) -> Client {
        system_configuration_common::tls::install();
        Client::try_from(kube::Config::new(server.uri().parse().unwrap())).unwrap()
    }

    fn target(groups: &[&str], selector: &[(&str, &str)]) -> Target {
        Target {
            node_groups: groups.iter().map(ToString::to_string).collect(),
            node_selector: selector
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            exclude_nodes: Vec::new(),
        }
    }

    async fn config_map(server: &MockServer, data: serde_json::Value) {
        Mock::given(method("GET"))
            .and(path(
                "/api/v1/namespaces/kube-system/configmaps/nco-agent-template",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "apiVersion": "v1",
                "kind": "ConfigMap",
                "metadata": {"name": "nco-agent-template", "uid": "uid-1"},
                "data": data,
            })))
            .mount(server)
            .await;
    }

    #[test]
    fn a_term_mirrors_the_node_selector_of_its_target() {
        let all = term(&Target::default());
        assert_eq!(
            serde_json::to_value(&all).unwrap(),
            json!({"matchExpressions": [
                {"key": "karpenter.sh/nodepool", "operator": "DoesNotExist"},
                {"key": "eks.amazonaws.com/nodegroup", "operator": "Exists"},
            ]})
        );
        let narrow = term(&target(&["b", "a", "b"], &[("tier", "db")]));
        assert_eq!(
            serde_json::to_value(&narrow).unwrap(),
            json!({"matchExpressions": [
                {"key": "karpenter.sh/nodepool", "operator": "DoesNotExist"},
                {"key": "eks.amazonaws.com/nodegroup", "operator": "In", "values": ["a", "b"]},
                {"key": "tier", "operator": "In", "values": ["db"]},
            ]})
        );
    }

    #[test]
    fn terms_are_unique_and_ordered() {
        let a = target(&["a"], &[]);
        let b = target(&["b"], &[]);
        let forward = terms([&a, &b, &a]);
        assert_eq!(forward.len(), 2);
        assert_eq!(forward, terms([&b, &a]));
        assert_eq!(terms(std::iter::empty()), Vec::new());
    }

    #[tokio::test]
    async fn the_daemon_set_is_applied_with_the_target_affinity() {
        let server = MockServer::start().await;
        config_map(&server, json!({TEMPLATE_KEY: TEMPLATE})).await;
        Mock::given(method("PATCH"))
            .and(path(
                "/apis/apps/v1/namespaces/kube-system/daemonsets/nco-agent",
            ))
            .and(query_param("fieldManager", FIELD_MANAGER))
            .and(query_param("force", "true"))
            .and(body_partial_json(json!({
                "metadata": {
                    "namespace": "kube-system",
                    "ownerReferences": [{"kind": "ConfigMap", "name": "nco-agent-template", "uid": "uid-1"}],
                },
                "spec": {"template": {"spec": {
                    "containers": [{"resizePolicy": [
                        {"resourceName": "cpu", "restartPolicy": "NotRequired"},
                        {"resourceName": "memory", "restartPolicy": "RestartContainer"},
                    ]}],
                    "affinity": {
                    "podAntiAffinity": {},
                    "nodeAffinity": {"requiredDuringSchedulingIgnoredDuringExecution": {
                        "nodeSelectorTerms": [{"matchExpressions": [
                            {"key": "karpenter.sh/nodepool", "operator": "DoesNotExist"},
                            {"key": "eks.amazonaws.com/nodegroup", "operator": "In", "values": ["a"]},
                        ]}],
                    }},
                }}}},
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "apiVersion": "apps/v1",
                "kind": "DaemonSet",
                "metadata": {"name": "nco-agent"},
            })))
            .expect(1)
            .mount(&server)
            .await;

        let outcome = sync(
            &client(&server),
            &source(),
            terms([&target(&["a"], &[])]),
            Trigger::Targets,
            &AgentSyncs::default(),
        )
        .await
        .unwrap();
        assert_eq!(outcome, Outcome::Created);
    }

    #[tokio::test]
    async fn the_daemon_set_is_removed_when_no_target_is_left() {
        let server = MockServer::start().await;
        config_map(&server, json!({TEMPLATE_KEY: TEMPLATE})).await;
        Mock::given(method("DELETE"))
            .and(path(
                "/apis/apps/v1/namespaces/kube-system/daemonsets/nco-agent",
            ))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({
                "kind": "Status",
                "apiVersion": "v1",
                "status": "Failure",
                "reason": "NotFound",
                "code": 404,
            })))
            .expect(1)
            .mount(&server)
            .await;

        let outcome = sync(
            &client(&server),
            &source(),
            Vec::new(),
            Trigger::Targets,
            &AgentSyncs::default(),
        )
        .await
        .unwrap();
        assert_eq!(outcome, Outcome::Absent);
    }

    fn meta(generation: i64, labels: &[(&str, &str)]) -> ObjectMeta {
        ObjectMeta {
            generation: Some(generation),
            labels: Some(
                labels
                    .iter()
                    .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                    .collect(),
            ),
            ..ObjectMeta::default()
        }
    }

    #[test]
    fn an_apply_is_judged_by_the_metadata_around_it() {
        let live = meta(1, &[("app", "agent")]);
        assert_eq!(Outcome::of_apply(None, &live), Outcome::Created);
        assert_eq!(Outcome::of_apply(Some(&live), &live), Outcome::Unchanged);
        let respecced = meta(2, &[("app", "agent")]);
        assert_eq!(Outcome::of_apply(Some(&live), &respecced), Outcome::Updated);
        let relabeled = meta(1, &[("app", "other")]);
        assert_eq!(Outcome::of_apply(Some(&relabeled), &live), Outcome::Updated);
        assert!(Outcome::Unchanged.present());
        assert!(!Outcome::Absent.present());
    }

    #[tokio::test]
    async fn a_resync_repairs_an_edited_daemon_set() {
        let server = MockServer::start().await;
        config_map(&server, json!({TEMPLATE_KEY: TEMPLATE})).await;
        for (verb, generation) in [("GET", 1), ("PATCH", 2)] {
            Mock::given(method(verb))
                .and(path(
                    "/apis/apps/v1/namespaces/kube-system/daemonsets/nco-agent",
                ))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "apiVersion": "apps/v1",
                    "kind": "DaemonSet",
                    "metadata": {"name": "nco-agent", "generation": generation},
                })))
                .expect(1)
                .mount(&server)
                .await;
        }

        let outcome = sync(
            &client(&server),
            &source(),
            terms([&Target::default()]),
            Trigger::Resync,
            &AgentSyncs::default(),
        )
        .await
        .unwrap();
        assert_eq!(outcome, Outcome::Updated);
    }

    const MONITOR: &str = r"
apiVersion: monitoring.coreos.com/v1
kind: PodMonitor
metadata:
  name: from-the-chart
spec:
  selector:
    matchLabels:
      app: agent
  podMetricsEndpoints:
    - port: http
      path: /metrics
";
    const MONITOR_PATH: &str =
        "/apis/monitoring.coreos.com/v1/namespaces/kube-system/podmonitors/nco-agent";

    async fn daemon_set_api(server: &MockServer) {
        let body = json!({"apiVersion": "apps/v1", "kind": "DaemonSet", "metadata": {"name": "nco-agent"}});
        for verb in ["PATCH", "DELETE"] {
            Mock::given(method(verb))
                .and(path(
                    "/apis/apps/v1/namespaces/kube-system/daemonsets/nco-agent",
                ))
                .respond_with(ResponseTemplate::new(200).set_body_json(&body))
                .mount(server)
                .await;
        }
    }

    fn status(code: u16) -> ResponseTemplate {
        ResponseTemplate::new(code).set_body_json(json!({
            "kind": "Status",
            "apiVersion": "v1",
            "status": "Failure",
            "code": code,
        }))
    }

    #[tokio::test]
    async fn the_pod_monitor_follows_the_agents() {
        let server = MockServer::start().await;
        config_map(
            &server,
            json!({TEMPLATE_KEY: TEMPLATE, MONITOR_KEY: MONITOR}),
        )
        .await;
        daemon_set_api(&server).await;
        Mock::given(method("PATCH"))
            .and(path(MONITOR_PATH))
            .and(query_param("fieldManager", FIELD_MANAGER))
            .and(body_partial_json(json!({
                "apiVersion": "monitoring.coreos.com/v1",
                "kind": "PodMonitor",
                "metadata": {
                    "name": "nco-agent",
                    "namespace": "kube-system",
                    "ownerReferences": [{"kind": "ConfigMap", "name": "nco-agent-template", "uid": "uid-1"}],
                },
                "spec": {"podMetricsEndpoints": [{"port": "http", "path": "/metrics"}]},
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "apiVersion": "monitoring.coreos.com/v1",
                "kind": "PodMonitor",
                "metadata": {"name": "nco-agent"},
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path(MONITOR_PATH))
            .respond_with(status(200))
            .expect(1)
            .mount(&server)
            .await;

        let client = client(&server);
        let applied = sync(
            &client,
            &source(),
            terms([&Target::default()]),
            Trigger::Targets,
            &AgentSyncs::default(),
        )
        .await;
        assert_eq!(applied.unwrap(), Outcome::Created);
        let removed = sync(
            &client,
            &source(),
            Vec::new(),
            Trigger::Targets,
            &AgentSyncs::default(),
        )
        .await;
        assert_eq!(removed.unwrap(), Outcome::Removed);
    }

    #[tokio::test]
    async fn the_pod_monitor_is_removed_when_the_chart_ships_none() {
        let server = MockServer::start().await;
        config_map(&server, json!({TEMPLATE_KEY: TEMPLATE})).await;
        daemon_set_api(&server).await;
        Mock::given(method("DELETE"))
            .and(path(MONITOR_PATH))
            .respond_with(status(403))
            .expect(1)
            .mount(&server)
            .await;

        let outcome = sync(
            &client(&server),
            &source(),
            terms([&Target::default()]),
            Trigger::Targets,
            &AgentSyncs::default(),
        )
        .await;
        assert_eq!(outcome.unwrap(), Outcome::Created);
    }

    #[tokio::test]
    async fn a_pod_monitor_that_cannot_be_applied_leaves_the_agents_alone() {
        let server = MockServer::start().await;
        config_map(
            &server,
            json!({TEMPLATE_KEY: TEMPLATE, MONITOR_KEY: MONITOR}),
        )
        .await;
        daemon_set_api(&server).await;
        let client = client(&server);
        let config_map = Api::<ConfigMap>::namespaced(client.clone(), "kube-system")
            .get("nco-agent-template")
            .await
            .unwrap();

        let missing = sync_monitor(
            &client,
            &source(),
            &config_map,
            "nco-agent",
            Outcome::Created,
        )
        .await
        .unwrap_err();
        assert!(matches!(missing, Error::MonitorApiMissing));
        let syncs = AgentSyncs::default();
        let outcome = sync(
            &client,
            &source(),
            terms([&Target::default()]),
            Trigger::Targets,
            &syncs,
        )
        .await;
        assert_eq!(outcome.unwrap(), Outcome::Created);
        assert_eq!(syncs.count(DAEMON_SET, SyncResult::Success), 1);
        assert_eq!(syncs.count(POD_MONITOR, SyncResult::Error), 1);
        assert_eq!(syncs.count(POD_MONITOR, SyncResult::Success), 0);

        let mut broken = config_map.clone();
        broken
            .data
            .as_mut()
            .unwrap()
            .insert(MONITOR_KEY.to_string(), "- not\n- an object\n".to_string());
        let err = monitor(&source(), &broken, "nco-agent").unwrap_err();
        assert!(matches!(err, Error::Monitor(_)));
    }

    #[tokio::test]
    async fn a_broken_template_is_reported() {
        let server = MockServer::start().await;
        config_map(&server, json!({"other": "x"})).await;
        let syncs = AgentSyncs::default();
        let err = sync(
            &client(&server),
            &source(),
            Vec::new(),
            Trigger::Targets,
            &syncs,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, Error::MissingTemplate(_)));
        assert_eq!(syncs.count(DAEMON_SET, SyncResult::Rejected), 1);
        for result in [SyncResult::Success, SyncResult::Error, SyncResult::Rejected] {
            assert_eq!(syncs.count(POD_MONITOR, result), 0);
        }

        let nameless = MockServer::start().await;
        config_map(
            &nameless,
            json!({TEMPLATE_KEY: "apiVersion: apps/v1\nkind: DaemonSet\nmetadata: {}\n"}),
        )
        .await;
        let err = sync(
            &client(&nameless),
            &source(),
            Vec::new(),
            Trigger::Targets,
            &AgentSyncs::default(),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, Error::Incomplete("metadata.name")));

        let specless = MockServer::start().await;
        config_map(
            &specless,
            json!({TEMPLATE_KEY: "apiVersion: apps/v1\nkind: DaemonSet\nmetadata:\n  name: a\n"}),
        )
        .await;
        let err = sync(
            &client(&specless),
            &source(),
            terms([&Target::default()]),
            Trigger::Targets,
            &AgentSyncs::default(),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, Error::Incomplete("spec.template.spec")));
    }

    #[tokio::test]
    async fn an_invalid_object_is_told_apart_from_a_failed_request() {
        for (code, expected) in [
            (400, SyncResult::Rejected),
            (422, SyncResult::Rejected),
            (403, SyncResult::Error),
            (500, SyncResult::Error),
        ] {
            let server = MockServer::start().await;
            config_map(&server, json!({TEMPLATE_KEY: TEMPLATE})).await;
            Mock::given(method("PATCH"))
                .respond_with(status(code))
                .mount(&server)
                .await;
            let syncs = AgentSyncs::default();
            sync(
                &client(&server),
                &source(),
                terms([&Target::default()]),
                Trigger::Targets,
                &syncs,
            )
            .await
            .unwrap_err();
            assert_eq!(syncs.count(DAEMON_SET, expected), 1, "HTTP {code}");
        }
    }
}
