use clap::{Args, Parser};
use system_configuration_common::boot::CommonArgs;
use system_configuration_common::leader::LeaderArgs;

#[derive(Parser, Debug)]
#[command(
    name = "system-configuration-operator",
    version,
    about = "Keeps the OS configuration of EKS managed node group nodes in line with NodeConfiguration custom resources"
)]
pub struct ControllerCli {
    #[command(flatten)]
    pub common: CommonArgs,

    #[command(flatten)]
    pub leader: LeaderArgs,

    #[command(flatten)]
    pub controller: ControllerArgs,
}

#[derive(Args, Debug, Clone)]
pub struct ControllerArgs {
    /// Namespace of this pod, which holds the `Lease`, the agent `DaemonSet`,
    /// and its template.
    #[arg(long, env = "POD_NAMESPACE")]
    pub namespace: String,

    /// Name of the `ConfigMap` that holds the agent `DaemonSet` template.
    #[arg(long, env = "AGENT_TEMPLATE")]
    pub agent_template: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory as _;

    fn parse(flags: &[&str]) -> Result<ControllerCli, clap::Error> {
        let line = std::iter::once("system-configuration-operator").chain(flags.iter().copied());
        ControllerCli::try_parse_from(line)
    }

    #[test]
    fn definition_is_valid() {
        ControllerCli::command().debug_assert();
    }

    #[test]
    fn controller_flags_parse() {
        let cli = parse(&[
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
        assert_eq!(cli.controller.namespace, "kube-system");
        assert_eq!(cli.controller.agent_template, "agent-template");
        assert!(!cli.leader.leader_election);
    }

    #[test]
    fn the_namespace_and_the_agent_template_are_required() {
        assert!(parse(&["--namespace", "kube-system"]).is_err());
        assert!(parse(&["--agent-template", "agent-template"]).is_err());
    }
}
