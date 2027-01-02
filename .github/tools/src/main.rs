mod audit;
mod cargo_changed;
mod clean;
mod cli;
mod detect;
mod error;
mod ghcr;
mod git;
mod paths;
mod process;

use std::process::ExitCode;

use clap::Parser;

use crate::cli::{Cli, Command};
use crate::error::Result;

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if std::env::var_os("GITHUB_ACTIONS").is_some() {
                println!("::error::{}", error.to_string().replace('\n', "%0A"));
            } else {
                eprintln!("error: {error}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    let root = git::root()?;
    match cli.command {
        Command::DetectRust(args) => detect::run(&root, &args, detect::rust::detect),
        Command::DetectCharts(args) => detect::run(&root, &args, detect::charts::detect),
        Command::DetectContainers(args) => detect::run(&root, &args, detect::containers::detect),
        Command::Audit { files } => audit::run(&root, &files),
        Command::CargoChanged { check, files } => cargo_changed::run(&root, check, &files),
        Command::Clean(options) => clean::run(&root, options),
    }
}
