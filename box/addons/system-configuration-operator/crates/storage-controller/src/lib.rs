//! The system-configuration-storage image: the storage controllers.

// Every module but the entry points is private, and the guards are held for a few instructions.
#![allow(
    clippy::redundant_pub_crate,
    clippy::significant_drop_tightening,
    clippy::significant_drop_in_scrutinee
)]

mod alertmanager;
mod annotations;
mod app;
pub mod autoscaler;
#[cfg(test)]
mod aws_emulator;
mod awsx;
mod cli;
mod commands;
mod config;
mod controller;
mod daemon;
mod grafana;
mod humanize;
mod k8s;
mod observability;
#[cfg(test)]
mod post_quantum;
mod promql;
mod pvscan;
mod recstore;
mod scripts;
mod sinks;
mod throughput;

pub use app::start;

use system_configuration_common::boot::Build;

const BUILD: Build = Build {
    name: env!("CARGO_PKG_NAME"),
    version: env!("CARGO_PKG_VERSION"),
    commit: env!("BUILD_COMMIT"),
    build_date: env!("BUILD_DATE"),
    rustc_version: env!("BUILD_RUSTC_VERSION"),
};
