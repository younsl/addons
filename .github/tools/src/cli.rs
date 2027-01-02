use std::path::PathBuf;

use clap::builder::FalseyValueParser;
use clap::{ArgAction, Args, Parser, Subcommand};

use crate::cargo_changed::Check;

#[derive(Debug, Parser)]
#[command(about, version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Pick the Rust scratch-container projects to release
    DetectRust(DetectArgs),
    /// Pick the Helm charts to release
    DetectCharts(DetectArgs),
    /// Pick the Dockerfile-built container images to release
    DetectContainers(DetectArgs),
    /// Fail when a dependency lockfile holds a known vulnerability
    Audit {
        /// Audit only the lockfiles that own these files, every lockfile when empty
        files: Vec<PathBuf>,
    },
    /// Run a cargo check in every crate that owns one of the files
    CargoChanged {
        #[arg(value_enum)]
        check: Check,
        files: Vec<PathBuf>,
    },
    /// Report build artifacts and caches, and delete them with --yes
    Clean(CleanOptions),
}

#[derive(Debug, Args)]
pub struct DetectArgs {
    /// GitHub event that started the workflow
    #[arg(long, env = "EVENT_NAME")]
    pub event_name: String,
    /// Commit a push started from
    #[arg(long, env = "PUSH_BEFORE", default_value = "")]
    pub push_before: String,
    #[arg(long, env = "GITHUB_SHA")]
    pub sha: String,
    /// Release only this name, every candidate when empty
    #[arg(long, env = "SELECTED", default_value = "")]
    pub selected: String,
    /// Release a version that is already published
    #[arg(long, env = "FORCE", action = ArgAction::SetTrue, value_parser = FalseyValueParser::new())]
    pub force: bool,
    /// File the job outputs are appended to
    #[arg(long, env = "GITHUB_OUTPUT")]
    pub output: PathBuf,
    #[arg(long, env = "REGISTRY", default_value = "ghcr.io")]
    pub registry: String,
    #[arg(long, env = "GITHUB_ACTOR")]
    pub actor: String,
    #[arg(long, env = "GH_TOKEN", hide_env_values = true)]
    pub token: String,
}

#[derive(Debug, Clone, Copy, Default, Args)]
pub struct CleanOptions {
    /// Delete instead of only reporting
    #[arg(long, short)]
    pub yes: bool,
    /// Include `node_modules` and frontend dist directories
    #[arg(long)]
    pub node: bool,
    /// Skip the caches shared with other projects
    #[arg(long)]
    pub local_only: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn clean_is_a_dry_run_by_default() {
        let Command::Clean(options) = Cli::parse_from(["repo-tools", "clean"]).command else {
            panic!("expected clean");
        };
        assert!(!options.yes && !options.node && !options.local_only);
    }
}
