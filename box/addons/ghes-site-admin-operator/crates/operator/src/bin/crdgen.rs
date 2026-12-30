//! Writes the CRDs into the Helm chart (`make crd`). A build tool, never
//! shipped in the image.

use std::path::Path;

use anyhow::{Context as _, Result};
use ghes_site_admin_operator::crd::chart::{CHART_CRD_DIR, render};

fn main() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(CHART_CRD_DIR);
    for (file, content) in render() {
        let path = dir.join(&file);
        std::fs::write(&path, content).with_context(|| format!("write {}", path.display()))?;
        eprintln!("wrote {CHART_CRD_DIR}/{file}");
    }
    Ok(())
}
