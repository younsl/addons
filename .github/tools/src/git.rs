use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::Result;
use crate::process;

fn git(root: &Path) -> Command {
    let mut command = Command::new("git");
    command.current_dir(root);
    command
}

pub fn root() -> Result<PathBuf> {
    let top = process::stdout(Command::new("git").args(["rev-parse", "--show-toplevel"]))?;
    Ok(PathBuf::from(top.trim_end()))
}

/// Existing files matching the pathspecs, sorted, with ignored ones left out.
pub fn files(root: &Path, pathspecs: &[&str]) -> Result<Vec<String>> {
    let listed = process::stdout(
        git(root)
            .args([
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
                "--",
            ])
            .args(pathspecs),
    )?;
    let mut files: Vec<String> = listed
        .split('\0')
        .filter(|file| !file.is_empty() && root.join(file).is_file())
        .map(str::to_owned)
        .collect();
    files.sort();
    files.dedup();
    Ok(files)
}

/// Files the whole push changed, not just its tip commit, so the checkout needs full history.
pub fn pushed_files(root: &Path, before: &str, sha: &str) -> Result<Vec<String>> {
    let base = if is_known_commit(root, before)? {
        before.to_owned()
    } else {
        format!("{sha}~1")
    };
    let changed = process::stdout(git(root).args(["diff", "--name-only", "-z", &base, sha]))?;
    Ok(changed
        .split('\0')
        .filter(|file| !file.is_empty())
        .map(str::to_owned)
        .collect())
}

/// False for the zero commit of a new branch and for one a force push dropped.
fn is_known_commit(root: &Path, commit: &str) -> Result<bool> {
    if commit.is_empty() || commit.bytes().all(|byte| byte == b'0') {
        return Ok(false);
    }
    let object = format!("{commit}^{{commit}}");
    let output = process::capture(git(root).args(["cat-file", "-e", &object]))?;
    Ok(output.status.success())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    pub fn repository(files: &[(&str, &str)]) -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        run(dir.path(), &["init", "-q"]);
        write(dir.path(), files);
        dir
    }

    pub fn write(root: &Path, files: &[(&str, &str)]) {
        for (path, content) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }

    fn run(root: &Path, args: &[&str]) -> String {
        let mut command = git(root);
        for key in ["GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE"] {
            command.env_remove(key);
        }
        process::stdout(command.args(args))
            .unwrap()
            .trim()
            .to_owned()
    }

    fn commit(root: &Path, file: &str) -> String {
        write(root, &[(file, file)]);
        run(root, &["add", file]);
        let identity = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
        let options = [
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ];
        let mut args = identity.to_vec();
        args.extend(options);
        args.extend(["commit", "-q", "-m", file]);
        run(root, &args);
        run(root, &["rev-parse", "HEAD"])
    }

    #[test]
    fn push_covers_every_commit_since_before() {
        let repo = repository(&[]);
        let first = commit(repo.path(), "a");
        commit(repo.path(), "b");
        let last = commit(repo.path(), "c");
        assert_eq!(
            pushed_files(repo.path(), &first, &last).unwrap(),
            ["b", "c"]
        );
    }

    #[test]
    fn unknown_before_falls_back_to_the_tip_commit() {
        let repo = repository(&[]);
        commit(repo.path(), "a");
        commit(repo.path(), "b");
        let last = commit(repo.path(), "c");
        for before in ["", &"0".repeat(40), &"1".repeat(40)] {
            assert_eq!(pushed_files(repo.path(), before, &last).unwrap(), ["c"]);
        }
    }

    #[test]
    fn listing_skips_ignored_and_deleted_files() {
        let repo = repository(&[
            (".gitignore", "target/\n"),
            ("box/a/Cargo.lock", ""),
            ("box/a/target/Cargo.lock", ""),
        ]);
        commit(repo.path(), "box/b/Cargo.lock");
        fs::remove_file(repo.path().join("box/b/Cargo.lock")).unwrap();
        let found = files(repo.path(), &[":(glob)box/**/Cargo.lock"]).unwrap();
        assert_eq!(found, ["box/a/Cargo.lock"]);
    }
}
