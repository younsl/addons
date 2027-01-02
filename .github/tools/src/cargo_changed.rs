use std::fs;
use std::path::{Path, PathBuf};

use clap::ValueEnum;

use crate::error::{Error, Result};
use crate::{paths, process};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Check {
    Fmt,
    Clippy,
    Test,
}

impl Check {
    const fn args(self) -> &'static [&'static str] {
        match self {
            Self::Fmt => &["fmt", "--", "--check"],
            Self::Clippy => &["clippy", "--", "-D", "warnings"],
            Self::Test => &["test"],
        }
    }
}

pub fn run(root: &Path, check: Check, files: &[PathBuf]) -> Result<()> {
    let crates = paths::owners(root, files, |dir| dir.join("Cargo.toml").is_file());
    for dir in crates {
        let label = dir.display();
        let command = check.args().join(" ");
        if check != Check::Fmt && !builds_on_host(&root.join(&dir))? {
            println!("==> {label}: skip cargo {command} (host-build = false)");
            continue;
        }
        println!("==> {label}: cargo {command}");
        // The working directory, not --manifest-path, is where rustup looks for rust-toolchain.toml.
        let passed = process::succeeds(
            process::cargo()
                .args(check.args())
                .current_dir(root.join(&dir)),
        )?;
        if !passed {
            return Err(Error::Command {
                program: format!("cargo {command}"),
                detail: label.to_string(),
            });
        }
    }
    Ok(())
}

/// False for crates that only build for another target (eBPF), which their own build lints.
fn builds_on_host(dir: &Path) -> Result<bool> {
    let manifest = dir.join("Cargo.toml");
    let content = fs::read_to_string(&manifest).map_err(Error::io(manifest))?;
    Ok(!content
        .lines()
        .any(|line| line.starts_with("host-build = false")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::write;

    const MANIFEST: &str = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";

    #[test]
    fn formatting_is_checked_in_the_owning_crate() {
        let dir = tempfile::tempdir().unwrap();
        let files = [PathBuf::from("a/src/lib.rs")];
        write(
            dir.path(),
            &[
                ("a/Cargo.toml", MANIFEST),
                ("a/src/lib.rs", "pub fn a() {}\n"),
            ],
        );
        run(dir.path(), Check::Fmt, &files).unwrap();
        write(dir.path(), &[("a/src/lib.rs", "pub fn  a() {}\n")]);
        let error = run(dir.path(), Check::Fmt, &files).unwrap_err();
        assert_eq!(error.to_string(), "cargo fmt -- --check failed: a");
    }

    #[test]
    fn foreign_target_crates_are_only_formatted() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = format!("{MANIFEST}[package.metadata.repo]\nhost-build = false\n");
        write(
            dir.path(),
            &[("a/Cargo.toml", &manifest), ("a/src/lib.rs", "broken\n")],
        );
        let files = [PathBuf::from("a/src/lib.rs")];
        run(dir.path(), Check::Clippy, &files).unwrap();
        run(dir.path(), Check::Test, &files).unwrap();
        assert!(run(dir.path(), Check::Fmt, &files).is_err());
    }
}
