//! The system-configuration-agent image: the agent the node controller runs on every targeted node.

mod app;
mod cli;
mod hostfs;
mod metrics;
mod reconcile;
mod rules;
mod script;

use system_configuration_common::boot::Build;

const BUILD: Build = Build {
    name: env!("CARGO_PKG_NAME"),
    version: env!("CARGO_PKG_VERSION"),
    commit: env!("BUILD_COMMIT"),
    build_date: env!("BUILD_DATE"),
    rustc_version: env!("BUILD_RUSTC_VERSION"),
};

#[tokio::main(worker_threads = 2)]
async fn main() {
    app::start().await;
}
