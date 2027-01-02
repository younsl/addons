//! Reads only the fields a controller uses, because a full list is what fills its memory.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::marker::PhantomData;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference, Time};
use kube::Resource;
use kube::api::{Api, ListParams};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Deserializer};

/// An object of kind `K` with the spec `S` and the status `T`. Never written back as it is.
#[derive(Clone, Debug, Deserialize)]
#[serde(bound(deserialize = "S: Deserialize<'de> + Default, T: Deserialize<'de>"))]
pub struct Partial<K, S, T = IgnoredAny> {
    #[serde(default, deserialize_with = "metadata")]
    pub metadata: ObjectMeta,
    #[serde(default)]
    pub spec: S,
    #[serde(default = "Option::default")]
    pub status: Option<T>,
    #[serde(skip)]
    kind: PhantomData<fn() -> K>,
}

impl<K: Resource<DynamicType = ()>, S, T> Resource for Partial<K, S, T> {
    type DynamicType = ();
    type Scope = K::Scope;

    fn kind((): &()) -> Cow<'_, str> {
        K::kind(&())
    }

    fn group((): &()) -> Cow<'_, str> {
        K::group(&())
    }

    fn version((): &()) -> Cow<'_, str> {
        K::version(&())
    }

    fn plural((): &()) -> Cow<'_, str> {
        K::plural(&())
    }

    fn meta(&self) -> &ObjectMeta {
        &self.metadata
    }

    fn meta_mut(&mut self) -> &mut ObjectMeta {
        &mut self.metadata
    }
}

/// Everything but `managedFields`, which is often larger than the rest of the object.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    annotations: Option<BTreeMap<String, String>>,
    creation_timestamp: Option<Time>,
    deletion_grace_period_seconds: Option<i64>,
    deletion_timestamp: Option<Time>,
    finalizers: Option<Vec<String>>,
    generate_name: Option<String>,
    generation: Option<i64>,
    labels: Option<BTreeMap<String, String>>,
    name: Option<String>,
    namespace: Option<String>,
    owner_references: Option<Vec<OwnerReference>>,
    resource_version: Option<String>,
    self_link: Option<String>,
    uid: Option<String>,
}

fn metadata<'de, D: Deserializer<'de>>(deserializer: D) -> Result<ObjectMeta, D::Error> {
    let read = Metadata::deserialize(deserializer)?;
    Ok(ObjectMeta {
        annotations: read.annotations,
        creation_timestamp: read.creation_timestamp,
        deletion_grace_period_seconds: read.deletion_grace_period_seconds,
        deletion_timestamp: read.deletion_timestamp,
        finalizers: read.finalizers,
        generate_name: read.generate_name,
        generation: read.generation,
        labels: read.labels,
        managed_fields: None,
        name: read.name,
        namespace: read.namespace,
        owner_references: read.owner_references,
        resource_version: read.resource_version,
        self_link: read.self_link,
        uid: read.uid,
    })
}

/// Holds one page at a time.
pub async fn for_each<K>(
    api: &Api<K>,
    mut params: ListParams,
    mut visit: impl FnMut(K),
) -> Result<(), kube::Error>
where
    K: Clone + DeserializeOwned + Debug,
{
    loop {
        let page = api.list(&params).await?;
        page.items.into_iter().for_each(&mut visit);
        match page.metadata.continue_ {
            Some(token) if !token.is_empty() => params = params.continue_token(&token),
            _ => return Ok(()),
        }
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use super::{DeserializeOwned, Partial};

    /// # Panics
    /// When `object` does not match the partial type.
    pub fn partial<K, S, T>(object: &impl serde::Serialize) -> Partial<K, S, T>
    where
        S: DeserializeOwned + Default,
        T: DeserializeOwned,
    {
        serde_json::from_value(serde_json::to_value(object).unwrap()).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use k8s_openapi::api::core::v1::{Node, Pod};
    use kube::ResourceExt as _;
    use serde_json::{Value, json};
    use wiremock::matchers::{method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[derive(Clone, Debug, Default, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Placement {
        node_name: String,
    }

    #[test]
    fn metadata_is_complete_but_for_the_managed_fields() {
        let mut full = json!({
            "annotations": {"a": "1"},
            "creationTimestamp": "2027-01-01T00:00:00Z",
            "deletionGracePeriodSeconds": 30,
            "deletionTimestamp": "2027-01-02T00:00:00Z",
            "finalizers": ["f"],
            "generateName": "web-",
            "generation": 4,
            "labels": {"app": "web"},
            "managedFields": [{"manager": "kubelet", "fieldsV1": {"f:status": {}}}],
            "name": "web-1",
            "namespace": "ns",
            "ownerReferences": [{"apiVersion": "v1", "kind": "Node", "name": "n", "uid": "u"}],
            "resourceVersion": "7",
            "selfLink": "/web-1",
            "uid": "u-1"
        });
        let read: Partial<Pod, Placement> = serde_json::from_value(
            json!({"metadata": full, "spec": {"nodeName": "n", "containers": []}, "status": {"phase": "Running"}}),
        )
        .unwrap();
        full.as_object_mut().unwrap().remove("managedFields");
        assert_eq!(serde_json::to_value(&read.metadata).unwrap(), full);
        assert_eq!(read.spec.node_name, "n");
    }

    #[test]
    fn the_kind_is_that_of_the_full_object() {
        type Small = Partial<Node, IgnoredAny>;
        assert_eq!(Small::kind(&()), "Node");
        assert_eq!(Small::api_version(&()), "v1");
        assert_eq!(Small::url_path(&(), None), Node::url_path(&(), None));
        let bare: Small = serde_json::from_value(json!({})).unwrap();
        assert_eq!(bare.metadata, ObjectMeta::default());
    }

    #[tokio::test]
    async fn every_page_is_visited() {
        crate::tls::install();
        let server = MockServer::start().await;
        let page = |token: &str, name: &str| -> Value {
            json!({"apiVersion": "v1", "kind": "NodeList", "metadata": {"continue": token},
                "items": [{"metadata": {"name": name}}]})
        };
        for (token, body) in [(None, page("next", "a")), (Some("next"), page("", "b"))] {
            let request = Mock::given(method("GET"))
                .and(path("/api/v1/nodes"))
                .and(query_param("limit", "1"));
            let request = match token {
                Some(token) => request.and(query_param("continue", token)),
                None => request.and(query_param_is_missing("continue")),
            };
            request
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .expect(1)
                .mount(&server)
                .await;
        }
        let config = kube::Config::new(server.uri().parse().unwrap());
        let api: Api<Partial<Node, IgnoredAny>> = Api::all(kube::Client::try_from(config).unwrap());
        let mut names = Vec::new();
        for_each(&api, ListParams::default().limit(1), |node| {
            names.push(node.name_any());
        })
        .await
        .unwrap();
        assert_eq!(names, ["a", "b"]);
    }
}
