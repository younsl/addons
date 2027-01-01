use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use system_configuration_common::boot::CommonArgs;
use system_configuration_common::leader::LeaderArgs;

use crate::config::DEFAULT_CONFIG_FILE;
use crate::daemon::Controllers;

#[derive(Parser, Debug)]
#[command(
    name = "system-configuration-storage",
    version,
    about = "Grows EC2 root volumes and PersistentVolumeClaims and reports unused volumes"
)]
pub struct StorageCli {
    #[command(flatten)]
    pub common: CommonArgs,

    #[command(flatten)]
    pub leader: LeaderArgs,

    #[command(flatten)]
    pub storage: StorageArgs,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug, Clone, Copy)]
pub enum Command {
    /// Load and validate the config file, then exit.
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
    /// Grow the EC2 root volumes `InstanceVolumeAutoscalers` target.
    InstanceVolumeAutoscaler,
    /// Grow the claims `PersistentVolumeClaimAutoscalers` target.
    PersistentVolumeClaimAutoscaler,
    /// Report claims and volumes no workload uses.
    UnusedVolumeScan,
}

#[derive(Args, Debug, Clone)]
pub struct StorageArgs {
    /// Controllers to run, comma separated.
    #[arg(
        long,
        env = "CONTROLLERS",
        value_enum,
        value_delimiter = ',',
        default_value = "instance-volume-autoscaler,persistent-volume-claim-autoscaler,unused-volume-scan"
    )]
    pub controllers: Vec<ControllerName>,

    /// Config file of the controllers.
    #[arg(
        long,
        env = "STORAGE_CONFIG_FILE",
        default_value = DEFAULT_CONFIG_FILE,
        global = true
    )]
    pub config: PathBuf,

    /// Namespace of this pod, which holds the `Lease`.
    #[arg(long, env = "POD_NAMESPACE", default_value = "")]
    pub namespace: String,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("--namespace is required by leader election")]
    Namespace,
}

impl StorageArgs {
    pub fn enabled(&self) -> Controllers {
        let on = |name| self.controllers.contains(&name);
        Controllers {
            instance_volume_autoscaler: on(ControllerName::InstanceVolumeAutoscaler),
            persistent_volume_claim_autoscaler: on(ControllerName::PersistentVolumeClaimAutoscaler),
            unused_volume_scan: on(ControllerName::UnusedVolumeScan),
        }
    }

    pub const fn check(&self, leader: &LeaderArgs) -> Result<(), Error> {
        if self.namespace.is_empty() && leader.leader_election {
            return Err(Error::Namespace);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory as _;

    fn parse(flags: &[&str]) -> StorageCli {
        let line = std::iter::once("system-configuration-storage").chain(flags.iter().copied());
        StorageCli::try_parse_from(line).unwrap()
    }

    fn check(flags: &[&str]) -> Result<(), Error> {
        let cli = parse(flags);
        cli.storage.check(&cli.leader)
    }

    #[test]
    fn definition_is_valid() {
        StorageCli::command().debug_assert();
    }

    #[test]
    fn every_controller_runs_unless_some_are_named() {
        let all = parse(&[]).storage.enabled();
        assert!(all.instance_volume_autoscaler);
        assert!(all.persistent_volume_claim_autoscaler);
        assert!(all.unused_volume_scan);
        let enabled = parse(&[
            "--controllers",
            "instance-volume-autoscaler,unused-volume-scan",
        ])
        .storage
        .enabled();
        assert!(enabled.instance_volume_autoscaler);
        assert!(enabled.unused_volume_scan);
        assert!(!enabled.persistent_volume_claim_autoscaler);
        let node = [
            "system-configuration-storage",
            "--controllers",
            "node-configuration",
        ];
        assert!(StorageCli::try_parse_from(node).is_err());
    }

    #[test]
    fn required_flags_are_checked() {
        assert_eq!(check(&[]), Ok(()));
        let elected = ["--leader-election", "true"];
        assert_eq!(check(&elected), Err(Error::Namespace));
        let placed = [&elected[..], &["--namespace", "kube-system"]].concat();
        assert_eq!(check(&placed), Ok(()));
    }

    #[test]
    fn subcommands_parse_without_controller_flags() {
        let cli = parse(&["validate", "--config", "c.yaml"]);
        assert!(matches!(cli.command, Some(Command::Validate)));
        assert_eq!(cli.storage.config, PathBuf::from("c.yaml"));
        let cli = parse(&["unused", "--all"]);
        assert!(matches!(cli.command, Some(Command::Unused { all: true })));
        assert_eq!(cli.storage.config, PathBuf::from(DEFAULT_CONFIG_FILE));
    }
}
