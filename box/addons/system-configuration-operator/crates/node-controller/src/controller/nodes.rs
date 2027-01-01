use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::future::ready;
use std::hash::{Hash as _, Hasher as _};

use futures::{Stream, StreamExt as _};
use k8s_openapi::api::core::v1::Node;
use kube::ResourceExt as _;
use kube::core::PartialObjectMeta;
use kube::runtime::watcher::{self, Event};

use super::cordon::HOLDERS_ANNOTATION;

fn fingerprint(node: &PartialObjectMeta<Node>) -> u64 {
    let mut hasher = DefaultHasher::new();
    node.metadata.uid.hash(&mut hasher);
    node.metadata.labels.hash(&mut hasher);
    node.metadata.deletion_timestamp.is_some().hash(&mut hasher);
    node.annotations().get(HOLDERS_ANNOTATION).hash(&mut hasher);
    hasher.finish()
}

/// Drops the heartbeats, which change a node without changing who targets it.
pub fn changes(
    events: impl Stream<Item = Result<Event<PartialObjectMeta<Node>>, watcher::Error>>,
) -> impl Stream<Item = Result<PartialObjectMeta<Node>, watcher::Error>> {
    let mut known = HashMap::new();
    events.filter_map(move |event| {
        ready(match event {
            Ok(Event::Init | Event::InitDone) => None,
            Ok(Event::InitApply(node) | Event::Apply(node)) => {
                let now = fingerprint(&node);
                (known.insert(node.name_any(), now) != Some(now)).then_some(Ok(node))
            }
            Ok(Event::Delete(node)) => {
                known.remove(&node.name_any());
                Some(Ok(node))
            }
            Err(e) => Some(Err(e)),
        })
    })
}

#[cfg(test)]
mod tests {
    use futures::stream;
    use kube::core::{ObjectMeta, PartialObjectMetaExt as _};

    use super::*;

    fn node(version: &str, edit: impl FnOnce(&mut ObjectMeta)) -> PartialObjectMeta<Node> {
        let mut meta = ObjectMeta {
            name: Some("node-1".to_string()),
            uid: Some("u1".to_string()),
            resource_version: Some(version.to_string()),
            labels: Some([("role".to_string(), "web".to_string())].into()),
            ..ObjectMeta::default()
        };
        edit(&mut meta);
        meta.into_response_partial()
    }

    fn annotated(key: &str) -> impl FnOnce(&mut ObjectMeta) {
        let annotations = [(key.to_string(), "mng".to_string())].into();
        move |meta| meta.annotations = Some(annotations)
    }

    async fn passed(events: Vec<Event<PartialObjectMeta<Node>>>) -> Vec<String> {
        changes(stream::iter(events.into_iter().map(Ok)))
            .map(|node| node.unwrap().resource_version().unwrap())
            .collect()
            .await
    }

    #[tokio::test]
    async fn heartbeats_and_relists_are_dropped() {
        let versions = passed(vec![
            Event::Init,
            Event::InitApply(node("1", |_| {})),
            Event::InitDone,
            Event::Apply(node("2", |_| {})),
            Event::Apply(node("3", annotated("volumes.kubernetes.io/x"))),
            Event::Init,
            Event::InitApply(node("4", |_| {})),
            Event::InitDone,
        ])
        .await;
        assert_eq!(versions, ["1"]);
    }

    #[tokio::test]
    async fn what_decides_the_target_passes() {
        let versions = passed(vec![
            Event::Apply(node("1", |_| {})),
            Event::Apply(node("2", |meta| {
                meta.labels = Some([("role".to_string(), "db".to_string())].into());
            })),
            Event::Apply(node("3", annotated(HOLDERS_ANNOTATION))),
            Event::Apply(node("4", |meta| meta.uid = Some("u2".to_string()))),
            Event::Apply(node("5", |meta| {
                meta.uid = Some("u2".to_string());
                meta.deletion_timestamp = Some(
                    serde_json::from_value(serde_json::json!("2027-01-01T00:00:00Z")).unwrap(),
                );
            })),
        ])
        .await;
        assert_eq!(versions, ["1", "2", "3", "4", "5"]);
    }

    #[tokio::test]
    async fn a_deleted_node_passes_and_counts_as_new_when_it_returns() {
        let versions = passed(vec![
            Event::Apply(node("1", |_| {})),
            Event::Delete(node("2", |_| {})),
            Event::Apply(node("3", |_| {})),
            Event::Apply(node("4", |_| {})),
        ])
        .await;
        assert_eq!(versions, ["1", "2", "3"]);
    }

    #[tokio::test]
    async fn a_watch_error_reaches_the_controller() {
        let failed = stream::iter([Err(watcher::Error::NoResourceVersion)]);
        assert!(changes(failed).next().await.unwrap().is_err());
    }
}
