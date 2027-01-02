use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Context, Outputs, image_version, matrix};
use crate::error::{Error, Result};

pub const TABLE: &str = ".github/tools/rust-projects.json";
const TARGETS: [(&str, &str); 2] = [
    ("x86_64-unknown-linux-musl", "amd64"),
    ("aarch64-unknown-linux-musl", "arm64"),
];

/// One entry of the project table, keyed by Dockerfile path.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Entry {
    /// Defaults to the directory the Dockerfile sits in.
    project: Option<String>,
    /// Defaults to `project`.
    binary: Option<String>,
    /// `npm`, `pnpm`, or `none`.
    frontend_manager: String,
    frontend_dir: String,
    /// Directory the crate embeds assets from.
    embed_dir: String,
    /// The aya kernel crate built before the binary.
    ebpf_dir: String,
    /// Builds the frontend before the tests, for a crate that cannot compile without it.
    test_frontend: bool,
    /// Where the checks run, relative to the Dockerfile, so a workspace member tests its workspace.
    test_dir: String,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            project: None,
            binary: None,
            frontend_manager: "none".to_owned(),
            frontend_dir: "-".to_owned(),
            embed_dir: "-".to_owned(),
            ebpf_dir: "-".to_owned(),
            test_frontend: false,
            test_dir: ".".to_owned(),
        }
    }
}

struct Project {
    name: String,
    binary: String,
    dockerfile: String,
    base_dir: String,
    test_dir: String,
    version: String,
    entry: Entry,
}

#[derive(Serialize)]
struct TestJob<'a> {
    project: &'a str,
    base_dir: &'a str,
    embed_dir: &'a str,
    test_dir: &'a str,
    frontend_manager: &'a str,
    frontend_dir: &'a str,
    test_frontend: bool,
}

#[derive(Serialize)]
struct Scan {
    component: String,
    scan_dir: String,
}

#[derive(Serialize)]
struct BinaryJob<'a> {
    project: &'a str,
    binary: &'a str,
    base_dir: &'a str,
    version: &'a str,
    target: &'static str,
    arch: &'static str,
    frontend_manager: &'a str,
    frontend_dir: &'a str,
    embed_dir: &'a str,
    ebpf_dir: &'a str,
}

#[derive(Serialize)]
struct Docker<'a> {
    project: &'a str,
    binary: &'a str,
    base_dir: &'a str,
    image: String,
    version: &'a str,
    dockerfile: &'a str,
}

pub fn detect(context: &Context) -> Result<Outputs> {
    let releases = releases(context)?;
    let tests: Vec<TestJob> = releases.iter().map(Project::test).collect();
    let binaries: Vec<BinaryJob> = releases.iter().flat_map(Project::binaries).collect();
    let images: Vec<Docker> = releases.iter().map(Project::docker).collect();
    Ok(vec![
        ("has_releases", (!releases.is_empty()).to_string()),
        ("test_matrix", matrix(&tests)?),
        ("scan_matrix", matrix(&scans(&releases))?),
        ("binary_matrix", matrix(&binaries)?),
        ("docker_matrix", matrix(&images)?),
    ])
}

fn releases(context: &Context) -> Result<Vec<Project>> {
    let mut releases = Vec::new();
    let mut matched = false;
    for (dockerfile, entry) in table(context.root)? {
        let mut project = Project::new(dockerfile, entry);
        if context.selected.is_some_and(|name| name != project.name)
            || !context.is_candidate(&project.dockerfile)
        {
            continue;
        }
        matched = true;
        if !context.root.join(&project.dockerfile).is_file() {
            println!("::warning::{} not found, skipping", project.dockerfile);
            continue;
        }
        project.version = image_version(context.root, &project.dockerfile)?;
        if context.should_release(&project.name, &project.version)? {
            releases.push(project);
        }
    }
    context.require_match(matched)?;
    Ok(releases)
}

fn table(root: &Path) -> Result<BTreeMap<String, Entry>> {
    let content = fs::read_to_string(root.join(TABLE)).map_err(Error::io(TABLE))?;
    serde_json::from_str(&content).map_err(Error::json(TABLE))
}

/// One entry per component directory (`box/addons/<component>`), which holds all its lockfiles.
fn scans(releases: &[Project]) -> Vec<Scan> {
    let components: BTreeSet<Vec<&str>> = releases
        .iter()
        .map(|project| project.base_dir.split('/').take(3).collect())
        .collect();
    components
        .into_iter()
        .map(|parts| Scan {
            component: parts.last().copied().unwrap_or_default().to_owned(),
            scan_dir: parts.join("/"),
        })
        .collect()
}

impl Project {
    fn new(dockerfile: String, entry: Entry) -> Self {
        let base_dir = dockerfile
            .rsplit_once('/')
            .map_or(".", |(dir, _)| dir)
            .to_owned();
        let name = entry
            .project
            .clone()
            .unwrap_or_else(|| base_dir.rsplit('/').next().unwrap_or_default().to_owned());
        Self {
            binary: entry.binary.clone().unwrap_or_else(|| name.clone()),
            test_dir: format!("{base_dir}/{}", entry.test_dir),
            version: String::new(),
            name,
            dockerfile,
            base_dir,
            entry,
        }
    }

    fn test(&self) -> TestJob<'_> {
        TestJob {
            project: &self.name,
            base_dir: &self.base_dir,
            embed_dir: &self.entry.embed_dir,
            test_dir: &self.test_dir,
            frontend_manager: &self.entry.frontend_manager,
            frontend_dir: &self.entry.frontend_dir,
            test_frontend: self.entry.test_frontend,
        }
    }

    fn binaries(&self) -> [BinaryJob<'_>; 2] {
        TARGETS.map(|(target, arch)| BinaryJob {
            project: &self.name,
            binary: &self.binary,
            base_dir: &self.base_dir,
            version: &self.version,
            target,
            arch,
            frontend_manager: &self.entry.frontend_manager,
            frontend_dir: &self.entry.frontend_dir,
            embed_dir: &self.entry.embed_dir,
            ebpf_dir: &self.entry.ebpf_dir,
        })
    }

    fn docker(&self) -> Docker<'_> {
        Docker {
            project: &self.name,
            binary: &self.binary,
            base_dir: &self.base_dir,
            image: format!("younsl/{}", self.name),
            version: &self.version,
            dockerfile: &self.dockerfile,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::tests::{Published, Unreachable, json, manual};
    use crate::git::tests::write;
    use tempfile::TempDir;

    const LABEL: &str = "LABEL org.opencontainers.image.version=\"1.0.0\"";

    fn projects() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            &[
                (
                    TABLE,
                    r#"{
                      "box/addons/plain/Dockerfile": {},
                      "box/addons/suite/crates/web/Dockerfile": {"project": "suite-web", "binary": "web", "frontend_manager": "npm", "frontend_dir": "ui", "test_frontend": true, "test_dir": "../.."},
                      "box/addons/suite/crates/agent/Dockerfile": {"project": "suite-agent"},
                      "box/addons/gone/Dockerfile": {}
                    }"#,
                ),
                ("box/addons/plain/Dockerfile", LABEL),
                ("box/addons/suite/crates/web/Dockerfile", LABEL),
                ("box/addons/suite/crates/agent/Dockerfile", LABEL),
            ],
        );
        dir
    }

    #[test]
    fn defaults_fill_every_matrix() {
        let dir = projects();
        let registry = Published(&[]);
        let mut context = manual(dir.path(), &registry);
        context.selected = Some("plain");
        let outputs = detect(&context).unwrap();
        let values: Vec<&str> = outputs.iter().map(|(_, value)| value.as_str()).collect();
        assert_eq!(
            values,
            [
                "true",
                r#"{"include":[{"project":"plain","base_dir":"box/addons/plain","embed_dir":"-","test_dir":"box/addons/plain/.","frontend_manager":"none","frontend_dir":"-","test_frontend":false}]}"#,
                r#"{"include":[{"component":"plain","scan_dir":"box/addons/plain"}]}"#,
                r#"{"include":[{"project":"plain","binary":"plain","base_dir":"box/addons/plain","version":"1.0.0","target":"x86_64-unknown-linux-musl","arch":"amd64","frontend_manager":"none","frontend_dir":"-","embed_dir":"-","ebpf_dir":"-"},{"project":"plain","binary":"plain","base_dir":"box/addons/plain","version":"1.0.0","target":"aarch64-unknown-linux-musl","arch":"arm64","frontend_manager":"none","frontend_dir":"-","embed_dir":"-","ebpf_dir":"-"}]}"#,
                r#"{"include":[{"project":"plain","binary":"plain","base_dir":"box/addons/plain","image":"younsl/plain","version":"1.0.0","dockerfile":"box/addons/plain/Dockerfile"}]}"#,
            ]
        );
    }

    #[test]
    fn members_of_one_component_share_a_scan() {
        let dir = projects();
        let registry = Published(&[("younsl/plain", "1.0.0")]);
        let outputs = detect(&manual(dir.path(), &registry)).unwrap();
        let scans = json(&outputs, "scan_matrix");
        assert_eq!(scans["include"].as_array().unwrap().len(), 1);
        assert_eq!(scans["include"][0]["component"], "suite");
        let tests = json(&outputs, "test_matrix");
        assert_eq!(
            tests["include"][1]["test_dir"],
            "box/addons/suite/crates/web/../.."
        );
        assert_eq!(
            json(&outputs, "docker_matrix")["include"][1]["binary"],
            "web"
        );
    }

    #[test]
    fn push_releases_only_changed_dockerfiles() {
        let dir = projects();
        let registry = Published(&[]);
        let mut context = manual(dir.path(), &registry);
        context.changed = Some(vec!["box/addons/plain/Dockerfile".to_owned()]);
        let images = json(&detect(&context).unwrap(), "docker_matrix");
        assert_eq!(images["include"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn missing_label_failed_lookup_and_unknown_selection_are_errors() {
        let dir = projects();
        assert!(detect(&manual(dir.path(), &Unreachable)).is_err());
        let registry = Published(&[]);
        let mut context = manual(dir.path(), &registry);
        context.selected = Some("nope");
        assert!(matches!(detect(&context), Err(Error::UnknownSelection(_))));
        write(
            dir.path(),
            &[("box/addons/plain/Dockerfile", "FROM scratch")],
        );
        context.selected = None;
        assert!(matches!(detect(&context), Err(Error::MissingField { .. })));
    }

    #[test]
    fn unknown_table_field_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            &[(TABLE, r#"{"a/Dockerfile": {"binery": "x"}}"#)],
        );
        assert!(table(dir.path()).is_err());
    }

    #[test]
    fn repository_table_points_at_labelled_dockerfiles() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for dockerfile in table(&root).unwrap().into_keys() {
            image_version(&root, &dockerfile).unwrap();
        }
    }
}
