use kube::api::{Api, ListParams};
use serde::Deserialize;
use system_configuration_common::crd::binding::{
    NodeConfigurationBinding, NodeConfigurationBindingStatus,
};
use system_configuration_common::partial::{self, Partial};

/// A binding holds up to 900 KiB of rules, which would be read once per node on every pass.
const PAGE_SIZE: u32 = 50;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Assignment {
    pub configuration: String,
    pub node_name: String,
    pub revision: String,
}

/// A binding without its rules.
pub type Assigned = Partial<NodeConfigurationBinding, Assignment, NodeConfigurationBindingStatus>;

pub async fn list(api: &Api<Assigned>, params: ListParams) -> Result<Vec<Assigned>, kube::Error> {
    let mut found = Vec::new();
    partial::for_each(api, params.limit(PAGE_SIZE), |binding| found.push(binding)).await?;
    Ok(found)
}
