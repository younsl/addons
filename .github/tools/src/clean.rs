use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::cli::CleanOptions;
use crate::error::{Error, Result};
use crate::process;

struct Cleaner {
    delete: bool,
    total_kb: u64,
}

#[derive(Default)]
struct Found {
    targets: Vec<PathBuf>,
    zig: Vec<PathBuf>,
    node: Vec<PathBuf>,
}

pub fn run(root: &Path, options: CleanOptions) -> Result<()> {
    let mut found = Found::default();
    search(root, &mut found)?;
    let mut cleaner = Cleaner {
        delete: options.yes,
        total_kb: 0,
    };

    cleaner.section("Rust: cargo target directories", root, "", &found.targets)?;
    cleaner.section(
        "Zig cache (cargo-zigbuild cross builds)",
        root,
        "",
        &found.zig,
    )?;
    if options.node {
        cleaner.section("Node: node_modules and dist", root, "", &found.node)?;
        println!("  (reinstall frontend packages with npm or pnpm before the next build)");
    }
    if !options.local_only {
        let home = std::env::home_dir().ok_or(Error::NoHome)?;
        let caches = [
            "Library/Caches/go-build",
            ".cache/go-build",
            ".cache/zig",
            ".cargo/registry/cache",
            ".cargo/registry/src",
            ".cargo/git/checkouts",
        ]
        .map(|cache| home.join(cache));
        cleaner.section(
            "Global caches (shared with every project on this machine)",
            &home,
            "~/",
            &caches,
        )?;
        cleaner.go_modules(&home)?;
    }

    let total = human(cleaner.total_kb);
    if options.yes {
        println!("\nReclaimed: {total}\n");
    } else {
        println!("\nReclaimable: {total}  (dry run, re-run with --yes to delete)\n");
    }
    // On macOS `df /` reports the read-only system volume.
    let data = Path::new("/System/Volumes/Data");
    let volume = if data.is_dir() { data } else { Path::new("/") };
    process::succeeds(Command::new("df").arg("-h").arg(volume))?;
    Ok(())
}

/// Build output only counts next to the manifest that regenerates it. Released binaries
/// are committed under `box/cli/<name>/dist`, so a bare `dist` is never a match.
fn search(dir: &Path, found: &mut Found) -> Result<()> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(Error::io(dir))?
        .filter_map(std::result::Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        match name.as_ref() {
            ".git" => {}
            "target" if dir.join("Cargo.toml").is_file() => found.targets.push(path),
            ".zig-cache" => found.zig.push(path),
            "node_modules" => found.node.push(path),
            "dist" if dir.join("package.json").is_file() => found.node.push(path),
            _ => search(&path, found)?,
        }
    }
    Ok(())
}

impl Cleaner {
    fn section(&mut self, title: &str, base: &Path, prefix: &str, paths: &[PathBuf]) -> Result<()> {
        println!("\n== {title} ==");
        for path in paths {
            let label = path.strip_prefix(base).unwrap_or(path).display();
            if self.report(path, &format!("{prefix}{label}"))? && self.delete {
                fs::remove_dir_all(path).map_err(Error::io(path))?;
            }
        }
        Ok(())
    }

    /// Adds the size to the total and returns whether there is anything to delete.
    fn report(&mut self, path: &Path, label: &str) -> Result<bool> {
        let kb = size_kb(path)?;
        if kb == 0 {
            return Ok(false);
        }
        self.total_kb += kb;
        println!("  {:>8}  {label}", human(kb));
        Ok(true)
    }

    /// The module cache is stored read-only, so only `go clean` removes it cleanly.
    fn go_modules(&mut self, home: &Path) -> Result<()> {
        let configured = process::stdout(Command::new("go").args(["env", "GOMODCACHE"])).ok();
        let path = configured
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map_or_else(|| home.join("go/pkg/mod"), PathBuf::from);
        if !self.report(&path, &format!("{} (go clean -modcache)", path.display()))? || !self.delete
        {
            return Ok(());
        }
        if configured.is_some() {
            process::stdout(Command::new("go").args(["clean", "-modcache"]))?;
        } else {
            process::stdout(Command::new("chmod").args(["-R", "u+w"]).arg(&path))?;
            fs::remove_dir_all(&path).map_err(Error::io(path))?;
        }
        Ok(())
    }
}

/// `du` counts a hard link once, and cargo links most of its output twice.
fn size_kb(path: &Path) -> Result<u64> {
    if !path.exists() {
        return Ok(0);
    }
    let output = process::capture(Command::new("du").arg("-sk").arg(path))?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .next()
        .and_then(|size| size.parse().ok())
        .unwrap_or(0))
}

fn human(kb: u64) -> String {
    const UNITS: [&str; 3] = ["K", "M", "G"];
    let (mut unit, mut scale) = (0, 1);
    while kb / scale >= 1024 && unit + 1 < UNITS.len() {
        scale *= 1024;
        unit += 1;
    }
    let tenths = (kb * 10 + scale / 2) / scale;
    format!("{}.{}{}", tenths / 10, tenths % 10, UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::write;
    use tempfile::TempDir;

    fn tree() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            &[
                ("a/Cargo.toml", ""),
                ("a/target/debug/a", "x"),
                ("a/.zig-cache/o", "x"),
                ("docs/target/page", "x"),
                ("cli/Cargo.toml", ""),
                ("cli/dist/1.0.0/cli.tar.gz", "x"),
                ("web/package.json", ""),
                ("web/dist/index.js", "x"),
                ("web/node_modules/m/target/x", "x"),
            ],
        );
        dir
    }

    fn exists(dir: &TempDir, path: &str) -> bool {
        dir.path().join(path).exists()
    }

    #[test]
    fn dry_run_deletes_nothing() {
        let dir = tree();
        let options = CleanOptions {
            node: true,
            local_only: true,
            yes: false,
        };
        run(dir.path(), options).unwrap();
        assert!(exists(&dir, "a/target") && exists(&dir, "web/node_modules"));
    }

    #[test]
    fn only_regenerable_directories_are_deleted() {
        let dir = tree();
        let mut options = CleanOptions {
            node: false,
            local_only: true,
            yes: true,
        };
        run(dir.path(), options).unwrap();
        assert!(!exists(&dir, "a/target") && !exists(&dir, "a/.zig-cache"));
        assert!(exists(&dir, "web/dist") && exists(&dir, "docs/target/page"));
        options.node = true;
        run(dir.path(), options).unwrap();
        assert!(!exists(&dir, "web/dist") && !exists(&dir, "web/node_modules"));
        assert!(exists(&dir, "cli/dist/1.0.0/cli.tar.gz"));
    }

    #[test]
    fn sizes_are_rounded_to_one_decimal() {
        assert_eq!(human(12), "12.0K");
        assert_eq!(human(1536), "1.5M");
        assert_eq!(human(1023 * 1024 + 1000), "1024.0M");
        assert_eq!(human(3 * 1024 * 1024 * 1024), "3072.0G");
    }
}
