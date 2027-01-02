use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The nearest directory above each file that satisfies `matches`, relative to `root`.
pub fn owners(
    root: &Path,
    files: &[PathBuf],
    matches: impl Fn(&Path) -> bool,
) -> BTreeSet<PathBuf> {
    files
        .iter()
        .filter_map(|file| {
            let file = file.strip_prefix(root).unwrap_or(file);
            file.ancestors()
                .skip(1)
                .find(|dir| matches(&root.join(dir)))
                .map(Path::to_path_buf)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::write;

    #[test]
    fn nearest_directory_wins_and_repeats_collapse() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            &[("a/Cargo.toml", ""), ("a/crates/b/Cargo.toml", "")],
        );
        let files = [
            PathBuf::from("a/src/main.rs"),
            dir.path().join("a/src/lib.rs"),
            PathBuf::from("a/crates/b/src/deleted.rs"),
            PathBuf::from("other/file.rs"),
        ];
        let found = owners(dir.path(), &files, |dir| dir.join("Cargo.toml").is_file());
        assert_eq!(
            found.into_iter().collect::<Vec<_>>(),
            [PathBuf::from("a"), PathBuf::from("a/crates/b")]
        );
    }
}
