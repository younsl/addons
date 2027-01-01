use super::decide::Input;
use crate::awsx::Volume;
use crate::k8s::nodes::Node;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Observation {
    pub node: Node,
    pub volume: Volume,
    pub input: Input,
    pub has_metrics: bool,
    pub blocked: String,
}
