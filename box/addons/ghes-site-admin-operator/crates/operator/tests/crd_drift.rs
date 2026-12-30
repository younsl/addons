//! Fails when a chart CRD no longer matches the Rust types it is generated
//! from. Fix with `make crd`.

use std::path::Path;

use ghes_site_admin_operator::crd::chart::{CHART_CRD_DIR, render};

#[test]
fn chart_crds_match_the_rust_types() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(CHART_CRD_DIR);
    for (file, content) in render() {
        let path = dir.join(&file);
        let on_disk = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        assert!(
            on_disk == content,
            "{CHART_CRD_DIR}/{file} is out of date, run `make crd`"
        );
    }
}
