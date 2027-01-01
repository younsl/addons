use std::path::Path;

use anyhow::{Context as _, Result};
use system_configuration_crdgen::templates;

fn main() -> Result<()> {
    for (relative, content) in templates() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(&relative);
        std::fs::write(&path, content).with_context(|| format!("write {}", path.display()))?;
        eprintln!("wrote {relative}");
    }
    Ok(())
}
