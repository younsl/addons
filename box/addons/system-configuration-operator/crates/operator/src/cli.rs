//! Command-line flags of the controller, each backed by an environment variable so the Helm
//! chart configures the binary through `env`.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use system_configuration_common::boot::CommonArgs;
use system_configuration_storage::config::DEFAULT_CONFIG_FILE;
use system_configuration_storage::daemon::Controllers;

/// The `system-configuration-operator` binary: runs the node and storage
/// controllers that `--controllers` names, or one `storage` subcommand.
#[derive(Parser, Debug)]
#[command(
    name = "system-configuration-operator",
    version,
    about = "Keeps the OS configuration and the volumes of EKS nodes and EC2 instances in line with custom resources"
)]
pub struct ControllerCli {
    #[command(flatten)]
    pub common: CommonArgs,

    #[command(flatten)]
    pub controller: ControllerArgs,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug, Clone, Copy)]
pub enum Command {
    /// Operational commands of the storage controllers.
    #[command(subcommand)]
    Storage(StorageCommand),
}

#[derive(Subcommand, Debug, Clone, Copy)]
pub enum StorageCommand {
    /// Load and validate the storage config file, then exit.
    Validate,
    /// List unused `PersistentVolumeClaims` and `PersistentVolumes`. Reads the
    /// Kubernetes API and writes nothing.
    Unused {
        /// Include objects that have not been unused for the minimum age yet.
        #[arg(long, env = "UNUSED_ALL")]
        all: bool,
    },
}

/// A controller the process can run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ControllerName {
    /// Roll `NodeConfigurations` out to managed node group nodes.
    NodeConfiguration,
    /// Grow the EC2 root volumes `InstanceVolumeAutoscalers` target.
    InstanceVolumeAutoscaler,
    /// Grow the claims `PersistentVolumeClaimAutoscalers` target.
    PersistentVolumeClaimAutoscaler,
    /// Report claims and volumes no workload uses.
    UnusedVolumeScan,
}

#[derive(Args, Debug, Clone)]
pub struct ControllerArgs {
    /// Controllers to run, comma separated.
    #[arg(
        long,
        env = "CONTROLLERS",
        value_enum,
        value_delimiter = ',',
        default_value = "node-configuration"
    )]
    pub controllers: Vec<ControllerName>,

    /// Config file of the storage controllers.
    #[arg(
        long,
        env = "STORAGE_CONFIG_FILE",
        default_value = DEFAULT_CONFIG_FILE,
        global = true
    )]
    pub storage_config: PathBuf,

    /// Namespace of this pod, which holds the `Lease`, the agent `DaemonSet`,
    /// and its template.
    #[arg(long, env = "POD_NAMESPACE", default_value = "")]
    pub namespace: String,

    /// Name of the `ConfigMap` that holds the agent `DaemonSet` template. The
    /// `node-configuration` controller needs it.
    #[arg(long, env = "AGENT_TEMPLATE", default_value = "")]
    pub agent_template: String,

    /// Whether to act only while holding a `Lease`, which more than one
    /// replica needs.
    #[arg(
        long,
        env = "LEADER_ELECTION",
        default_value_t = false,
        action = clap::ArgAction::Set
    )]
    pub leader_election: bool,

    /// Name of the `Lease` in the namespace of the controller.
    #[arg(
        long,
        env = "LEADER_ELECTION_LEASE_NAME",
        default_value = "system-configuration-operator"
    )]
    pub leader_election_lease_name: String,

    /// Seconds a standby waits on a `Lease` that is not renewed before it
    /// takes over.
    #[arg(
        long,
        env = "LEADER_ELECTION_LEASE_DURATION_SECONDS",
        default_value_t = 15
    )]
    pub leader_election_lease_duration_seconds: u64,

    /// Seconds the leader keeps trying to renew before it steps down.
    #[arg(
        long,
        env = "LEADER_ELECTION_RENEW_DEADLINE_SECONDS",
        default_value_t = 10
    )]
    pub leader_election_renew_deadline_seconds: u64,

    /// Seconds between two attempts to take or renew the `Lease`.
    #[arg(
        long,
        env = "LEADER_ELECTION_RETRY_PERIOD_SECONDS",
        default_value_t = 2
    )]
    pub leader_election_retry_period_seconds: u64,

    /// Name of this pod, written into the `Lease` as the holder.
    #[arg(long, env = "POD_NAME")]
    pub pod_name: Option<String>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("--controllers enables nothing")]
    NoController,
    #[error("--agent-template is required by the node-configuration controller")]
    AgentTemplate,
    #[error("--namespace is required by the node-configuration controller and by leader election")]
    Namespace,
}

impl ControllerArgs {
    pub fn node_configuration(&self) -> bool {
        self.controllers
            .contains(&ControllerName::NodeConfiguration)
    }

    pub fn storage(&self) -> Controllers {
        let on = |name| self.controllers.contains(&name);
        Controllers {
            instance_volume_autoscaler: on(ControllerName::InstanceVolumeAutoscaler),
            persistent_volume_claim_autoscaler: on(ControllerName::PersistentVolumeClaimAutoscaler),
            unused_volume_scan: on(ControllerName::UnusedVolumeScan),
        }
    }

    /// Which flags are required depends on the enabled controllers, so clap
    /// cannot check it.
    pub fn check(&self) -> Result<(), Error> {
        let node = self.node_configuration();
        if !node && !self.storage().any() {
            return Err(Error::NoController);
        }
        if self.namespace.is_empty() && (node || self.leader_election) {
            return Err(Error::Namespace);
        }
        if self.agent_template.is_empty() && node {
            return Err(Error::AgentTemplate);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory as _;

    #[test]
    fn definition_is_valid() {
        ControllerCli::command().debug_assert();
    }

    #[test]
    fn controller_flags_parse() {
        let cli = ControllerCli::try_parse_from([
            "system-configuration-operator",
            "--namespace",
            "kube-system",
            "--agent-template",
            "agent-template",
            "--log-format",
            "text",
        ])
        .unwrap();
        assert_eq!(cli.common.log_level, "info");
        assert_eq!(cli.common.log_format, "text");
        assert_eq!(cli.common.http_port, 8080);
        let args = cli.controller;
        assert_eq!(args.namespace, "kube-system");
        assert_eq!(args.agent_template, "agent-template");
        assert!(!args.leader_election);
        assert_eq!(
            args.leader_election_lease_name,
            "system-configuration-operator"
        );
        assert_eq!(args.leader_election_lease_duration_seconds, 15);
        assert_eq!(args.leader_election_renew_deadline_seconds, 10);
        assert_eq!(args.leader_election_retry_period_seconds, 2);
        // The agent is a binary of its own, no longer a subcommand.
        assert!(ControllerCli::try_parse_from(["system-configuration-operator", "agent"]).is_err());
    }

    fn args(flags: &[&str]) -> ControllerArgs {
        let line = std::iter::once("system-configuration-operator").chain(flags.iter().copied());
        ControllerCli::try_parse_from(line).unwrap().controller
    }

    #[test]
    fn only_the_node_configuration_controller_runs_by_default() {
        let a = args(&["--namespace", "ns", "--agent-template", "t"]);
        assert!(a.node_configuration());
        assert!(!a.storage().any());
        assert_eq!(a.check(), Ok(()));
    }

    #[test]
    fn required_flags_follow_the_enabled_controllers() {
        assert_eq!(args(&[]).check(), Err(Error::Namespace));
        assert_eq!(
            args(&["--namespace", "ns"]).check(),
            Err(Error::AgentTemplate)
        );
        let storage = args(&[
            "--controllers",
            "instance-volume-autoscaler,unused-volume-scan",
        ]);
        assert_eq!(storage.check(), Ok(()));
        assert!(!storage.node_configuration());
        assert!(storage.storage().instance_volume_autoscaler);
        assert!(storage.storage().unused_volume_scan);
        assert!(!storage.storage().persistent_volume_claim_autoscaler);
        let elected = args(&[
            "--controllers",
            "unused-volume-scan",
            "--leader-election",
            "true",
        ]);
        assert_eq!(elected.check(), Err(Error::Namespace));
        let mut none = args(&[]);
        none.controllers.clear();
        assert_eq!(none.check(), Err(Error::NoController));
    }

    #[test]
    fn storage_subcommands_parse_without_controller_flags() {
        let parse = |line: &[&str]| ControllerCli::try_parse_from(line).unwrap();
        let cli = parse(&["x", "storage", "validate", "--storage-config", "c.yaml"]);
        assert!(matches!(
            cli.command,
            Some(Command::Storage(StorageCommand::Validate))
        ));
        assert_eq!(cli.controller.storage_config, PathBuf::from("c.yaml"));
        let cli = parse(&["x", "storage", "unused", "--all"]);
        assert!(matches!(
            cli.command,
            Some(Command::Storage(StorageCommand::Unused { all: true }))
        ));
        assert_eq!(
            cli.controller.storage_config,
            PathBuf::from(DEFAULT_CONFIG_FILE)
        );
    }
}
