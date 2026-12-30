use std::path::Path;

fn main() {
    for asset in ["web/dist/app.js", "web/dist/app.css"] {
        println!("cargo:rerun-if-changed={asset}");
        assert!(
            Path::new(asset).exists(),
            "{asset} is missing, build the console with `make web`"
        );
    }
}
