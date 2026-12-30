//! Which CI/CD files each project has on GitLab and on GHES, for the console
//! only: a failed look-up is logged and never fails a pass.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::stream;
use tracing::warn;

use super::Error;
use crate::{github, gitlab};

const GITLAB_CI: &str = ".gitlab-ci.yml";
pub const WORKFLOWS: &str = ".github/workflows";
/// GitLab records project activity at most once an hour, so a change can
/// stay unnoticed for that long.
const MAX_AGE: Duration = Duration::from_mins(60);
const CONCURRENCY: usize = 8;

/// A project to look into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// The project path with its namespace.
    pub project: String,
    pub project_id: i64,
    pub default_branch: Option<String>,
    pub last_activity_at: Option<String>,
    /// The repository on GHES that holds the project, when there is one.
    pub repository: Option<String>,
    pub pushed_at: Option<String>,
}

/// The CI/CD files in one default branch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files {
    /// The path of the GitLab CI file.
    pub gitlab_ci: Option<String>,
    /// The names of the GitHub Actions workflow files.
    pub workflows: Vec<String>,
}

/// Files with what the repository looked like when they were read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub files: Files,
    revision: Option<String>,
    at: Instant,
}

impl Found {
    pub fn new(files: Files, revision: Option<String>) -> Self {
        Self {
            files,
            revision,
            at: Instant::now(),
        }
    }

    fn is_current(&self, revision: Option<&str>) -> bool {
        self.revision.as_deref() == revision && self.at.elapsed() < MAX_AGE
    }
}

/// Both sides of a project. A side not read yet, or without a repository, is
/// unset.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sides {
    pub gitlab: Option<Found>,
    pub ghes: Option<Found>,
}

pub type ByProject = BTreeMap<String, Sides>;

fn is_workflow(name: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .is_some_and(|e| e == "yml" || e == "yaml")
}

fn workflows(mut names: Vec<String>) -> Vec<String> {
    names.retain(|n| is_workflow(n));
    names
}

/// Whether a CI/CD configuration path points outside the repository, at
/// another project or a URL.
pub fn is_external(path: &str) -> bool {
    path.contains('@') || path.contains("://")
}

async fn on_gitlab(gl: &gitlab::Client, source: &Source) -> Result<Files, Error> {
    let Some(branch) = source.default_branch.as_deref() else {
        return Ok(Files::default());
    };
    let id = source.project_id;
    let gitlab_ci = if gl.has_file(id, GITLAB_CI, branch).await? {
        Some(GITLAB_CI.to_string())
    } else {
        match gl.ci_config_path(id).await? {
            Some(path) if is_external(&path) => Some(path),
            Some(path) if path != GITLAB_CI && gl.has_file(id, &path, branch).await? => Some(path),
            _ => None,
        }
    };
    Ok(Files {
        gitlab_ci,
        workflows: workflows(gl.list_files(id, WORKFLOWS, branch).await?),
    })
}

/// `gitlab_ci` is the path GitLab uses, which a mirror copies along.
async fn on_ghes(
    gh: &github::Client,
    org: &str,
    repo: &str,
    gitlab_ci: Option<&str>,
) -> Result<Files, Error> {
    let path = gitlab_ci.filter(|p| !is_external(p)).unwrap_or(GITLAB_CI);
    Ok(Files {
        gitlab_ci: gh
            .has_file(org, repo, path)
            .await?
            .then(|| path.to_string()),
        workflows: workflows(gh.list_files(org, repo, WORKFLOWS).await?),
    })
}

/// An error every other look-up would hit as well.
fn stops(e: &Error) -> bool {
    match e {
        Error::GitLab(e) => e.is_transient() || e.status() == Some(401),
        Error::GitHub(e) => e.is_transient() || e.status() == Some(401),
        _ => false,
    }
}

/// Reads one side again when it changed or its last answer is old. Keeps the
/// last answer on a failure.
async fn refresh(
    project: &str,
    known: Option<&Found>,
    revision: Option<String>,
    stopped: &AtomicBool,
    read: impl Future<Output = Result<Files, Error>>,
) -> Option<Found> {
    if known.is_some_and(|k| k.is_current(revision.as_deref())) || stopped.load(Ordering::Relaxed) {
        return known.cloned();
    }
    match read.await {
        Ok(files) => Some(Found::new(files, revision)),
        Err(e) => {
            if !stops(&e) || !stopped.swap(true, Ordering::Relaxed) {
                warn!(project = %project, "Could not look up the CI/CD files, {e}");
            }
            known.cloned()
        }
    }
}

struct Lookup<'a> {
    gitlab: &'a gitlab::Client,
    gh: &'a github::Client,
    org: &'a str,
    gitlab_stopped: AtomicBool,
    ghes_stopped: AtomicBool,
}

impl Lookup<'_> {
    async fn sides(&self, source: &Source, known: Option<&Sides>) -> (String, Sides) {
        let project = source.project.as_str();
        let revision = source
            .last_activity_at
            .as_ref()
            .map(|at| format!("{at} {}", source.default_branch.as_deref().unwrap_or("")));
        let gitlab = refresh(
            project,
            known.and_then(|k| k.gitlab.as_ref()),
            revision,
            &self.gitlab_stopped,
            on_gitlab(self.gitlab, source),
        )
        .await;
        let ghes = match source.repository.as_deref() {
            Some(repo) => {
                let gitlab_ci = gitlab.as_ref().and_then(|g| g.files.gitlab_ci.as_deref());
                refresh(
                    project,
                    known.and_then(|k| k.ghes.as_ref()),
                    source.pushed_at.clone(),
                    &self.ghes_stopped,
                    on_ghes(self.gh, self.org, repo, gitlab_ci),
                )
                .await
            }
            None => None,
        };
        (source.project.clone(), Sides { gitlab, ghes })
    }
}

/// The CI/CD files of every source, reusing the answers in `known` that still
/// hold.
pub async fn look_up(
    gitlab: &gitlab::Client,
    gh: &github::Client,
    org: &str,
    sources: &[Source],
    known: &ByProject,
) -> ByProject {
    let lookup = Lookup {
        gitlab,
        gh,
        org,
        gitlab_stopped: AtomicBool::new(false),
        ghes_stopped: AtomicBool::new(false),
    };
    let reads: Vec<_> = sources
        .iter()
        .map(|s| lookup.sides(s, known.get(&s.project)))
        .collect();
    stream::iter(reads)
        .buffer_unordered(CONCURRENCY)
        .collect()
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{method, path, path_regex, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const PROJECTS: &str = "/gl/api/v4/projects";
    const REPOS: &str = "/api/v3/repos/acme";

    struct Env {
        server: MockServer,
        gitlab: gitlab::Client,
        gh: github::Client,
    }

    impl Env {
        async fn new() -> Self {
            crate::install_crypto_provider();
            let server = MockServer::start().await;
            Self {
                gitlab: gitlab::testing::client(&format!("{}/gl", server.uri())),
                gh: github::testing::client(&server.uri()),
                server,
            }
        }

        async fn ok(&self, verb: &str, at: String, body: serde_json::Value) {
            Mock::given(method(verb))
                .and(path(at))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(&self.server)
                .await;
        }

        async fn look_up(&self, sources: &[Source], known: &ByProject) -> ByProject {
            look_up(&self.gitlab, &self.gh, "acme", sources, known).await
        }

        async fn requests(&self) -> usize {
            self.server.received_requests().await.unwrap().len()
        }
    }

    fn source(id: i64, name: &str) -> Source {
        Source {
            project: format!("platform/{name}"),
            project_id: id,
            default_branch: Some("main".into()),
            last_activity_at: Some("2026-12-01T00:00:00Z".into()),
            repository: Some(name.into()),
            pushed_at: Some("2026-12-01T00:00:00Z".into()),
        }
    }

    fn files(gitlab_ci: Option<&str>, workflows: &[&str]) -> Files {
        Files {
            gitlab_ci: gitlab_ci.map(str::to_string),
            workflows: workflows.iter().map(|w| (*w).to_string()).collect(),
        }
    }

    fn found(sides: &ByProject, name: &str) -> (Option<Files>, Option<Files>) {
        let s = &sides[&format!("platform/{name}")];
        let of = |f: &Option<Found>| f.as_ref().map(|f| f.files.clone());
        (of(&s.gitlab), of(&s.ghes))
    }

    #[tokio::test]
    async fn finds_both_kinds_on_both_sides() {
        let e = Env::new().await;
        Mock::given(method("HEAD"))
            .and(path(format!(
                "{PROJECTS}/1/repository/files/.gitlab-ci.yml"
            )))
            .and(query_param("ref", "main"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&e.server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{PROJECTS}/1/repository/tree")))
            .and(query_param("path", WORKFLOWS))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"name": "ci.yml", "type": "blob"},
                {"name": "README.md", "type": "blob"},
                {"name": "old.yml", "type": "tree"}
            ])))
            .mount(&e.server)
            .await;
        e.ok(
            "GET",
            format!("{REPOS}/both/contents/.gitlab-ci.yml"),
            json!({}),
        )
        .await;
        e.ok(
            "GET",
            format!("{REPOS}/both/contents/.github/workflows"),
            json!([
                {"name": "ci.yml", "type": "file"},
                {"name": "release.yaml", "type": "file"},
                {"name": "scripts", "type": "dir"}
            ]),
        )
        .await;
        e.ok(
            "GET",
            format!("{PROJECTS}/2"),
            json!({"ci_config_path": ""}),
        )
        .await;
        let mut unborn = source(3, "unborn");
        unborn.default_branch = None;
        unborn.repository = None;

        let sources = [source(1, "both"), source(2, "none"), unborn];
        let sides = e.look_up(&sources, &ByProject::new()).await;
        assert_eq!(
            found(&sides, "both"),
            (
                Some(files(Some(GITLAB_CI), &["ci.yml"])),
                Some(files(Some(GITLAB_CI), &["ci.yml", "release.yaml"]))
            )
        );
        assert_eq!(
            found(&sides, "none"),
            (Some(files(None, &[])), Some(files(None, &[])))
        );
        assert_eq!(found(&sides, "unborn"), (Some(files(None, &[])), None));
    }

    #[tokio::test]
    async fn follows_a_custom_configuration_path() {
        let e = Env::new().await;
        for (id, config) in [
            (1, "ci/main.yml"),
            (2, "ci/gone.yml"),
            (3, "main.yml@platform/ci"),
        ] {
            e.ok(
                "GET",
                format!("{PROJECTS}/{id}"),
                json!({"ci_config_path": config}),
            )
            .await;
        }
        e.ok(
            "HEAD",
            format!("{PROJECTS}/1/repository/files/ci%2Fmain.yml"),
            json!({}),
        )
        .await;
        e.ok(
            "GET",
            format!("{REPOS}/custom/contents/ci/main.yml"),
            json!({}),
        )
        .await;

        let sources = [
            source(1, "custom"),
            source(2, "gone"),
            source(3, "external"),
        ];
        let sides = e.look_up(&sources, &ByProject::new()).await;
        let custom = files(Some("ci/main.yml"), &[]);
        assert_eq!(
            found(&sides, "custom"),
            (Some(custom.clone()), Some(custom))
        );
        assert_eq!(found(&sides, "gone").0, Some(files(None, &[])));
        assert_eq!(
            found(&sides, "external"),
            (
                Some(files(Some("main.yml@platform/ci"), &[])),
                Some(files(None, &[]))
            )
        );
    }

    #[tokio::test]
    async fn reads_again_only_what_changed() {
        let e = Env::new().await;
        e.ok("GET", format!("{PROJECTS}/1"), json!({})).await;
        let mut app = source(1, "app");
        let first = e.look_up(&[app.clone()], &ByProject::new()).await;
        let after_first = e.requests().await;
        assert_eq!(e.look_up(&[app.clone()], &first).await, first);
        assert_eq!(e.requests().await, after_first);

        e.ok(
            "GET",
            format!("{REPOS}/app/contents/.github/workflows"),
            json!([{"name": "ci.yml", "type": "file"}]),
        )
        .await;
        app.pushed_at = Some("2026-12-02T00:00:00Z".into());
        let second = e.look_up(&[app], &first).await;
        assert_eq!(
            found(&second, "app"),
            (Some(files(None, &[])), Some(files(None, &["ci.yml"])))
        );
        assert_eq!(e.requests().await, after_first + 2);
    }

    #[tokio::test]
    async fn an_outage_keeps_the_last_answer_and_stops_asking() {
        let e = Env::new().await;
        Mock::given(path_regex("^/"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&e.server)
            .await;
        let known: ByProject = [(
            "platform/p0".to_string(),
            Sides {
                gitlab: Some(Found::new(files(Some(GITLAB_CI), &[]), None)),
                ghes: None,
            },
        )]
        .into();
        let sources: Vec<Source> = (0..40).map(|i| source(i, &format!("p{i}"))).collect();
        let sides = e.look_up(&sources, &known).await;
        assert_eq!(
            found(&sides, "p0"),
            (Some(files(Some(GITLAB_CI), &[])), None)
        );
        assert_eq!(found(&sides, "p39"), (None, None));
        assert!(e.requests().await <= 2 * CONCURRENCY);
    }
}
