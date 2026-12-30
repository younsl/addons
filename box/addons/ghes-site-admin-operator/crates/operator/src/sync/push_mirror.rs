//! Makes every project of a GitLab group and its subgroups push to the GHES
//! repository of the same name: the repository, the mirror user's push access, then the GitLab
//! push mirror.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use tracing::warn;

use super::{Error, ci};
use crate::crd::{ProjectIssue, ProjectMirror, PushMirrorSpec, PushMirrorStatus};
use crate::github;
use crate::gitlab::{self, MirrorOptions, Project, RemoteMirror};

const FAILED: &str = "failed";
const DESCRIPTION: &str = "Mirror of ";
const MAX_TOPICS: usize = 20;
const MAX_TOPIC_LEN: usize = 50;

/// The GitLab client and the GHES credentials GitLab pushes with.
pub struct Mirroring {
    pub gitlab: gitlab::Client,
    /// A client authenticated as the mirror user, to accept repository
    /// invitations.
    pub pusher: github::Client,
    login: String,
    token: String,
    web: reqwest::Url,
}

impl std::fmt::Debug for Mirroring {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mirroring")
            .field("login", &self.login)
            .field("web", &self.web.as_str())
            .finish_non_exhaustive()
    }
}

/// A mirror URL reduced to host and path: no scheme, no credentials (GitLab
/// masks them), no `.git`, compared case-insensitively.
pub fn normalize(url: &str) -> String {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower.split_once("://").map_or(lower.as_str(), |(_, r)| r);
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    format!("{host}/{path}")
}

/// GitLab topics as GitHub topic names: lowercase ASCII letters, digits,
/// and single hyphens, at most 50 characters, at most 20 topics, sorted.
/// A topic with nothing left, such as one written only in Hangul, is dropped.
pub fn github_topics(topics: &[String]) -> Vec<String> {
    let mut out = BTreeSet::new();
    for topic in topics {
        let mut name = String::with_capacity(topic.len());
        for c in topic.chars() {
            if c.is_ascii_alphanumeric() {
                name.push(c.to_ascii_lowercase());
            } else if !name.is_empty() && !name.ends_with('-') {
                name.push('-');
            }
        }
        name.truncate(MAX_TOPIC_LEN);
        let name = name.trim_end_matches('-');
        if !name.is_empty() {
            out.insert(name.to_string());
        }
    }
    out.into_iter().take(MAX_TOPICS).collect()
}

impl Mirroring {
    /// `ghes_url` is the GHES base URL. `login` and `token` are the mirror
    /// user's.
    pub fn new(
        gitlab: gitlab::Client,
        pusher: github::Client,
        ghes_url: &str,
        login: String,
        token: String,
    ) -> Result<Self, Error> {
        let root = github::web_root(ghes_url);
        let web = reqwest::Url::parse(&root).map_err(|e| Error::InvalidUrl {
            url: root.clone(),
            reason: e.to_string(),
        })?;
        if web.cannot_be_a_base() || web.host_str().is_none() {
            return Err(Error::InvalidUrl {
                url: root,
                reason: "not a base URL".into(),
            });
        }
        Ok(Self {
            gitlab,
            pusher,
            login,
            token,
            web,
        })
    }

    pub fn login(&self) -> &str {
        &self.login
    }

    fn repo_url(&self, org: &str, repo: &str) -> reqwest::Url {
        let mut url = self.web.clone();
        let base = url.path().trim_end_matches('/').to_string();
        url.set_path(&format!("{base}/{org}/{repo}.git"));
        url
    }

    /// The push URL with the mirror credentials. Never logged.
    fn push_url(&self, org: &str, repo: &str) -> String {
        let mut url = self.repo_url(org, repo);
        let _ = url.set_username(&self.login);
        let _ = url.set_password(Some(&self.token));
        url.into()
    }

    fn target(&self, org: &str, repo: &str) -> String {
        normalize(self.repo_url(org, repo).as_str())
    }

    /// A SHA-256 prefix of the mirror credentials, recorded in status to
    /// notice a rotated token.
    pub fn fingerprint(&self) -> String {
        let input = format!("{}\n{}", self.login, self.token);
        let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, input.as_bytes());
        digest.as_ref()[..16]
            .iter()
            .fold(String::with_capacity(32), |mut s, b| {
                let _ = write!(s, "{b:02x}");
                s
            })
    }
}

/// What GHES holds for a project the spec leaves out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnGhes {
    /// GHES could not be asked.
    Unknown,
    Missing,
    /// The repository of that name belongs to another project.
    Taken,
    Present {
        pushed_at: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Excluded {
    /// The project path with its namespace.
    pub project: String,
    /// The repository name the project had, or would have, on GHES.
    pub repository: String,
    pub on_ghes: OnGhes,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub group_id: Option<i64>,
    pub projects: usize,
    pub mirrors: Vec<ProjectMirror>,
    pub failed: Vec<ProjectIssue>,
    pub excluded: Vec<Excluded>,
    /// Every project whose CI/CD files the console shows.
    pub sources: Vec<ci::Source>,
    pub repositories_created: usize,
    pub created: usize,
    pub updated: usize,
    pub removed: usize,
}

/// Why one project was not mirrored: a reason to report, or an error that
/// stops the pass.
enum Skip {
    Issue(String),
    Stop(Error),
}

impl From<gitlab::Error> for Skip {
    fn from(e: gitlab::Error) -> Self {
        if e.is_project_scoped() {
            Self::Issue(e.to_string())
        } else {
            Self::Stop(e.into())
        }
    }
}

impl From<github::Error> for Skip {
    fn from(e: github::Error) -> Self {
        if e.is_user_scoped() {
            Self::Issue(e.to_string())
        } else {
            Self::Stop(e.into())
        }
    }
}

fn entry(project: &Project, mirror: &RemoteMirror) -> ProjectMirror {
    ProjectMirror {
        project: project.path_with_namespace.clone(),
        project_id: project.id,
        mirror_id: mirror.id,
        repository: project.path.clone(),
        last_update_status: mirror.update_status.clone(),
        last_successful_update_at: mirror.last_successful_update_at.clone(),
        last_error: mirror.last_error.clone().filter(|e| !e.is_empty()),
        default_branch: None,
        topics: Vec::new(),
    }
}

struct Pass<'a> {
    m: &'a Mirroring,
    gh: &'a github::Client,
    spec: &'a PushMirrorSpec,
    options: MirrorOptions,
    out: Outcome,
}

impl Pass<'_> {
    /// Makes sure the repository exists and may receive pushes. An existing
    /// repository is used only when this resource recorded it, it is empty,
    /// or the spec adopts existing repositories, so an unrelated repository
    /// with the same name is never overwritten.
    async fn ensure_repo(&mut self, project: &Project, recorded: bool) -> Result<(), Skip> {
        let org = self.spec.ghes.organization.as_str();
        if self.gh.get_repo(org, &project.path).await?.is_some() {
            if recorded
                || self.spec.ghes.adopt_existing_repositories
                || self.gh.is_empty_repo(org, &project.path).await?
            {
                return Ok(());
            }
            return Err(Skip::Issue(format!(
                "repository {org}/{} already has content that this PushMirror did not push, set ghes.adoptExistingRepositories to push into it",
                project.path
            )));
        }
        if !self.spec.ghes.create_repositories {
            return Err(Skip::Issue(format!(
                "repository {org}/{} does not exist and createRepositories is false",
                project.path
            )));
        }
        let description = project
            .web_url
            .as_deref()
            .map(|u| format!("{DESCRIPTION}{u}"));
        self.gh
            .create_org_repo(
                org,
                &project.path,
                self.spec.ghes.visibility.as_str(),
                description.as_deref(),
            )
            .await?;
        self.out.repositories_created += 1;
        Ok(())
    }

    async fn ensure_push(&self, project: &Project) -> Result<(), Skip> {
        let org = self.spec.ghes.organization.as_str();
        let login = self.m.login();
        if self.gh.can_push(org, &project.path, login).await? {
            return Ok(());
        }
        if let Some(invitation) = self.gh.add_pusher(org, &project.path, login).await? {
            self.m.pusher.accept_invitation(invitation).await?;
        }
        Ok(())
    }

    async fn update_if_needed(
        &mut self,
        project: &Project,
        mirror: &RemoteMirror,
    ) -> Result<ProjectMirror, Skip> {
        if self.options.matches(mirror) {
            return Ok(entry(project, mirror));
        }
        let updated = self
            .m
            .gitlab
            .update_remote_mirror(project.id, mirror.id, self.options)
            .await?;
        self.out.updated += 1;
        Ok(entry(project, &updated))
    }

    async fn project(
        &mut self,
        project: &Project,
        prev: Option<&ProjectMirror>,
        trusted: bool,
    ) -> Result<ProjectMirror, Skip> {
        let mut e = self.mirror(project, prev, trusted).await?;
        e.default_branch = self.default_branch(project, prev, &e).await?;
        e.topics = self.topics(project, prev).await;
        Ok(e)
    }

    /// Gives the GHES repository the GitLab topics when they differ from the
    /// ones it was last given, so an unchanged project costs no request. A
    /// repository that never got topics keeps its own while GitLab has none.
    /// A failure is retried on the next pass and never fails the project,
    /// whose mirror may have been created in this pass.
    async fn topics(&self, project: &Project, prev: Option<&ProjectMirror>) -> Vec<String> {
        if !self.spec.sync_options.topics {
            return Vec::new();
        }
        let want = github_topics(&project.topics);
        let applied = prev.map_or_else(Vec::new, |p| p.topics.clone());
        if want == applied {
            return applied;
        }
        let org = self.spec.ghes.organization.as_str();
        match self.gh.replace_topics(org, &project.path, &want).await {
            Ok(()) => want,
            Err(e) => {
                warn!(project = %project.path_with_namespace, topics = ?want, "Could not set the repository topics, retrying on the next pass: {e}");
                applied
            }
        }
    }

    /// Gives the GHES repository GitLab's default branch, which GHES would
    /// otherwise pick from the first push. Waits for a successful push, and
    /// tries again on the next pass while the branch is not on GHES yet.
    async fn default_branch(
        &self,
        project: &Project,
        prev: Option<&ProjectMirror>,
        mirror: &ProjectMirror,
    ) -> Result<Option<String>, Skip> {
        let Some(want) = project.default_branch.as_deref() else {
            return Ok(None);
        };
        if prev.and_then(|p| p.default_branch.as_deref()) == Some(want) {
            return Ok(Some(want.to_string()));
        }
        if mirror.last_successful_update_at.is_none() {
            return Ok(None);
        }
        let org = self.spec.ghes.organization.as_str();
        let Some(repo) = self.gh.get_repo(org, &project.path).await? else {
            return Ok(None);
        };
        if repo.default_branch.as_deref() != Some(want) {
            match self.gh.set_default_branch(org, &project.path, want).await {
                Ok(()) => {}
                Err(e) if matches!(e.status(), Some(404 | 409 | 422)) => return Ok(None),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(Some(want.to_string()))
    }

    /// Keeps a mirror this resource created with the current credentials.
    /// Any other mirror into the same repository is replaced, since its
    /// credentials are unknown. GHES access is checked again only for a new
    /// mirror or one whose last push failed.
    async fn mirror(
        &mut self,
        project: &Project,
        prev: Option<&ProjectMirror>,
        trusted: bool,
    ) -> Result<ProjectMirror, Skip> {
        let org = self.spec.ghes.organization.as_str();
        let target = self.m.target(org, &project.path);
        let listed = self.m.gitlab.list_remote_mirrors(project.id).await?;
        let recorded = prev
            .and_then(|p| listed.iter().find(|x| x.id == p.mirror_id))
            .filter(|x| normalize(&x.url) == target);
        let kept = recorded.filter(|_| trusted);
        if let Some(x) = kept
            && x.update_status.as_deref() != Some(FAILED)
        {
            return self.update_if_needed(project, x).await;
        }

        self.ensure_repo(project, prev.is_some()).await?;
        self.ensure_push(project).await?;
        if let Some(x) = kept {
            return self.update_if_needed(project, x).await;
        }

        let stale: Vec<i64> = listed
            .iter()
            .filter(|x| normalize(&x.url) == target || recorded.is_some_and(|r| r.id == x.id))
            .map(|x| x.id)
            .collect();
        for id in stale {
            self.m.gitlab.delete_remote_mirror(project.id, id).await?;
        }
        let created = self
            .m
            .gitlab
            .create_remote_mirror(
                project.id,
                &self.m.push_url(org, &project.path),
                self.options,
            )
            .await?;
        self.out.created += 1;
        let _ = self
            .m
            .gitlab
            .sync_remote_mirror(project.id, created.id)
            .await;
        Ok(entry(project, &created))
    }
}

/// The group ID, when the source is one group, and the projects to mirror.
async fn source(
    m: &Mirroring,
    spec: &PushMirrorSpec,
) -> Result<(Option<i64>, Vec<Project>), Error> {
    match (&spec.gitlab.group, spec.gitlab.all_groups) {
        (Some(path), false) => {
            let group = m
                .gitlab
                .get_group(path)
                .await?
                .ok_or_else(|| Error::GroupNotFound(path.clone()))?;
            Ok((
                Some(group.id),
                m.gitlab.list_group_projects(group.id).await?,
            ))
        }
        (None, true) => Ok((None, m.gitlab.list_all_group_projects().await?)),
        _ => Err(Error::InvalidSpec(
            "set either gitlab.group or gitlab.allGroups: true".into(),
        )),
    }
}

/// The `exclude` entry that matches the project path, the full project path,
/// or a group above the project.
pub fn exclusion<'a>(excludes: &'a [String], full_path: &str) -> Option<&'a str> {
    let full = full_path.to_ascii_lowercase();
    let path = full.rsplit_once('/').map_or(full.as_str(), |(_, p)| p);
    excludes.iter().map(String::as_str).find(|e| {
        let e = e.to_ascii_lowercase();
        e == path || e == full || full.strip_prefix(&e).is_some_and(|r| r.starts_with('/'))
    })
}

/// Projects that would share a repository name, by lowercased path.
fn colliding(projects: &[Project]) -> BTreeSet<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for p in projects {
        *seen.entry(p.path.to_ascii_lowercase()).or_default() += 1;
    }
    seen.into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(k, _)| k)
        .collect()
}

/// Whether the repository holds the content of an excluded project. The
/// description of a repository the operator created names its project, and one
/// without a branch holds nothing.
async fn holds(
    gh: &github::Client,
    org: &str,
    project: &Project,
    repo: &github::OrgRepository,
) -> Result<OnGhes, github::Error> {
    let source = repo
        .description
        .as_deref()
        .and_then(|d| d.strip_prefix(DESCRIPTION));
    if let (Some(source), Some(url)) = (source, project.web_url.as_deref())
        && !source.eq_ignore_ascii_case(url)
    {
        return Ok(OnGhes::Taken);
    }
    if repo.size == 0 && gh.is_empty_repo(org, &repo.name).await? {
        return Ok(OnGhes::Missing);
    }
    Ok(OnGhes::Present {
        pushed_at: repo.pushed_at.clone(),
    })
}

/// The repositories of an organization by lowercased name.
type Repositories = BTreeMap<String, github::OrgRepository>;

/// For the console only: a failure is logged and never fails the pass.
async fn repositories(gh: &github::Client, org: &str) -> Option<Repositories> {
    match gh.list_org_repos(org).await {
        Ok(repos) => Some(
            repos
                .into_iter()
                .map(|r| (r.name.to_ascii_lowercase(), r))
                .collect(),
        ),
        Err(e) => {
            warn!(organization = %org, "Could not list the repositories, {e}");
            None
        }
    }
}

/// What became of the excluded projects, for the console only: a failure is
/// logged and never fails the pass. A repository that a mirrored project
/// pushes into belongs to that project.
async fn left_out(
    gh: &github::Client,
    org: &str,
    repos: Option<&Repositories>,
    excluded: &[Project],
    mirrored: &[Project],
) -> Vec<Excluded> {
    let taken: BTreeSet<String> = mirrored
        .iter()
        .map(|p| p.path.to_ascii_lowercase())
        .collect();
    let mut out = Vec::with_capacity(excluded.len());
    for project in excluded {
        let name = project.path.to_ascii_lowercase();
        let on_ghes = match repos {
            None => OnGhes::Unknown,
            Some(_) if taken.contains(&name) => OnGhes::Taken,
            Some(repos) => match repos.get(&name) {
                None => OnGhes::Missing,
                Some(repo) => holds(gh, org, project, repo).await.unwrap_or_else(|e| {
                    warn!(project = %project.path_with_namespace, "Could not check the repository of an excluded project, {e}");
                    OnGhes::Unknown
                }),
            },
        };
        out.push(Excluded {
            project: project.path_with_namespace.clone(),
            repository: project.path.clone(),
            on_ghes,
        });
    }
    out
}

/// Pairs each project with the repository on GHES that holds it.
fn sources(
    repos: Option<&Repositories>,
    out: &Outcome,
    mirrored: &[Project],
    excluded: &[Project],
) -> Vec<ci::Source> {
    let mirrors: BTreeSet<i64> = out.mirrors.iter().map(|m| m.project_id).collect();
    let migrated: BTreeSet<&str> = out
        .excluded
        .iter()
        .filter(|e| matches!(e.on_ghes, OnGhes::Present { .. }))
        .map(|e| e.project.as_str())
        .collect();
    mirrored
        .iter()
        .chain(excluded)
        .map(|p| {
            let held = mirrors.contains(&p.id) || migrated.contains(p.path_with_namespace.as_str());
            ci::Source {
                project: p.path_with_namespace.clone(),
                project_id: p.id,
                default_branch: p.default_branch.clone(),
                last_activity_at: p.last_activity_at.clone(),
                repository: held.then(|| p.path.clone()),
                pushed_at: repos
                    .and_then(|r| r.get(&p.path.to_ascii_lowercase()))
                    .and_then(|r| r.pushed_at.clone()),
            }
        })
        .collect()
}

/// A pass that stopped early. `mirrors` holds every mirror known so far: the
/// ones the pass made or checked, and the recorded ones it did not reach. A
/// mirror made before the stop is kept, so the next pass does not mistake its
/// repository for an unrelated one.
#[derive(Debug)]
pub struct Stopped {
    pub error: Error,
    pub mirrors: Vec<ProjectMirror>,
}

fn stopped(
    error: Error,
    out: Vec<ProjectMirror>,
    prev: &PushMirrorStatus,
    handled: &BTreeSet<i64>,
) -> Stopped {
    let mut mirrors = out;
    mirrors.extend(
        prev.mirrors
            .iter()
            .filter(|p| !handled.contains(&p.project_id))
            .cloned(),
    );
    Stopped { error, mirrors }
}

/// Mirrors every project of the source (one group with its subgroups, or
/// every group) that is not excluded. Two projects with the same path would share a repository, so
/// both are reported instead. A project GitHub or GitLab rejects is reported in the outcome and does not
/// stop the others. Mirrors this resource made for projects that left the
/// group, or are now excluded, are removed.
pub async fn apply(
    m: &Mirroring,
    gh: &github::Client,
    spec: &PushMirrorSpec,
    prev: &PushMirrorStatus,
) -> Result<Outcome, Stopped> {
    let mut handled = BTreeSet::new();
    let (group_id, projects) = source(m, spec)
        .await
        .map_err(|e| stopped(e, Vec::new(), prev, &handled))?;
    let (excluded, mut projects): (Vec<Project>, Vec<Project>) = projects
        .into_iter()
        .partition(|p| exclusion(&spec.gitlab.exclude, &p.path_with_namespace).is_some());
    projects.sort_by(|a, b| a.path_with_namespace.cmp(&b.path_with_namespace));
    let clashes = colliding(&projects);

    let trusted = prev.credential_fingerprint.as_deref() == Some(m.fingerprint().as_str());
    let recorded: BTreeMap<i64, &ProjectMirror> =
        prev.mirrors.iter().map(|p| (p.project_id, p)).collect();
    let mut pass = Pass {
        m,
        gh,
        spec,
        options: MirrorOptions {
            enabled: spec.enabled,
            only_protected_branches: spec.only_protected_branches,
            keep_divergent_refs: spec.keep_divergent_refs,
        },
        out: Outcome {
            group_id,
            projects: projects.len(),
            ..Outcome::default()
        },
    };

    let mut wanted = BTreeSet::new();
    for project in &projects {
        if clashes.contains(&project.path.to_ascii_lowercase()) {
            pass.out.failed.push(ProjectIssue {
                project: project.path_with_namespace.clone(),
                reason: format!(
                    "another project in the group also maps to repository {}",
                    project.path
                ),
            });
            continue;
        }
        wanted.insert(project.id);
        let prev_entry = recorded.get(&project.id).copied();
        let result = pass.project(project, prev_entry, trusted).await;
        if !matches!(result, Err(Skip::Stop(_))) {
            handled.insert(project.id);
        }
        match result {
            Ok(e) => pass.out.mirrors.push(e),
            Err(Skip::Issue(reason)) => {
                pass.out.failed.push(ProjectIssue {
                    project: project.path_with_namespace.clone(),
                    reason,
                });
                if let Some(p) = prev_entry {
                    pass.out.mirrors.push(p.clone());
                }
            }
            Err(Skip::Stop(e)) => return Err(stopped(e, pass.out.mirrors, prev, &handled)),
        }
    }

    for p in prev
        .mirrors
        .iter()
        .filter(|p| !wanted.contains(&p.project_id))
    {
        match m
            .gitlab
            .delete_remote_mirror(p.project_id, p.mirror_id)
            .await
        {
            Ok(()) => {
                handled.insert(p.project_id);
                pass.out.removed += 1;
            }
            Err(e) if e.is_project_scoped() => {
                handled.insert(p.project_id);
                pass.out.failed.push(ProjectIssue {
                    project: p.project.clone(),
                    reason: format!(
                        "could not remove the mirror of a project no longer mirrored: {e}"
                    ),
                });
                pass.out.mirrors.push(p.clone());
            }
            Err(e) => return Err(stopped(e.into(), pass.out.mirrors, prev, &handled)),
        }
    }
    let org = &spec.ghes.organization;
    let repos = repositories(gh, org).await;
    pass.out.excluded = left_out(gh, org, repos.as_ref(), &excluded, &projects).await;
    pass.out.sources = sources(repos.as_ref(), &pass.out, &projects, &excluded);
    Ok(pass.out)
}

/// Deletes every mirror recorded in the status. Repositories on GHES stay.
pub async fn remove(m: &Mirroring, prev: &PushMirrorStatus) -> Result<usize, Error> {
    for p in &prev.mirrors {
        m.gitlab
            .delete_remote_mirror(p.project_id, p.mirror_id)
            .await?;
    }
    Ok(prev.mirrors.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crd::Visibility;
    use crate::{github, gitlab};
    use serde_json::{Value, json};
    use wiremock::matchers::{body_json, body_partial_json, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const GL: &str = "/gl/api/v4";
    const GH: &str = "/api/v3";

    struct Env {
        server: MockServer,
        m: Mirroring,
        gh: github::Client,
    }

    async fn env() -> Env {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let gitlab = gitlab::testing::client(&format!("{}/gl", server.uri()));
        let gh = github::testing::client(&server.uri());
        let pusher = github::testing::client(&server.uri());
        let m = Mirroring::new(
            gitlab,
            pusher,
            &server.uri(),
            "mirror-bot".into(),
            "s3cret".into(),
        )
        .unwrap();
        Env { server, m, gh }
    }

    fn spec(json: Value) -> PushMirrorSpec {
        let mut base = json!({
            "gitlab": {"group": "platform"},
            "ghes": {"organization": "acme"}
        });
        if let (Value::Object(b), Value::Object(o)) = (&mut base, json) {
            b.extend(o);
        }
        serde_json::from_value(base).unwrap()
    }

    fn project(id: i64, path: &str, ns: &str) -> Value {
        json!({"id": id, "path": path, "path_with_namespace": format!("{ns}/{path}"),
            "web_url": format!("https://gitlab.example.com/{ns}/{path}")})
    }

    fn mirror(e: &Env, id: i64, repo: &str, status: &str) -> Value {
        let host = e.m.web.host_str().unwrap().to_string();
        let port = e.m.web.port().map_or_else(String::new, |p| format!(":{p}"));
        json!({"id": id, "url": format!("http://*****:*****@{host}{port}/acme/{repo}.git"),
            "enabled": true, "only_protected_branches": false, "keep_divergent_refs": false,
            "update_status": status, "last_error": if status == "failed" { "push rejected" } else { "" },
            "last_successful_update_at": null})
    }

    async fn group(e: &Env, projects: Value) {
        Mock::given(method("GET"))
            .and(path(format!("{GL}/groups/platform")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"id": 9, "full_path": "platform"})),
            )
            .mount(&e.server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{GL}/groups/9/projects")))
            .respond_with(ResponseTemplate::new(200).set_body_json(projects))
            .mount(&e.server)
            .await;
    }

    async fn mirrors(e: &Env, project_id: i64, body: Value) {
        Mock::given(method("GET"))
            .and(path(format!("{GL}/projects/{project_id}/remote_mirrors")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&e.server)
            .await;
    }

    async fn repo(e: &Env, name: &str, exists: bool) {
        let resp = if exists {
            ResponseTemplate::new(200).set_body_json(json!({"full_name": format!("acme/{name}")}))
        } else {
            ResponseTemplate::new(404)
        };
        Mock::given(method("GET"))
            .and(path(format!("{GH}/repos/acme/{name}")))
            .respond_with(resp)
            .mount(&e.server)
            .await;
    }

    async fn branches(e: &Env, name: &str, body: Value) {
        Mock::given(method("GET"))
            .and(path(format!("{GH}/repos/acme/{name}/branches")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&e.server)
            .await;
    }

    async fn permission(e: &Env, name: &str, permission: &str) {
        Mock::given(method("GET"))
            .and(path(format!(
                "{GH}/repos/acme/{name}/collaborators/mirror-bot/permission"
            )))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"permission": permission})),
            )
            .mount(&e.server)
            .await;
    }

    async fn create(e: &Env, project_id: i64, repo: &str, new_id: i64) {
        Mock::given(method("POST"))
            .and(path(format!("{GL}/projects/{project_id}/remote_mirrors")))
            .and(body_partial_json(json!({"enabled": true})))
            .respond_with(ResponseTemplate::new(201).set_body_json(mirror(e, new_id, repo, "none")))
            .expect(1)
            .mount(&e.server)
            .await;
        Mock::given(method("POST"))
            .and(path(format!(
                "{GL}/projects/{project_id}/remote_mirrors/{new_id}/sync"
            )))
            .respond_with(ResponseTemplate::new(204))
            .mount(&e.server)
            .await;
    }

    fn status(e: &Env, mirrors: Vec<ProjectMirror>) -> PushMirrorStatus {
        PushMirrorStatus {
            credential_fingerprint: Some(e.m.fingerprint()),
            mirrors,
            ..PushMirrorStatus::default()
        }
    }

    fn recorded(project_id: i64, repo: &str, mirror_id: i64) -> ProjectMirror {
        ProjectMirror {
            project: format!("platform/{repo}"),
            project_id,
            mirror_id,
            repository: repo.into(),
            ..ProjectMirror::default()
        }
    }

    #[test]
    fn normalize_drops_scheme_credentials_and_suffix() {
        assert_eq!(
            normalize("https://*****:*****@GitHub.example.com/Acme/App.git"),
            "github.example.com/acme/app"
        );
        assert_eq!(
            normalize("https://github.example.com/acme/app/"),
            "github.example.com/acme/app"
        );
        assert_eq!(normalize("github.example.com"), "github.example.com/");
    }

    #[tokio::test]
    async fn push_url_carries_encoded_credentials() {
        let e = env().await;
        let url = e.m.push_url("acme", "app");
        assert!(url.starts_with("http://mirror-bot:s3cret@"), "{url}");
        assert!(url.ends_with("/acme/app.git"), "{url}");
        assert_eq!(normalize(&url), e.m.target("acme", "app"));
        assert_eq!(e.m.fingerprint().len(), 32);
        assert!(!format!("{:?}", e.m).contains("s3cret"));
    }

    #[test]
    fn rejects_a_url_without_a_host() {
        crate::install_crypto_provider();
        let err = Mirroring::new(
            gitlab::testing::client("http://127.0.0.1:1"),
            github::testing::client("http://127.0.0.1:1"),
            "mailto:x",
            "u".into(),
            "t".into(),
        )
        .unwrap_err();
        assert_eq!(err.reason(), "InvalidURL");
    }

    #[tokio::test]
    async fn creates_repositories_and_mirrors() {
        let e = env().await;
        group(
            &e,
            json!([project(1, "app", "platform"), project(2, "lib", "platform")]),
        )
        .await;
        mirrors(&e, 1, json!([])).await;
        mirrors(&e, 2, json!([])).await;
        repo(&e, "app", false).await;
        repo(&e, "lib", true).await;
        branches(&e, "lib", json!([])).await;
        Mock::given(method("POST"))
            .and(path(format!("{GH}/orgs/acme/repos")))
            .and(body_partial_json(
                json!({"name": "app", "visibility": "private",
                "description": "Mirror of https://gitlab.example.com/platform/app"}),
            ))
            .respond_with(
                ResponseTemplate::new(201).set_body_json(json!({"full_name": "acme/app"})),
            )
            .expect(1)
            .mount(&e.server)
            .await;
        permission(&e, "app", "admin").await;
        permission(&e, "lib", "none").await;
        Mock::given(method("PUT"))
            .and(path(format!(
                "{GH}/repos/acme/lib/collaborators/mirror-bot"
            )))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 77})))
            .expect(1)
            .mount(&e.server)
            .await;
        Mock::given(method("PATCH"))
            .and(path(format!("{GH}/user/repository_invitations/77")))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&e.server)
            .await;
        create(&e, 1, "app", 11).await;
        create(&e, 2, "lib", 12).await;

        let out = apply(&e.m, &e.gh, &spec(json!({})), &PushMirrorStatus::default())
            .await
            .unwrap();
        assert_eq!(out.group_id, Some(9));
        assert_eq!(out.projects, 2);
        assert_eq!(out.repositories_created, 1);
        assert_eq!(out.created, 2);
        assert!(out.failed.is_empty(), "{:?}", out.failed);
        let ids: Vec<i64> = out.mirrors.iter().map(|m| m.mirror_id).collect();
        assert_eq!(ids, [11, 12]);
        assert_eq!(out.mirrors[0].repository, "app");
        assert_eq!(out.mirrors[0].last_error, None);
    }

    #[tokio::test]
    async fn keeps_trusted_mirrors_and_updates_their_options() {
        let e = env().await;
        group(&e, json!([project(1, "app", "platform")])).await;
        mirrors(&e, 1, json!([mirror(&e, 11, "app", "finished")])).await;
        Mock::given(method("PUT"))
            .and(path(format!("{GL}/projects/1/remote_mirrors/11")))
            .and(body_partial_json(json!({"only_protected_branches": true})))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(mirror(&e, 11, "app", "finished")),
            )
            .expect(1)
            .mount(&e.server)
            .await;

        let prev = status(&e, vec![recorded(1, "app", 11)]);
        let out = apply(
            &e.m,
            &e.gh,
            &spec(json!({"onlyProtectedBranches": true})),
            &prev,
        )
        .await
        .unwrap();
        assert_eq!((out.created, out.updated), (0, 1));
        assert_eq!(
            out.mirrors[0].last_update_status.as_deref(),
            Some("finished")
        );
    }

    fn pushed(e: &Env, id: i64, repo: &str) -> Value {
        let mut m = mirror(e, id, repo, "finished");
        m["last_successful_update_at"] = json!("2026-12-09T00:00:00Z");
        m
    }

    async fn ghes_default(e: &Env, name: &str, branch: &str) {
        Mock::given(method("GET"))
            .and(path(format!("{GH}/repos/acme/{name}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"full_name": format!("acme/{name}"), "default_branch": branch}),
            ))
            .mount(&e.server)
            .await;
    }

    async fn set_default(e: &Env, name: &str, branch: &str, status: u16, times: u64) {
        Mock::given(method("PATCH"))
            .and(path(format!("{GH}/repos/acme/{name}")))
            .and(body_json(json!({"default_branch": branch})))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({})))
            .expect(times)
            .mount(&e.server)
            .await;
    }

    fn with_default(mut p: Value, branch: &str) -> Value {
        p["default_branch"] = json!(branch);
        p
    }

    #[tokio::test]
    async fn gives_ghes_the_gitlab_default_branch_after_a_push() {
        let e = env().await;
        group(
            &e,
            json!([
                with_default(project(1, "app", "platform"), "develop"),
                with_default(project(2, "lib", "platform"), "main"),
                with_default(project(3, "new", "platform"), "develop")
            ]),
        )
        .await;
        mirrors(&e, 1, json!([pushed(&e, 11, "app")])).await;
        mirrors(&e, 2, json!([pushed(&e, 12, "lib")])).await;
        mirrors(&e, 3, json!([mirror(&e, 13, "new", "started")])).await;
        ghes_default(&e, "app", "main").await;
        ghes_default(&e, "lib", "main").await;
        set_default(&e, "app", "develop", 200, 1).await;
        set_default(&e, "lib", "main", 200, 0).await;
        set_default(&e, "new", "develop", 200, 0).await;

        let prev = status(
            &e,
            vec![
                recorded(1, "app", 11),
                recorded(2, "lib", 12),
                recorded(3, "new", 13),
            ],
        );
        let out = apply(&e.m, &e.gh, &spec(json!({})), &prev).await.unwrap();
        let branches: Vec<Option<&str>> = out
            .mirrors
            .iter()
            .map(|m| m.default_branch.as_deref())
            .collect();
        assert_eq!(branches, [Some("develop"), Some("main"), None]);
    }

    #[tokio::test]
    async fn retries_the_default_branch_until_ghes_has_it() {
        let e = env().await;
        group(
            &e,
            json!([with_default(project(1, "app", "platform"), "develop")]),
        )
        .await;
        mirrors(&e, 1, json!([pushed(&e, 11, "app")])).await;
        ghes_default(&e, "app", "main").await;
        set_default(&e, "app", "develop", 422, 1).await;

        let prev = status(&e, vec![recorded(1, "app", 11)]);
        let out = apply(&e.m, &e.gh, &spec(json!({})), &prev).await.unwrap();
        assert!(out.failed.is_empty(), "{:?}", out.failed);
        assert_eq!(out.mirrors[0].default_branch, None);
    }

    #[tokio::test]
    async fn skips_a_default_branch_already_matched() {
        let e = env().await;
        group(
            &e,
            json!([with_default(project(1, "app", "platform"), "develop")]),
        )
        .await;
        mirrors(&e, 1, json!([pushed(&e, 11, "app")])).await;
        Mock::given(method("GET"))
            .and(path(format!("{GH}/repos/acme/app")))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&e.server)
            .await;

        let mut app = recorded(1, "app", 11);
        app.default_branch = Some("develop".into());
        let out = apply(&e.m, &e.gh, &spec(json!({})), &status(&e, vec![app]))
            .await
            .unwrap();
        assert_eq!(out.mirrors[0].default_branch.as_deref(), Some("develop"));
    }

    #[test]
    fn converts_gitlab_topics_to_github_names() {
        let t = |v: &[&str]| github_topics(&v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>());
        assert_eq!(
            t(&[
                "Rust",
                "Machine Learning",
                "c++",
                "--edge__case--",
                "rust",
                "백엔드",
                ""
            ]),
            ["c", "edge-case", "machine-learning", "rust"]
        );
        assert_eq!(t(&[&"a".repeat(60)]), ["a".repeat(50)]);
        assert_eq!(t(&[&format!("{}-b", "a".repeat(49))]), ["a".repeat(49)]);
        let many: Vec<String> = (0..30).map(|i| format!("t{i:02}")).collect();
        assert_eq!(github_topics(&many).len(), 20);
    }

    fn with_topics(mut p: Value, topics: &[&str]) -> Value {
        p["topics"] = json!(topics);
        p
    }

    async fn set_topics(e: &Env, name: &str, names: Value, status: u16, times: u64) {
        Mock::given(method("PUT"))
            .and(path(format!("{GH}/repos/acme/{name}/topics")))
            .and(body_json(json!({ "names": names })))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({})))
            .expect(times)
            .mount(&e.server)
            .await;
    }

    #[tokio::test]
    async fn gives_ghes_the_gitlab_topics_when_they_change() {
        let e = env().await;
        group(
            &e,
            json!([
                with_topics(project(1, "app", "platform"), &["Backend", "Rust"]),
                with_topics(project(2, "lib", "platform"), &["shared"]),
                project(3, "old", "platform"),
                project(4, "own", "platform"),
                with_topics(project(5, "gone", "platform"), &["x"])
            ]),
        )
        .await;
        for (id, repo) in [(1, "app"), (2, "lib"), (3, "old"), (4, "own"), (5, "gone")] {
            mirrors(&e, id, json!([mirror(&e, 10 + id, repo, "finished")])).await;
        }
        set_topics(&e, "app", json!(["backend", "rust"]), 200, 1).await;
        set_topics(&e, "lib", json!(["shared"]), 200, 0).await;
        set_topics(&e, "old", json!([]), 200, 1).await;
        set_topics(&e, "own", json!([]), 200, 0).await;
        set_topics(&e, "gone", json!(["x"]), 404, 1).await;

        let mut lib = recorded(2, "lib", 12);
        lib.topics = vec!["shared".into()];
        let mut old = recorded(3, "old", 13);
        old.topics = vec!["legacy".into()];
        let prev = status(
            &e,
            vec![
                recorded(1, "app", 11),
                lib,
                old,
                recorded(4, "own", 14),
                recorded(5, "gone", 15),
            ],
        );
        let out = apply(
            &e.m,
            &e.gh,
            &spec(json!({"syncOptions": {"topics": true}})),
            &prev,
        )
        .await
        .unwrap();
        assert!(out.failed.is_empty(), "{:?}", out.failed);
        let topics: BTreeMap<&str, Vec<&str>> = out
            .mirrors
            .iter()
            .map(|m| {
                (
                    m.repository.as_str(),
                    m.topics.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(
            topics,
            BTreeMap::from([
                ("app", vec!["backend", "rust"]),
                ("gone", vec![]),
                ("lib", vec!["shared"]),
                ("old", vec![]),
                ("own", vec![]),
            ])
        );
    }

    #[tokio::test]
    async fn leaves_topics_alone_when_topic_sync_is_off() {
        let e = env().await;
        group(
            &e,
            json!([with_topics(project(1, "app", "platform"), &["rust"])]),
        )
        .await;
        mirrors(&e, 1, json!([mirror(&e, 11, "app", "finished")])).await;
        set_topics(&e, "app", json!(["rust"]), 200, 0).await;

        let prev = status(&e, vec![recorded(1, "app", 11)]);
        let out = apply(&e.m, &e.gh, &spec(json!({})), &prev).await.unwrap();
        assert_eq!(out.mirrors[0].topics, Vec::<String>::new());
    }

    fn ids(mirrors: &[ProjectMirror]) -> Vec<(i64, i64)> {
        mirrors
            .iter()
            .map(|m| (m.project_id, m.mirror_id))
            .collect()
    }

    #[tokio::test]
    async fn a_stopped_pass_keeps_the_mirrors_it_made_and_the_ones_it_did_not_reach() {
        let e = env().await;
        group(
            &e,
            json!([project(1, "app", "platform"), project(2, "lib", "platform")]),
        )
        .await;
        mirrors(&e, 1, json!([])).await;
        repo(&e, "app", false).await;
        Mock::given(method("POST"))
            .and(path(format!("{GH}/orgs/acme/repos")))
            .respond_with(
                ResponseTemplate::new(201).set_body_json(json!({"full_name": "acme/app"})),
            )
            .mount(&e.server)
            .await;
        permission(&e, "app", "admin").await;
        create(&e, 1, "app", 11).await;
        Mock::given(method("GET"))
            .and(path(format!("{GL}/projects/2/remote_mirrors")))
            .respond_with(ResponseTemplate::new(502))
            .mount(&e.server)
            .await;

        let prev = status(&e, vec![recorded(2, "lib", 12), recorded(4, "gone", 14)]);
        let err = apply(&e.m, &e.gh, &spec(json!({})), &prev)
            .await
            .unwrap_err();
        assert_eq!(err.error.reason(), "GitLabError");
        assert_eq!(ids(&err.mirrors), [(1, 11), (2, 12), (4, 14)]);
    }

    #[tokio::test]
    async fn a_missing_group_keeps_every_recorded_mirror() {
        let e = env().await;
        Mock::given(method("GET"))
            .and(path(format!("{GL}/groups/platform")))
            .respond_with(ResponseTemplate::new(404))
            .mount(&e.server)
            .await;
        let prev = status(&e, vec![recorded(1, "app", 11)]);
        let err = apply(&e.m, &e.gh, &spec(json!({})), &prev)
            .await
            .unwrap_err();
        assert_eq!(ids(&err.mirrors), [(1, 11)]);
    }

    #[tokio::test]
    async fn a_ghes_rejection_skips_only_that_project() {
        let e = env().await;
        group(
            &e,
            json!([project(1, "app", "platform"), project(2, "lib", "platform")]),
        )
        .await;
        mirrors(&e, 1, json!([])).await;
        mirrors(&e, 2, json!([mirror(&e, 12, "lib", "finished")])).await;
        repo(&e, "app", false).await;
        Mock::given(method("POST"))
            .and(path(format!("{GH}/orgs/acme/repos")))
            .respond_with(
                ResponseTemplate::new(422)
                    .set_body_json(json!({"message": "name already exists on this account"})),
            )
            .mount(&e.server)
            .await;

        let prev = status(&e, vec![recorded(2, "lib", 12)]);
        let out = apply(&e.m, &e.gh, &spec(json!({})), &prev).await.unwrap();
        assert_eq!(out.failed.len(), 1);
        assert_eq!(out.failed[0].project, "platform/app");
        assert!(out.failed[0].reason.contains("422"), "{:?}", out.failed);
        assert_eq!(ids(&out.mirrors), [(2, 12)]);
    }

    #[tokio::test]
    async fn a_ghes_server_error_stops_the_pass() {
        let e = env().await;
        group(&e, json!([project(1, "app", "platform")])).await;
        mirrors(&e, 1, json!([])).await;
        Mock::given(method("GET"))
            .and(path(format!("{GH}/repos/acme/app")))
            .respond_with(ResponseTemplate::new(503))
            .mount(&e.server)
            .await;
        let err = apply(&e.m, &e.gh, &spec(json!({})), &PushMirrorStatus::default())
            .await
            .unwrap_err();
        assert_eq!(err.error.reason(), "GitHubError");
        assert_eq!(err.mirrors, Vec::<ProjectMirror>::new());
    }

    #[tokio::test]
    async fn a_server_error_removing_a_stale_mirror_stops_and_keeps_it() {
        let e = env().await;
        group(&e, json!([])).await;
        Mock::given(method("DELETE"))
            .and(path(format!("{GL}/projects/3/remote_mirrors/13")))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&e.server)
            .await;
        Mock::given(method("DELETE"))
            .and(path(format!("{GL}/projects/4/remote_mirrors/14")))
            .respond_with(ResponseTemplate::new(500))
            .mount(&e.server)
            .await;
        let prev = status(
            &e,
            vec![
                recorded(3, "old", 13),
                recorded(4, "gone", 14),
                recorded(5, "later", 15),
            ],
        );
        let err = apply(&e.m, &e.gh, &spec(json!({})), &prev)
            .await
            .unwrap_err();
        assert_eq!(err.error.reason(), "GitLabError");
        assert_eq!(ids(&err.mirrors), [(4, 14), (5, 15)]);
    }

    #[tokio::test]
    async fn a_topic_failure_never_loses_a_new_mirror() {
        let e = env().await;
        group(
            &e,
            json!([with_topics(project(1, "app", "platform"), &["rust"])]),
        )
        .await;
        mirrors(&e, 1, json!([])).await;
        repo(&e, "app", false).await;
        Mock::given(method("POST"))
            .and(path(format!("{GH}/orgs/acme/repos")))
            .respond_with(
                ResponseTemplate::new(201).set_body_json(json!({"full_name": "acme/app"})),
            )
            .mount(&e.server)
            .await;
        permission(&e, "app", "admin").await;
        create(&e, 1, "app", 11).await;
        set_topics(&e, "app", json!(["rust"]), 503, 1).await;

        let out = apply(
            &e.m,
            &e.gh,
            &spec(json!({"syncOptions": {"topics": true}})),
            &PushMirrorStatus::default(),
        )
        .await
        .unwrap();
        assert!(out.failed.is_empty(), "{:?}", out.failed);
        assert_eq!(ids(&out.mirrors), [(1, 11)]);
        assert_eq!(out.mirrors[0].topics, Vec::<String>::new());
    }

    #[tokio::test]
    async fn rechecks_access_when_the_last_push_failed() {
        let e = env().await;
        group(&e, json!([project(1, "app", "platform")])).await;
        mirrors(&e, 1, json!([mirror(&e, 11, "app", "failed")])).await;
        repo(&e, "app", true).await;
        permission(&e, "app", "write").await;

        let prev = status(&e, vec![recorded(1, "app", 11)]);
        let out = apply(&e.m, &e.gh, &spec(json!({})), &prev).await.unwrap();
        assert_eq!((out.created, out.updated), (0, 0));
        assert_eq!(out.mirrors[0].last_error.as_deref(), Some("push rejected"));
    }

    #[tokio::test]
    async fn replaces_mirrors_after_a_token_rotation_or_adoption() {
        let e = env().await;
        group(&e, json!([project(1, "app", "platform")])).await;
        mirrors(&e, 1, json!([mirror(&e, 11, "app", "finished")])).await;
        repo(&e, "app", true).await;
        permission(&e, "app", "admin").await;
        Mock::given(method("DELETE"))
            .and(path(format!("{GL}/projects/1/remote_mirrors/11")))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&e.server)
            .await;
        create(&e, 1, "app", 21).await;

        let mut prev = status(&e, vec![recorded(1, "app", 11)]);
        prev.credential_fingerprint = Some("old".into());
        let out = apply(&e.m, &e.gh, &spec(json!({})), &prev).await.unwrap();
        assert_eq!(out.created, 1);
        assert_eq!(out.mirrors[0].mirror_id, 21);
    }

    #[tokio::test]
    async fn skips_excluded_and_colliding_projects_and_removes_their_mirrors() {
        let e = env().await;
        group(
            &e,
            json!([
                project(1, "app", "platform/a"),
                project(2, "App", "platform/b"),
                project(3, "legacy", "platform")
            ]),
        )
        .await;
        Mock::given(method("DELETE"))
            .and(path(format!("{GL}/projects/3/remote_mirrors/13")))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&e.server)
            .await;

        let prev = status(&e, vec![recorded(3, "legacy", 13)]);
        let out = apply(
            &e.m,
            &e.gh,
            &spec(json!({"gitlab": {"group": "platform", "exclude": ["LEGACY"]}})),
            &prev,
        )
        .await
        .unwrap();
        assert_eq!(out.removed, 1);
        assert_eq!(out.projects, 2);
        assert_eq!(out.excluded.len(), 1);
        assert_eq!(out.excluded[0].project, "platform/legacy");
        assert_eq!(out.excluded[0].on_ghes, OnGhes::Unknown);
        assert_eq!(out.mirrors, Vec::<ProjectMirror>::new());
        let failed: Vec<&str> = out.failed.iter().map(|f| f.project.as_str()).collect();
        assert_eq!(failed, ["platform/a/app", "platform/b/App"]);
    }

    #[tokio::test]
    async fn reports_missing_repositories_and_keeps_the_recorded_mirror() {
        let e = env().await;
        group(&e, json!([project(1, "app", "platform")])).await;
        mirrors(&e, 1, json!([])).await;
        repo(&e, "app", false).await;

        let prev = status(&e, vec![recorded(1, "app", 11)]);
        let out = apply(
            &e.m,
            &e.gh,
            &spec(json!({"ghes": {"organization": "acme", "createRepositories": false, "visibility": "Internal"}})),
            &prev,
        )
        .await
        .unwrap();
        assert_eq!(out.failed.len(), 1);
        assert!(out.failed[0].reason.contains("createRepositories is false"));
        assert_eq!(out.mirrors, vec![recorded(1, "app", 11)]);
        assert_eq!(Visibility::Internal.as_str(), "internal");
    }

    #[tokio::test]
    async fn project_errors_are_reported_and_server_errors_stop() {
        let e = env().await;
        group(
            &e,
            json!([project(1, "app", "platform"), project(2, "lib", "platform")]),
        )
        .await;
        Mock::given(method("GET"))
            .and(path(format!("{GL}/projects/1/remote_mirrors")))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(json!({"message": "404 Project Not Found"})),
            )
            .mount(&e.server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{GL}/projects/2/remote_mirrors")))
            .and(query_param("page", "1"))
            .respond_with(ResponseTemplate::new(502))
            .mount(&e.server)
            .await;

        let err = apply(&e.m, &e.gh, &spec(json!({})), &PushMirrorStatus::default())
            .await
            .unwrap_err();
        assert_eq!(err.error.reason(), "GitLabError");
    }

    #[tokio::test]
    async fn a_missing_group_fails_the_pass() {
        let e = env().await;
        Mock::given(method("GET"))
            .and(path(format!("{GL}/groups/platform")))
            .respond_with(ResponseTemplate::new(404))
            .mount(&e.server)
            .await;
        let err = apply(&e.m, &e.gh, &spec(json!({})), &PushMirrorStatus::default())
            .await
            .unwrap_err();
        assert_eq!(err.error.reason(), "GroupNotFound");
    }

    #[tokio::test]
    async fn tells_migrated_projects_from_those_never_copied() {
        let e = env().await;
        let mut done = project(1, "done", "platform");
        done["web_url"] = json!("https://gitlab.example.com/platform/done");
        let mut other = project(2, "other", "platform");
        other["web_url"] = json!("https://gitlab.example.com/platform/other");
        group(
            &e,
            json!([
                done,
                other,
                project(3, "empty", "platform"),
                project(4, "absent", "platform"),
                project(5, "tiny", "platform")
            ]),
        )
        .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/repos"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"name": "Done", "size": 9, "pushed_at": "2026-12-01T00:00:00Z",
                 "description": "Mirror of https://gitlab.example.com/platform/done"},
                {"name": "other", "size": 9,
                 "description": "Mirror of https://gitlab.example.com/elsewhere/other"},
                {"name": "empty", "size": 0},
                {"name": "tiny", "size": 0}
            ])))
            .mount(&e.server)
            .await;
        branches(&e, "empty", json!([])).await;
        branches(&e, "tiny", json!([{"name": "main"}])).await;
        let exclude = ["done", "other", "empty", "absent", "tiny"];
        let out = apply(
            &e.m,
            &e.gh,
            &spec(json!({"gitlab": {"group": "platform", "exclude": exclude}})),
            &PushMirrorStatus::default(),
        )
        .await
        .unwrap();
        let present: Vec<&str> = out
            .excluded
            .iter()
            .filter(|x| matches!(x.on_ghes, OnGhes::Present { .. }))
            .map(|x| x.project.as_str())
            .collect();
        assert_eq!(present, ["platform/done", "platform/tiny"]);
        let of = |name: &str| {
            let found = out.excluded.iter().find(|x| x.repository == name);
            found.map(|x| x.on_ghes.clone()).unwrap()
        };
        assert_eq!(of("other"), OnGhes::Taken);
        assert_eq!(of("empty"), OnGhes::Missing);
        assert_eq!(of("absent"), OnGhes::Missing);
        let held: Vec<_> = out
            .sources
            .iter()
            .filter_map(|s| Some((s.repository.as_deref()?, s.pushed_at.as_deref())))
            .collect();
        assert_eq!(
            held,
            [("done", Some("2026-12-01T00:00:00Z")), ("tiny", None)]
        );
    }

    #[test]
    fn exclude_matches_paths_and_groups() {
        let ex = |e: &[&str]| {
            let excludes: Vec<String> = e.iter().map(|s| (*s).to_string()).collect();
            exclusion(&excludes, "platform/backend/api").is_some()
        };
        assert!(ex(&["API"]));
        assert!(ex(&["platform/backend/api"]));
        assert!(ex(&["platform"]));
        assert!(ex(&["Platform/Backend"]));
        assert!(!ex(&["plat"]));
        assert!(!ex(&["platform/back"]));
        assert!(!ex(&[]));
    }

    #[tokio::test]
    async fn mirrors_every_group() {
        let e = env().await;
        Mock::given(method("GET"))
            .and(path(format!("{GL}/projects")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id": 1, "path": "api", "path_with_namespace": "platform/api", "namespace": {"kind": "group"}},
                {"id": 2, "path": "web", "path_with_namespace": "frontend/web", "namespace": {"kind": "group"}},
                {"id": 3, "path": "notes", "path_with_namespace": "alice/notes", "namespace": {"kind": "user"}}
            ])))
            .mount(&e.server)
            .await;
        mirrors(&e, 1, json!([mirror(&e, 11, "api", "finished")])).await;
        mirrors(&e, 2, json!([mirror(&e, 12, "web", "finished")])).await;
        Mock::given(method("DELETE"))
            .and(path(format!("{GL}/projects/4/remote_mirrors/14")))
            .respond_with(ResponseTemplate::new(403))
            .mount(&e.server)
            .await;

        let mut api = recorded(1, "api", 11);
        api.project = "platform/api".into();
        let mut web = recorded(2, "web", 12);
        web.project = "frontend/web".into();
        let prev = status(&e, vec![api, web, recorded(4, "gone", 14)]);
        let out = apply(
            &e.m,
            &e.gh,
            &spec(json!({"gitlab": {"allGroups": true}})),
            &prev,
        )
        .await
        .unwrap();
        assert_eq!(out.group_id, None);
        let repos: Vec<&str> = out.mirrors.iter().map(|m| m.repository.as_str()).collect();
        assert_eq!(repos, ["web", "api", "gone"]);
        assert_eq!(out.removed, 0);
        assert_eq!(out.failed.len(), 1);
        assert!(out.failed[0].reason.contains("no longer mirrored"));
    }

    #[tokio::test]
    async fn an_invalid_source_fails() {
        let e = env().await;
        let mut s = spec(json!({}));
        s.gitlab.all_groups = true;
        let err = apply(&e.m, &e.gh, &s, &PushMirrorStatus::default())
            .await
            .unwrap_err();
        assert_eq!(err.error.reason(), "InvalidSpec");
    }

    #[tokio::test]
    async fn never_pushes_into_an_unrelated_repository() {
        let e = env().await;
        group(&e, json!([project(1, "app", "platform")])).await;
        mirrors(&e, 1, json!([mirror(&e, 11, "app", "finished")])).await;
        repo(&e, "app", true).await;
        branches(&e, "app", json!([{"name": "main"}])).await;

        let out = apply(&e.m, &e.gh, &spec(json!({})), &PushMirrorStatus::default())
            .await
            .unwrap();
        assert_eq!(out.created, 0);
        assert_eq!(out.mirrors, Vec::<ProjectMirror>::new());
        assert!(
            out.failed[0].reason.contains("adoptExistingRepositories"),
            "{:?}",
            out.failed
        );

        permission(&e, "app", "admin").await;
        Mock::given(method("DELETE"))
            .and(path(format!("{GL}/projects/1/remote_mirrors/11")))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&e.server)
            .await;
        create(&e, 1, "app", 21).await;
        let out = apply(
            &e.m,
            &e.gh,
            &spec(json!({"ghes": {"organization": "acme", "adoptExistingRepositories": true}})),
            &PushMirrorStatus::default(),
        )
        .await
        .unwrap();
        assert_eq!(out.created, 1);
        assert_eq!(out.mirrors[0].mirror_id, 21);
    }

    #[tokio::test]
    async fn remove_deletes_every_recorded_mirror() {
        let e = env().await;
        for (project_id, mirror_id) in [(1, 11), (2, 12)] {
            Mock::given(method("DELETE"))
                .and(path(format!(
                    "{GL}/projects/{project_id}/remote_mirrors/{mirror_id}"
                )))
                .respond_with(ResponseTemplate::new(204))
                .expect(1)
                .mount(&e.server)
                .await;
        }
        let prev = status(&e, vec![recorded(1, "app", 11), recorded(2, "lib", 12)]);
        assert_eq!(remove(&e.m, &prev).await.unwrap(), 2);
    }
}
