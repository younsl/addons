//! Manages GitHub Enterprise Server teams and organization roles from
//! `Team` and `Organization` custom resources.

mod app;
mod cli;
mod controller;
pub mod crd;
mod github;
mod membership;
mod preflight;
mod sync;
mod telemetry;

pub use app::start;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const COMMIT: &str = env!("BUILD_COMMIT");
const BUILD_DATE: &str = env!("BUILD_DATE");
const RUSTC_VERSION: &str = env!("BUILD_RUSTC_VERSION");
const ARCH: &str = env!("BUILD_ARCH");

fn install_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}
