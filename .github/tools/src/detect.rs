pub mod charts;
pub mod containers;
pub mod rust;

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use serde::Serialize;

use crate::cli::DetectArgs;
use crate::error::{Error, Result};
use crate::ghcr::{Ghcr, Registry};
use crate::git;

pub type Outputs = Vec<(&'static str, String)>;

pub struct Context<'a> {
    pub root: &'a Path,
    /// Files a push changed, `None` for a manual run.
    pub changed: Option<Vec<String>>,
    pub selected: Option<&'a str>,
    pub force: bool,
    pub registry: &'a dyn Registry,
}

#[derive(Serialize)]
struct Matrix<'a, T> {
    include: &'a [T],
}

pub fn run(root: &Path, args: &DetectArgs, detect: fn(&Context) -> Result<Outputs>) -> Result<()> {
    let changed = if args.event_name == "push" {
        let files = git::pushed_files(root, &args.push_before, &args.sha)?;
        println!("Changed files:\n{}", files.join("\n"));
        Some(files)
    } else {
        None
    };
    let registry = Ghcr {
        host: &args.registry,
        actor: &args.actor,
        token: &args.token,
    };
    let outputs = detect(&Context {
        root,
        changed,
        selected: Some(args.selected.as_str()).filter(|name| !name.is_empty()),
        force: args.force,
        registry: &registry,
    })?;
    write_outputs(&args.output, &outputs)
}

fn write_outputs(path: &Path, outputs: &Outputs) -> Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(Error::io(path))?;
    for (key, value) in outputs {
        println!("{key}: {value}");
        writeln!(file, "{key}={value}").map_err(Error::io(path))?;
    }
    Ok(())
}

impl Context<'_> {
    /// A push releases only what it touched, a manual run everything it selects.
    fn is_candidate(&self, file: &str) -> bool {
        self.changed
            .as_ref()
            .is_none_or(|changed| changed.iter().any(|path| path == file))
    }

    fn should_release(&self, image: &str, version: &str) -> Result<bool> {
        let published = self.registry.has_tag(&format!("younsl/{image}"), version)?;
        let (release, note) = match (published, self.force) {
            (true, false) => (false, "✅ already published, skip"),
            (true, true) => (true, "♻️ already published, forced, the tag is overwritten"),
            (false, _) => (true, "🆕 not published yet, will release"),
        };
        println!("{image}:{version} {note}");
        Ok(release)
    }

    fn require_match(&self, matched: bool) -> Result<()> {
        match self.selected {
            Some(name) if !matched => Err(Error::UnknownSelection(name.to_owned())),
            _ => Ok(()),
        }
    }
}

fn matrix<T: Serialize>(include: &[T]) -> Result<String> {
    serde_json::to_string(&Matrix { include }).map_err(Error::json("matrix"))
}

/// The `org.opencontainers.image.version` label of a Dockerfile.
fn image_version(root: &Path, dockerfile: &str) -> Result<String> {
    const LABEL: &str = "org.opencontainers.image.version";
    let path = root.join(dockerfile);
    let content = std::fs::read_to_string(&path).map_err(Error::io(path))?;
    content
        .lines()
        .filter_map(|line| line.split_once(LABEL)?.1.strip_prefix("=\""))
        .filter_map(|rest| rest.split_once('"'))
        .map(|(version, _)| version.to_owned())
        .find(|version| !version.is_empty())
        .ok_or_else(|| Error::MissingField {
            field: LABEL,
            file: dockerfile.to_owned(),
        })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::git::tests::write;
    use std::collections::HashMap;

    pub struct Published(pub &'static [(&'static str, &'static str)]);

    impl Registry for Published {
        fn has_tag(&self, image: &str, tag: &str) -> Result<bool> {
            Ok(self.0.contains(&(image, tag)))
        }
    }

    pub struct Unreachable;

    impl Registry for Unreachable {
        fn has_tag(&self, image: &str, _: &str) -> Result<bool> {
            Err(Error::Lookup {
                image: image.to_owned(),
                status: "500".to_owned(),
            })
        }
    }

    pub const fn manual<'a>(root: &'a Path, registry: &'a dyn Registry) -> Context<'a> {
        Context {
            root,
            changed: None,
            selected: None,
            force: false,
            registry,
        }
    }

    pub fn json(outputs: &Outputs, key: &str) -> serde_json::Value {
        let values: HashMap<_, _> = outputs.iter().cloned().collect();
        serde_json::from_str(&values[key]).unwrap()
    }

    #[test]
    fn version_label_is_read_from_any_label_position() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            &[
                (
                    "a",
                    "FROM scratch\nLABEL x=\"1\" \\\n  org.opencontainers.image.version=\"1.2.3\" \\\n",
                ),
                ("b", "LABEL org.opencontainers.image.version=\"\"\n"),
            ],
        );
        assert_eq!(image_version(dir.path(), "a").unwrap(), "1.2.3");
        assert!(matches!(
            image_version(dir.path(), "b"),
            Err(Error::MissingField { .. })
        ));
        assert!(matches!(
            image_version(dir.path(), "c"),
            Err(Error::Io { .. })
        ));
    }

    #[test]
    fn outputs_are_appended() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out");
        write_outputs(&path, &vec![("a", "1".to_owned())]).unwrap();
        write_outputs(&path, &vec![("b", "2".to_owned())]).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "a=1\nb=2\n");
    }

    #[test]
    fn force_releases_a_published_version() {
        let registry = Published(&[("younsl/a", "1")]);
        let mut context = manual(Path::new("."), &registry);
        assert!(!context.should_release("a", "1").unwrap());
        assert!(context.should_release("a", "2").unwrap());
        context.force = true;
        assert!(context.should_release("a", "1").unwrap());
    }
}
