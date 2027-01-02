use std::fs;
use std::path::Path;

use serde::Serialize;

use super::{Context, Outputs, image_version, matrix};
use crate::error::{Error, Result};

/// Images versioned by directory: `box/addons/<project>/<directory>/Dockerfile`.
const PROJECTS: [&str; 1] = ["jenkins-inbound-agent"];
const RUNNERS: [(&str, &str); 2] = [("amd64", "ubuntu-26.04"), ("arm64", "ubuntu-26.04-arm")];

#[derive(Serialize)]
struct Release {
    project: &'static str,
    directory: String,
    base_dir: String,
    image: String,
    version: String,
}

#[derive(Serialize)]
struct Build<'a> {
    #[serde(flatten)]
    image: &'a Release,
    arch: &'static str,
    runner: &'static str,
}

pub fn detect(context: &Context) -> Result<Outputs> {
    let mut releases = Vec::new();
    let mut matched = false;
    for project in PROJECTS {
        for directory in directories(&context.root.join("box/addons").join(project))? {
            let base_dir = format!("box/addons/{project}/{directory}");
            let dockerfile = format!("{base_dir}/Dockerfile");
            if context.selected.is_some_and(|name| name != directory)
                || !context.root.join(&dockerfile).is_file()
                || !context.is_candidate(&dockerfile)
            {
                continue;
            }
            matched = true;
            let version = image_version(context.root, &dockerfile)?;
            if context.should_release(project, &version)? {
                releases.push(Release {
                    project,
                    directory,
                    base_dir,
                    image: format!("younsl/{project}"),
                    version,
                });
            }
        }
    }
    context.require_match(matched)?;

    let builds: Vec<Build> = releases
        .iter()
        .flat_map(|image| {
            RUNNERS.map(|(arch, runner)| Build {
                image,
                arch,
                runner,
            })
        })
        .collect();
    Ok(vec![
        ("has_releases", (!releases.is_empty()).to_string()),
        ("build_matrix", matrix(&builds)?),
        ("manifest_matrix", matrix(&releases)?),
    ])
}

fn directories(path: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(path).map_err(Error::io(path))? {
        let entry = entry.map_err(Error::io(path))?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::tests::{Published, Unreachable, json, manual};
    use crate::git::tests::write;
    use tempfile::TempDir;

    fn images() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        let base = "box/addons/jenkins-inbound-agent";
        write(
            dir.path(),
            &[
                (&format!("{base}/README.md"), ""),
                (
                    &format!("{base}/2.1/Dockerfile"),
                    "LABEL org.opencontainers.image.version=\"2.1-1\"",
                ),
                (
                    &format!("{base}/2.2/Dockerfile"),
                    "LABEL org.opencontainers.image.version=\"2.2-1\"",
                ),
            ],
        );
        dir
    }

    #[test]
    fn each_image_builds_on_both_architectures() {
        let dir = images();
        let registry = Published(&[("younsl/jenkins-inbound-agent", "2.1-1")]);
        let outputs = detect(&manual(dir.path(), &registry)).unwrap();
        assert_eq!(outputs[0].1, "true");
        assert_eq!(
            outputs[1].1,
            concat!(
                r#"{"include":[{"project":"jenkins-inbound-agent","directory":"2.2","base_dir":"box/addons/jenkins-inbound-agent/2.2","image":"younsl/jenkins-inbound-agent","version":"2.2-1","arch":"amd64","runner":"ubuntu-26.04"},"#,
                r#"{"project":"jenkins-inbound-agent","directory":"2.2","base_dir":"box/addons/jenkins-inbound-agent/2.2","image":"younsl/jenkins-inbound-agent","version":"2.2-1","arch":"arm64","runner":"ubuntu-26.04-arm"}]}"#
            )
        );
        let manifests = json(&outputs, "manifest_matrix");
        assert_eq!(manifests["include"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn selection_names_a_directory() {
        let dir = images();
        let registry = Published(&[]);
        let mut context = manual(dir.path(), &registry);
        context.selected = Some("2.1");
        let manifests = json(&detect(&context).unwrap(), "manifest_matrix");
        assert_eq!(manifests["include"][0]["version"], "2.1-1");
        context.selected = Some("9.9");
        assert!(matches!(detect(&context), Err(Error::UnknownSelection(_))));
    }

    #[test]
    fn push_without_a_dockerfile_change_releases_nothing() {
        let dir = images();
        let mut context = manual(dir.path(), &Unreachable);
        context.changed = Some(vec!["README.md".to_owned()]);
        let outputs = detect(&context).unwrap();
        assert_eq!(outputs[0].1, "false");
        assert_eq!(outputs[1].1, r#"{"include":[]}"#);
    }

    #[test]
    fn failed_lookup_is_an_error() {
        let dir = images();
        assert!(detect(&manual(dir.path(), &Unreachable)).is_err());
    }
}
