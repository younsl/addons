use std::collections::{BTreeMap, HashSet};
use std::fmt::Debug;

use async_trait::async_trait;
use k8s_openapi::api::apps::v1::{
    DaemonSet, Deployment, ReplicaSet, StatefulSet as K8sStatefulSet, StatefulSetOrdinals,
};
use k8s_openapi::api::batch::v1::{CronJob, Job};
use k8s_openapi::api::core::v1::{
    ConfigMap, PersistentVolume, PersistentVolumeClaim, PersistentVolumeClaimSpec,
    PersistentVolumeClaimStatus, PersistentVolumeClaimVolumeSource, PersistentVolumeSpec,
    PersistentVolumeStatus, Pod,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use kube::api::{
    ApiResource, DeleteParams, DynamicObject, ListParams, Patch, PatchParams, PostParams,
    Preconditions,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use system_configuration_common::partial::{self, Partial};

use super::final_snapshot::{BACKUP_API_VERSION, BACKUP_KIND, BACKUP_PLURAL};
use super::types::{Inventory, Pv, Pvc, StatefulSet};
use super::{KubeApi, OrphanPvcRecord, OrphanPvcState};
use crate::k8s::annotation_patch;
use crate::k8s::nodes::PAGE_SIZE;

type ListedPvc =
    Partial<PersistentVolumeClaim, Option<PersistentVolumeClaimSpec>, PersistentVolumeClaimStatus>;
type ListedPv = Partial<PersistentVolume, Option<PersistentVolumeSpec>, PersistentVolumeStatus>;
type ListedPod = Partial<Pod, Option<Volumes>, Phase>;
type ListedStatefulSet = Partial<K8sStatefulSet, Option<Slots>>;
type ListedCronJob = Partial<CronJob, Option<CronJobs>>;
type Workload<K> = Partial<K, Option<Templated>>;

#[derive(Clone, Debug, Deserialize)]
struct Volumes {
    volumes: Option<Vec<PodVolume>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PodVolume {
    persistent_volume_claim: Option<PersistentVolumeClaimVolumeSource>,
}

#[derive(Clone, Debug, Deserialize)]
struct Phase {
    phase: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct Templated {
    template: Option<PodTemplate>,
}

#[derive(Clone, Debug, Deserialize)]
struct PodTemplate {
    spec: Option<Volumes>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CronJobs {
    job_template: Option<JobTemplate>,
}

#[derive(Clone, Debug, Deserialize)]
struct JobTemplate {
    spec: Option<Templated>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Slots {
    replicas: Option<i32>,
    ordinals: Option<StatefulSetOrdinals>,
    volume_claim_templates: Option<Vec<ClaimTemplate>>,
}

#[derive(Clone, Debug, Deserialize)]
struct ClaimTemplate {
    metadata: Option<TemplateName>,
}

#[derive(Clone, Debug, Deserialize)]
struct TemplateName {
    name: Option<String>,
}

const EBS_CSI_DRIVER: &str = "ebs.csi.aws.com";

/// Small, because a Pod is the widest object read and the memory limit is tight.
const POD_PAGE_SIZE: u32 = 100;

const STATE_FIELD_MANAGER: &str = "volume-autoscaler";

pub struct KubeClient {
    client: kube::Client,
    /// In the namespace of the controller, so a user who can patch a claim cannot edit it.
    orphan_state: Option<(String, String)>,
}

impl KubeClient {
    #[must_use]
    pub const fn new(client: kube::Client) -> Self {
        Self {
            client,
            orphan_state: None,
        }
    }

    #[must_use]
    pub fn with_orphan_state(mut self, namespace: &str, name: &str) -> Self {
        self.orphan_state = Some((namespace.to_string(), name.to_string()));
        self
    }

    fn orphan_state_api(&self) -> Result<(kube::Api<ConfigMap>, &str), String> {
        let (ns, name) = self
            .orphan_state
            .as_ref()
            .ok_or("no orphan PVC cleanup state ConfigMap configured")?;
        Ok((
            kube::Api::namespaced(self.client.clone(), ns),
            name.as_str(),
        ))
    }

    fn backup_api(&self, namespace: &str) -> kube::Api<DynamicObject> {
        let (group, version) = BACKUP_API_VERSION.split_once('/').unwrap_or_default();
        let resource = ApiResource {
            group: group.into(),
            version: version.into(),
            api_version: BACKUP_API_VERSION.into(),
            kind: BACKUP_KIND.into(),
            plural: BACKUP_PLURAL.into(),
        };
        kube::Api::namespaced_with(self.client.clone(), namespace, &resource)
    }

    /// Never holds the full list, which would exceed the memory limit of the container.
    async fn for_each<K, S, T>(
        &self,
        what: &str,
        page_size: u32,
        mut reduce: impl FnMut(&Partial<K, S, T>),
    ) -> Result<(), String>
    where
        K: kube::Resource<DynamicType = ()> + Clone + Debug,
        S: DeserializeOwned + Default + Clone + Debug,
        T: DeserializeOwned + Clone + Debug,
    {
        let api = kube::Api::all(self.client.clone());
        let params = ListParams::default().limit(page_size);
        partial::for_each(&api, params, |item| reduce(&item))
            .await
            .map_err(|e| format!("list {what}: {e}"))
    }

    async fn template_references<K>(
        &self,
        what: &str,
        out: &mut HashSet<String>,
    ) -> Result<(), String>
    where
        K: kube::Resource<DynamicType = ()> + Clone + Debug,
    {
        self.for_each(what, POD_PAGE_SIZE, |w: &Workload<K>| {
            let template = w.spec.as_ref().and_then(|s| s.template.as_ref());
            template_claims(w.metadata.namespace.as_deref(), template, out);
        })
        .await
    }
}

#[async_trait]
impl KubeApi for KubeClient {
    async fn inventory(&self) -> Result<Inventory, String> {
        let mut inv = Inventory::default();
        self.for_each("persistentvolumeclaims", PAGE_SIZE, |p| {
            inv.pvcs.push(from_pvc(p));
        })
        .await?;
        self.for_each("persistentvolumes", PAGE_SIZE, |p| {
            inv.pvs.push(from_pv(p));
        })
        .await?;
        self.for_each("pods", POD_PAGE_SIZE, |p| {
            claims_in_use(p, &mut inv.claims_in_use);
        })
        .await?;
        self.for_each("statefulsets", PAGE_SIZE, |s| {
            inv.stateful_sets.push(from_stateful_set(s));
        })
        .await?;
        Ok(inv)
    }

    async fn annotate_pvc(
        &self,
        namespace: &str,
        name: &str,
        set: &BTreeMap<String, String>,
        remove: &[String],
    ) -> Result<(), String> {
        let Some(patch) = annotation_patch(set, remove) else {
            return Ok(());
        };
        kube::Api::<PersistentVolumeClaim>::namespaced(self.client.clone(), namespace)
            .patch(name, &PatchParams::default(), &Patch::Merge(patch))
            .await
            .map(|_| ())
            .map_err(|e| format!("patch persistentvolumeclaim {namespace}/{name} annotations: {e}"))
    }

    async fn annotate_pv(
        &self,
        name: &str,
        set: &BTreeMap<String, String>,
        remove: &[String],
    ) -> Result<(), String> {
        let Some(patch) = annotation_patch(set, remove) else {
            return Ok(());
        };
        kube::Api::<PersistentVolume>::all(self.client.clone())
            .patch(name, &PatchParams::default(), &Patch::Merge(patch))
            .await
            .map(|_| ())
            .map_err(|e| format!("patch persistentvolume {name} annotations: {e}"))
    }

    /// One failed list fails the call, so a partial answer never reads as not referenced.
    async fn workload_claim_references(&self) -> Result<HashSet<String>, String> {
        let mut out = HashSet::new();
        self.template_references::<Deployment>("deployments", &mut out)
            .await?;
        self.template_references::<ReplicaSet>("replicasets", &mut out)
            .await?;
        self.template_references::<DaemonSet>("daemonsets", &mut out)
            .await?;
        self.template_references::<K8sStatefulSet>("statefulsets", &mut out)
            .await?;
        self.template_references::<Job>("jobs", &mut out).await?;
        self.for_each("cronjobs", POD_PAGE_SIZE, |j: &ListedCronJob| {
            let template = j
                .spec
                .as_ref()
                .and_then(|s| s.job_template.as_ref())
                .and_then(|t| t.spec.as_ref())
                .and_then(|s| s.template.as_ref());
            template_claims(j.metadata.namespace.as_deref(), template, &mut out);
        })
        .await?;
        Ok(out)
    }

    async fn claim_mounted(&self, namespace: &str, name: &str) -> Result<bool, String> {
        let mut in_use = HashSet::new();
        let pods: kube::Api<ListedPod> = kube::Api::namespaced(self.client.clone(), namespace);
        let params = ListParams::default().limit(POD_PAGE_SIZE);
        partial::for_each(&pods, params, |p| claims_in_use(&p, &mut in_use))
            .await
            .map_err(|e| format!("list pods: {e}"))?;
        Ok(in_use.contains(&format!("{namespace}/{name}")))
    }

    /// The UID precondition refuses a claim recreated under the same name since the scan.
    async fn delete_pvc(&self, namespace: &str, name: &str, uid: &str) -> Result<(), String> {
        let params = DeleteParams {
            preconditions: Some(Preconditions {
                uid: Some(uid.to_string()),
                resource_version: None,
            }),
            ..DeleteParams::default()
        };
        kube::Api::<PersistentVolumeClaim>::namespaced(self.client.clone(), namespace)
            .delete(name, &params)
            .await
            .map(|_| ())
            .map_err(|e| format!("delete persistentvolumeclaim {namespace}/{name}: {e}"))
    }

    async fn label_pvc(
        &self,
        namespace: &str,
        name: &str,
        label: &str,
        value: &str,
    ) -> Result<(), String> {
        let patch = serde_json::json!({"metadata": {"labels": {label: value}}});
        kube::Api::<PersistentVolumeClaim>::namespaced(self.client.clone(), namespace)
            .patch(name, &PatchParams::default(), &Patch::Merge(patch))
            .await
            .map(|_| ())
            .map_err(|e| format!("patch persistentvolumeclaim {namespace}/{name} labels: {e}"))
    }

    async fn backup_api_available(&self) -> Result<bool, String> {
        match self
            .client
            .list_api_group_resources(BACKUP_API_VERSION)
            .await
        {
            Ok(list) => Ok(list.resources.iter().any(|r| r.name == BACKUP_PLURAL)),
            Err(kube::Error::Api(status)) if status.code == 404 => Ok(false),
            Err(e) => Err(format!("discover {BACKUP_API_VERSION}: {e}")),
        }
    }

    async fn get_backup(
        &self,
        namespace: &str,
        name: &str,
    ) -> Result<Option<serde_json::Value>, String> {
        let found = self
            .backup_api(namespace)
            .get_opt(name)
            .await
            .map_err(|e| format!("get backup {namespace}/{name}: {e}"))?;
        found
            .map(|b| serde_json::to_value(b).map_err(|e| format!("encode backup: {e}")))
            .transpose()
    }

    async fn create_backup(
        &self,
        namespace: &str,
        backup: &serde_json::Value,
    ) -> Result<(), String> {
        let object: DynamicObject =
            serde_json::from_value(backup.clone()).map_err(|e| format!("build backup: {e}"))?;
        self.backup_api(namespace)
            .create(&PostParams::default(), &object)
            .await
            .map(|_| ())
            .map_err(|e| format!("create backup in {namespace}: {e}"))
    }

    async fn load_orphan_state(&self) -> Result<OrphanPvcState, String> {
        let (api, name) = self.orphan_state_api()?;
        let cm = api
            .get_opt(name)
            .await
            .map_err(|e| format!("get configmap {name}: {e}"))?;
        Ok(cm.map_or_default(|c| decode_state(&c)))
    }

    async fn save_orphan_state(&self, state: &OrphanPvcState) -> Result<(), String> {
        let (api, name) = self.orphan_state_api()?;
        let data: BTreeMap<String, String> = state
            .iter()
            .map(|(uid, r)| (uid.clone(), r.encode()))
            .collect();
        let body = serde_json::json!({
            "apiVersion": "v1",
            "kind": "ConfigMap",
            "metadata": {"name": name},
            "data": data,
        });
        api.patch(
            name,
            &PatchParams::apply(STATE_FIELD_MANAGER).force(),
            &Patch::Apply(body),
        )
        .await
        .map(|_| ())
        .map_err(|e| format!("apply configmap {name}: {e}"))
    }
}

pub(crate) fn decode_state(cm: &ConfigMap) -> OrphanPvcState {
    cm.data
        .iter()
        .flatten()
        .filter_map(|(uid, raw)| OrphanPvcRecord::decode(raw).map(|r| (uid.clone(), r)))
        .collect()
}

fn claims<'a>(
    namespace: Option<&'a str>,
    spec: Option<&'a Volumes>,
) -> impl Iterator<Item = String> + 'a {
    let ns = namespace.unwrap_or_default();
    spec.and_then(|s| s.volumes.as_deref())
        .unwrap_or_default()
        .iter()
        .filter_map(|v| v.persistent_volume_claim.as_ref())
        .map(move |c| format!("{ns}/{}", c.claim_name))
}

fn template_claims(
    namespace: Option<&str>,
    template: Option<&PodTemplate>,
    out: &mut HashSet<String>,
) {
    out.extend(claims(namespace, template.and_then(|t| t.spec.as_ref())));
}

fn from_pvc(p: &ListedPvc) -> Pvc {
    let spec = p.spec.as_ref();
    Pvc {
        namespace: p.metadata.namespace.clone().unwrap_or_default(),
        name: p.metadata.name.clone().unwrap_or_default(),
        uid: p.metadata.uid.clone().unwrap_or_default(),
        phase: p
            .status
            .as_ref()
            .and_then(|s| s.phase.clone())
            .unwrap_or_default(),
        volume_name: spec.and_then(|s| s.volume_name.clone()).unwrap_or_default(),
        storage_class: spec
            .and_then(|s| s.storage_class_name.clone())
            .unwrap_or_default(),
        capacity_bytes: claim_capacity_bytes(p),
        annotations: p.metadata.annotations.clone().unwrap_or_default(),
        owned: p
            .metadata
            .owner_references
            .as_ref()
            .is_some_and(|o| !o.is_empty()),
    }
}

fn from_pv(p: &ListedPv) -> Pv {
    let spec = p.spec.as_ref();
    let claim = spec.and_then(|s| s.claim_ref.as_ref());
    Pv {
        name: p.metadata.name.clone().unwrap_or_default(),
        uid: p.metadata.uid.clone().unwrap_or_default(),
        phase: p
            .status
            .as_ref()
            .and_then(|s| s.phase.clone())
            .unwrap_or_default(),
        storage_class: spec
            .and_then(|s| s.storage_class_name.clone())
            .unwrap_or_default(),
        capacity_bytes: spec
            .and_then(|s| s.capacity.as_ref())
            .map_or(0, quantity_bytes),
        reclaim_policy: spec
            .and_then(|s| s.persistent_volume_reclaim_policy.clone())
            .unwrap_or_default(),
        claim_namespace: claim.and_then(|c| c.namespace.clone()).unwrap_or_default(),
        claim_name: claim.and_then(|c| c.name.clone()).unwrap_or_default(),
        claim_uid: claim.and_then(|c| c.uid.clone()).unwrap_or_default(),
        volume_id: ebs_volume_id(p),
        annotations: p.metadata.annotations.clone().unwrap_or_default(),
    }
}

fn claims_in_use(p: &ListedPod, out: &mut HashSet<String>) {
    let phase = p.status.as_ref().and_then(|s| s.phase.as_deref());
    if !matches!(phase, Some("Succeeded" | "Failed")) {
        out.extend(claims(p.metadata.namespace.as_deref(), p.spec.as_ref()));
    }
}

fn from_stateful_set(s: &ListedStatefulSet) -> StatefulSet {
    let spec = s.spec.as_ref();
    StatefulSet {
        namespace: s.metadata.namespace.clone().unwrap_or_default(),
        name: s.metadata.name.clone().unwrap_or_default(),
        replicas: spec.and_then(|s| s.replicas).unwrap_or(1),
        ordinal_start: spec
            .and_then(|s| s.ordinals.as_ref())
            .and_then(|o| o.start)
            .unwrap_or(0),
        claim_templates: spec
            .and_then(|s| s.volume_claim_templates.as_ref())
            .map_or_default(|ts| {
                ts.iter()
                    .filter_map(|t| t.metadata.as_ref()?.name.clone())
                    .collect()
            }),
    }
}

fn ebs_volume_id(pv: &ListedPv) -> String {
    let Some(spec) = pv.spec.as_ref() else {
        return String::new();
    };
    if let Some(csi) = &spec.csi
        && csi.driver == EBS_CSI_DRIVER
    {
        return csi.volume_handle.clone();
    }
    if let Some(ebs) = &spec.aws_elastic_block_store {
        let id = ebs.volume_id.rsplit('/').next().unwrap_or_default();
        if id.starts_with("vol-") {
            return id.to_string();
        }
    }
    String::new()
}

fn claim_capacity_bytes(p: &ListedPvc) -> i64 {
    let bound = p
        .status
        .as_ref()
        .and_then(|s| s.capacity.as_ref())
        .map_or(0, quantity_bytes);
    if bound > 0 {
        return bound;
    }
    p.spec
        .as_ref()
        .and_then(|s| s.resources.as_ref())
        .and_then(|r| r.requests.as_ref())
        .map_or(0, quantity_bytes)
}

pub(crate) fn quantity_bytes(list: &BTreeMap<String, Quantity>) -> i64 {
    list.get("storage").map_or(0, |q| parse_quantity(&q.0))
}

#[must_use]
pub fn parse_quantity(s: &str) -> i64 {
    let s = s.trim();
    let split = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
        .unwrap_or(s.len());
    let (num, suffix) = s.split_at(split);
    let Ok(value) = num.parse::<f64>() else {
        return 0;
    };
    let scale: f64 = match suffix {
        "" => 1.0,
        "Ki" => 1024.0,
        "Mi" => 1024f64.powi(2),
        "Gi" => 1024f64.powi(3),
        "Ti" => 1024f64.powi(4),
        "Pi" => 1024f64.powi(5),
        "Ei" => 1024f64.powi(6),
        "m" => 1e-3,
        "k" => 1e3,
        "M" => 1e6,
        "G" => 1e9,
        "T" => 1e12,
        "P" => 1e15,
        "E" => 1e18,
        _ => match suffix
            .strip_prefix(['e', 'E'])
            .and_then(|e| e.parse::<i32>().ok())
        {
            Some(exp) => 10f64.powi(exp),
            None => return 0,
        },
    };
    #[allow(clippy::cast_possible_truncation)]
    let out = (value * scale).ceil() as i64;
    out.max(0)
}

#[cfg(test)]
mod tests {
    use k8s_openapi::api::apps::v1::StatefulSetSpec;
    use k8s_openapi::api::core::v1::{
        AWSElasticBlockStoreVolumeSource, CSIPersistentVolumeSource, ObjectReference, PodSpec,
        PodStatus, PodTemplateSpec, Volume, VolumeResourceRequirements,
    };
    use kube::api::ObjectMeta;
    use system_configuration_common::partial::testing::partial;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn q(s: &str) -> BTreeMap<String, Quantity> {
        BTreeMap::from([("storage".to_string(), Quantity(s.into()))])
    }

    #[test]
    fn quantities() {
        assert_eq!(parse_quantity("20Gi"), 20 * 1024 * 1024 * 1024);
        assert_eq!(parse_quantity("1Ki"), 1024);
        assert_eq!(parse_quantity("1.5Mi"), 1_572_864);
        assert_eq!(parse_quantity("100"), 100);
        assert_eq!(parse_quantity("1k"), 1000);
        assert_eq!(parse_quantity("2M"), 2_000_000);
        assert_eq!(parse_quantity("1G"), 1_000_000_000);
        assert_eq!(parse_quantity("1T"), 1_000_000_000_000);
        assert_eq!(parse_quantity("1Ti"), 1024i64.pow(4));
        assert_eq!(parse_quantity("1e3"), 1000);
        assert_eq!(parse_quantity("1500m"), 2, "rounds up");
        assert_eq!(parse_quantity("bogus"), 0);
        assert_eq!(parse_quantity("1Xi"), 0);
        assert_eq!(parse_quantity("-5"), 0);
        assert_eq!(quantity_bytes(&BTreeMap::new()), 0);
        assert_eq!(quantity_bytes(&q("1Mi")), 1024 * 1024);
    }

    #[test]
    fn claim_capacity_prefers_bound_size() {
        let mut p = PersistentVolumeClaim {
            spec: Some(PersistentVolumeClaimSpec {
                resources: Some(VolumeResourceRequirements {
                    requests: Some(q("10Gi")),
                    ..VolumeResourceRequirements::default()
                }),
                ..PersistentVolumeClaimSpec::default()
            }),
            ..PersistentVolumeClaim::default()
        };
        assert_eq!(
            claim_capacity_bytes(&partial(&p)),
            10 * 1024 * 1024 * 1024,
            "falls back to the request"
        );
        p.status = Some(PersistentVolumeClaimStatus {
            capacity: Some(q("20Gi")),
            ..PersistentVolumeClaimStatus::default()
        });
        assert_eq!(claim_capacity_bytes(&partial(&p)), 20 * 1024 * 1024 * 1024);
        assert_eq!(
            claim_capacity_bytes(&partial(&PersistentVolumeClaim::default())),
            0
        );
    }

    #[test]
    fn ebs_volume_ids() {
        let csi = PersistentVolume {
            spec: Some(PersistentVolumeSpec {
                csi: Some(CSIPersistentVolumeSource {
                    driver: EBS_CSI_DRIVER.into(),
                    volume_handle: "vol-abc".into(),
                    ..CSIPersistentVolumeSource::default()
                }),
                ..PersistentVolumeSpec::default()
            }),
            ..PersistentVolume::default()
        };
        assert_eq!(ebs_volume_id(&partial(&csi)), "vol-abc");
        let other_csi = PersistentVolume {
            spec: Some(PersistentVolumeSpec {
                csi: Some(CSIPersistentVolumeSource {
                    driver: "efs.csi.aws.com".into(),
                    volume_handle: "fs-1".into(),
                    ..CSIPersistentVolumeSource::default()
                }),
                ..PersistentVolumeSpec::default()
            }),
            ..PersistentVolume::default()
        };
        assert_eq!(ebs_volume_id(&partial(&other_csi)), "");
        let intree = PersistentVolume {
            spec: Some(PersistentVolumeSpec {
                aws_elastic_block_store: Some(AWSElasticBlockStoreVolumeSource {
                    volume_id: "aws://ap-northeast-2a/vol-123".into(),
                    ..AWSElasticBlockStoreVolumeSource::default()
                }),
                ..PersistentVolumeSpec::default()
            }),
            ..PersistentVolume::default()
        };
        assert_eq!(ebs_volume_id(&partial(&intree)), "vol-123");
        let bad = PersistentVolume {
            spec: Some(PersistentVolumeSpec {
                aws_elastic_block_store: Some(AWSElasticBlockStoreVolumeSource {
                    volume_id: "aws://zone/nope".into(),
                    ..AWSElasticBlockStoreVolumeSource::default()
                }),
                ..PersistentVolumeSpec::default()
            }),
            ..PersistentVolume::default()
        };
        assert_eq!(ebs_volume_id(&partial(&bad)), "");
        assert_eq!(ebs_volume_id(&partial(&PersistentVolume::default())), "");
    }

    #[test]
    #[allow(clippy::many_single_char_names, clippy::too_many_lines)]
    fn conversions() {
        let p = PersistentVolumeClaim {
            metadata: ObjectMeta {
                namespace: Some("ns".into()),
                name: Some("c".into()),
                uid: Some("u".into()),
                annotations: Some(BTreeMap::from([("k".to_string(), "v".to_string())])),
                ..ObjectMeta::default()
            },
            spec: Some(PersistentVolumeClaimSpec {
                volume_name: Some("pv-1".into()),
                storage_class_name: Some("gp3".into()),
                ..PersistentVolumeClaimSpec::default()
            }),
            status: Some(PersistentVolumeClaimStatus {
                phase: Some("Bound".into()),
                capacity: Some(q("1Gi")),
                ..PersistentVolumeClaimStatus::default()
            }),
        };
        let c = from_pvc(&partial(&p));
        assert_eq!(c.namespace, "ns");
        assert_eq!(c.name, "c");
        assert_eq!(c.uid, "u");
        assert_eq!(c.phase, "Bound");
        assert_eq!(c.volume_name, "pv-1");
        assert_eq!(c.storage_class, "gp3");
        assert_eq!(c.capacity_bytes, 1024 * 1024 * 1024);
        assert_eq!(c.annotations["k"], "v");
        assert!(!c.owned);
        let mut owned = p;
        owned.metadata.owner_references = Some(vec![
            k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference::default(),
        ]);
        assert!(from_pvc(&partial(&owned)).owned);
        assert_eq!(
            from_pvc(&partial(&PersistentVolumeClaim::default())).storage_class,
            ""
        );

        let v = PersistentVolume {
            metadata: ObjectMeta {
                name: Some("pv-1".into()),
                uid: Some("pu".into()),
                ..ObjectMeta::default()
            },
            spec: Some(PersistentVolumeSpec {
                storage_class_name: Some("gp3".into()),
                capacity: Some(q("2Gi")),
                persistent_volume_reclaim_policy: Some("Retain".into()),
                claim_ref: Some(ObjectReference {
                    namespace: Some("ns".into()),
                    name: Some("c".into()),
                    uid: Some("u".into()),
                    ..ObjectReference::default()
                }),
                csi: Some(CSIPersistentVolumeSource {
                    driver: EBS_CSI_DRIVER.into(),
                    volume_handle: "vol-1".into(),
                    ..CSIPersistentVolumeSource::default()
                }),
                ..PersistentVolumeSpec::default()
            }),
            status: Some(PersistentVolumeStatus {
                phase: Some("Bound".into()),
                ..PersistentVolumeStatus::default()
            }),
        };
        let pv = from_pv(&partial(&v));
        assert_eq!(pv.name, "pv-1");
        assert_eq!(pv.uid, "pu");
        assert_eq!(pv.phase, "Bound");
        assert_eq!(pv.storage_class, "gp3");
        assert_eq!(pv.capacity_bytes, 2 * 1024 * 1024 * 1024);
        assert_eq!(pv.reclaim_policy, "Retain");
        assert_eq!(
            (
                pv.claim_namespace.as_str(),
                pv.claim_name.as_str(),
                pv.claim_uid.as_str()
            ),
            ("ns", "c", "u")
        );
        assert_eq!(pv.volume_id, "vol-1");

        let sts = K8sStatefulSet {
            metadata: ObjectMeta {
                namespace: Some("ns".into()),
                name: Some("db".into()),
                ..ObjectMeta::default()
            },
            spec: Some(StatefulSetSpec {
                replicas: Some(3),
                ordinals: Some(StatefulSetOrdinals { start: Some(2) }),
                volume_claim_templates: Some(vec![PersistentVolumeClaim {
                    metadata: ObjectMeta {
                        name: Some("data".into()),
                        ..ObjectMeta::default()
                    },
                    ..PersistentVolumeClaim::default()
                }]),
                ..StatefulSetSpec::default()
            }),
            status: None,
        };
        let s = from_stateful_set(&partial(&sts));
        assert_eq!(
            (
                s.namespace.as_str(),
                s.name.as_str(),
                s.replicas,
                s.ordinal_start
            ),
            ("ns", "db", 3, 2)
        );
        assert_eq!(s.claim_templates, vec!["data"]);
        let d = from_stateful_set(&partial(&K8sStatefulSet::default()));
        assert_eq!((d.replicas, d.ordinal_start), (1, 0));
        assert!(d.claim_templates.is_empty(), "{:?}", d.claim_templates);
    }

    #[test]
    fn state_configmap_decodes_valid_records() {
        let r = OrphanPvcRecord {
            claim: "ns/c".into(),
            first_seen: chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap(),
            delete_after: None,
            alerted_at: None,
        };
        let cm = ConfigMap {
            data: Some(BTreeMap::from([
                ("uid-1".to_string(), r.encode()),
                ("uid-2".to_string(), "garbage".to_string()),
            ])),
            ..ConfigMap::default()
        };
        assert_eq!(
            decode_state(&cm),
            BTreeMap::from([("uid-1".to_string(), r)])
        );
        assert!(decode_state(&ConfigMap::default()).is_empty());
    }

    /// A kind that is read wrongly would let the cleanup delete a claim still in use.
    #[tokio::test]
    async fn every_workload_kind_protects_its_claims() {
        system_configuration_common::tls::install();
        let server = MockServer::start().await;
        let pod = |claim: &str| {
            serde_json::json!({"metadata": {"labels": {"app": "x"}}, "spec": {
                "containers": [{"name": "c", "image": "i"}],
                "volumes": [
                    {"name": "tmp", "emptyDir": {}},
                    {"name": "data", "persistentVolumeClaim": {"claimName": claim}}
                ]
            }})
        };
        let kinds = [
            ("apps", "deployments"),
            ("apps", "replicasets"),
            ("apps", "daemonsets"),
            ("apps", "statefulsets"),
            ("batch", "jobs"),
            ("batch", "cronjobs"),
        ];
        for (group, plural) in kinds {
            let mut spec = serde_json::json!({"template": pod(plural)});
            if plural == "cronjobs" {
                spec = serde_json::json!({"schedule": "@daily", "jobTemplate": {"spec": spec}});
            }
            Mock::given(method("GET"))
                .and(path(format!("/apis/{group}/v1/{plural}")))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "metadata": {},
                    "items": [{"metadata": {"namespace": "ns", "name": "w"}, "spec": spec}]
                })))
                .expect(1)
                .mount(&server)
                .await;
        }
        let config = kube::Config::new(server.uri().parse().unwrap());
        let client = KubeClient::new(kube::Client::try_from(config).unwrap());
        let found = client.workload_claim_references().await.unwrap();
        assert_eq!(
            found,
            kinds.map(|(_, plural)| format!("ns/{plural}")).into()
        );

        server.reset().await;
        let error = client.workload_claim_references().await.unwrap_err();
        assert!(error.starts_with("list deployments: "), "{error}");
    }

    #[test]
    fn template_claims_collects_pvc_volumes() {
        let spec = PodSpec {
            volumes: Some(vec![
                Volume {
                    persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
                        claim_name: "data".into(),
                        read_only: None,
                    }),
                    ..Volume::default()
                },
                Volume::default(),
            ]),
            ..PodSpec::default()
        };
        let mut got = HashSet::new();
        let template = |spec| PodTemplateSpec {
            spec: Some(spec),
            ..PodTemplateSpec::default()
        };
        let read = |template: PodTemplateSpec| -> PodTemplate {
            serde_json::from_value(serde_json::to_value(template).unwrap()).unwrap()
        };
        template_claims(Some("ns"), Some(&read(template(spec))), &mut got);
        template_claims(Some("ns"), None, &mut got);
        template_claims(None, Some(&read(template(PodSpec::default()))), &mut got);
        assert_eq!(got, HashSet::from(["ns/data".to_string()]));
    }

    #[test]
    fn claims_in_use_ignores_terminal_pods() {
        let pod = |ns: &str, phase: &str, claim: &str| Pod {
            metadata: ObjectMeta {
                namespace: Some(ns.into()),
                ..ObjectMeta::default()
            },
            spec: Some(PodSpec {
                volumes: Some(vec![
                    Volume {
                        persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
                            claim_name: claim.into(),
                            read_only: None,
                        }),
                        ..Volume::default()
                    },
                    Volume::default(),
                ]),
                ..PodSpec::default()
            }),
            status: Some(PodStatus {
                phase: Some(phase.into()),
                ..PodStatus::default()
            }),
        };
        let pods = vec![
            pod("a", "Running", "live"),
            pod("a", "Pending", "soon"),
            pod("b", "Succeeded", "done"),
            pod("b", "Failed", "broken"),
            Pod::default(),
        ];
        let mut got = HashSet::new();
        for pod in &pods {
            claims_in_use(&partial(pod), &mut got);
        }
        assert_eq!(
            got,
            HashSet::from(["a/live".to_string(), "a/soon".to_string()])
        );
    }
}
