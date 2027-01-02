mod report;

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{Error, Result};
use crate::{git, paths, process};

const LOCKFILES: [&str; 3] = ["Cargo.lock", "package-lock.json", "pnpm-lock.yaml"];
const SCOPES: [&str; 3] = [".github/tools", "box/addons", "box/cli"];

pub fn run(root: &Path, files: &[PathBuf]) -> Result<()> {
    let dirs = if files.is_empty() {
        all(root)?
    } else {
        paths::owners(root, files, |dir| {
            LOCKFILES.iter().any(|name| dir.join(name).is_file())
        })
    };

    let mut vulnerable = Vec::new();
    let mut fetched = false;
    for dir in dirs {
        let path = root.join(&dir);
        for lockfile in LOCKFILES {
            if !path.join(lockfile).is_file() {
                continue;
            }
            let passed = match lockfile {
                "Cargo.lock" => {
                    announce(&dir, "cargo audit");
                    let findings = cargo_audit(&path, fetched)?;
                    fetched = true;
                    print_findings(&findings)
                }
                "package-lock.json" => {
                    announce(&dir, "npm audit");
                    print_findings(&npm_audit(&path)?)
                }
                _ => {
                    announce(&dir, "pnpm audit");
                    process::succeeds(Command::new("pnpm").arg("audit").current_dir(&path))?
                }
            };
            if !passed {
                vulnerable.push(dir.join(lockfile).display().to_string());
            }
        }
    }
    if vulnerable.is_empty() {
        Ok(())
    } else {
        Err(Error::Vulnerable(vulnerable))
    }
}

fn all(root: &Path) -> Result<BTreeSet<PathBuf>> {
    let pathspecs: Vec<String> = SCOPES
        .iter()
        .flat_map(|scope| LOCKFILES.map(|name| format!(":(glob){scope}/**/{name}")))
        .collect();
    let pathspecs: Vec<&str> = pathspecs.iter().map(String::as_str).collect();
    Ok(git::files(root, &pathspecs)?
        .iter()
        .filter_map(|file| Path::new(file).parent())
        .map(Path::to_path_buf)
        .collect())
}

fn announce(dir: &Path, tool: &str) {
    println!("==> {}: {tool}", dir.display());
}

fn print_findings(findings: &[String]) -> bool {
    for finding in findings {
        println!("{finding}");
    }
    findings.is_empty()
}

fn cargo_audit(dir: &Path, fetched: bool) -> Result<Vec<String>> {
    let mut command = process::cargo();
    command.args(["audit", "--json"]).current_dir(dir);
    if fetched {
        command.arg("--no-fetch");
    }
    let output = process::capture(&mut command)?;
    report::cargo(&String::from_utf8_lossy(&output.stdout)).ok_or_else(|| {
        Error::NoReport(
            "cargo audit",
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        )
    })
}

fn npm_audit(dir: &Path) -> Result<Vec<String>> {
    let output = process::capture(
        Command::new("npm")
            .args(["audit", "--json"])
            .current_dir(dir),
    )?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    report::npm(&stdout, &npm_ignored(dir)?)
        .ok_or_else(|| Error::NoReport("npm audit", stdout.trim().to_owned()))
}

/// npm audit has no ignore list of its own, so `.npm-audit-ignore` holds one GHSA ID per line.
fn npm_ignored(dir: &Path) -> Result<HashSet<String>> {
    let path = dir.join(".npm-audit-ignore");
    match fs::read_to_string(&path) {
        Ok(content) => Ok(content
            .lines()
            .filter_map(|line| line.split('#').next())
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .collect()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(HashSet::new()),
        Err(error) => Err(Error::io(path)(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::repository;

    #[test]
    fn every_scope_is_searched_for_lockfiles() {
        let repo = repository(&[
            (".gitignore", "node_modules/\n"),
            (".github/tools/Cargo.lock", ""),
            ("box/addons/a/Cargo.lock", ""),
            ("box/addons/a/web/package-lock.json", ""),
            ("box/addons/a/web/node_modules/x/package-lock.json", ""),
            ("box/cli/b/pnpm-lock.yaml", ""),
            ("box/skills/c/Cargo.lock", ""),
        ]);
        let found: Vec<_> = all(repo.path()).unwrap().into_iter().collect();
        let expected = [
            ".github/tools",
            "box/addons/a",
            "box/addons/a/web",
            "box/cli/b",
        ];
        assert_eq!(found, expected.map(PathBuf::from));
    }

    #[test]
    fn files_without_a_lockfile_audit_nothing() {
        let repo = repository(&[("docs/a.md", "")]);
        run(repo.path(), &[PathBuf::from("docs/a.md")]).unwrap();
    }

    #[test]
    fn ignore_list_drops_comments() {
        let repo = repository(&[(".npm-audit-ignore", "# why\nGHSA-a # note\n\n GHSA-b\n")]);
        let ignored = npm_ignored(repo.path()).unwrap();
        assert_eq!(
            ignored,
            HashSet::from(["GHSA-a".to_owned(), "GHSA-b".to_owned()])
        );
        assert!(npm_ignored(&repo.path().join("none")).unwrap().is_empty());
    }
}
