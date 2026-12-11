//! The GitLab REST API (v4) behind the crawl.

use serde::Deserialize;

use crate::coverage::Res;
use crate::coverage::client::{ApiClient, get_pages};
use crate::coverage::source::{RawBlobHit, RawBranch, RawCommit, RawProject, RepoRef};
use crate::coverage::views::path_escape;

#[derive(Debug, Clone, Default, Deserialize)]
struct Project {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    path_with_namespace: String,
    #[serde(default)]
    web_url: String,
    #[serde(default)]
    default_branch: Option<String>,
    #[serde(default)]
    topics: Vec<String>,
    #[serde(default)]
    last_activity_at: String,
}

impl From<Project> for RawProject {
    fn from(p: Project) -> Self {
        Self {
            id: p.id,
            path_with_namespace: p.path_with_namespace,
            web_url: p.web_url,
            default_branch: p.default_branch.unwrap_or_default(),
            topics: p.topics,
            last_activity_at: p.last_activity_at,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Branch {
    #[serde(default)]
    name: String,
    #[serde(default)]
    commit: BranchCommit,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct BranchCommit {
    #[serde(default)]
    committed_date: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct TreeEntry {
    #[serde(default, rename = "type")]
    entry_type: String,
    #[serde(default)]
    path: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct BlobHit {
    #[serde(default)]
    path: String,
    #[serde(default)]
    data: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Commit {
    #[serde(default)]
    short_id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    author_name: String,
    #[serde(default)]
    committed_date: String,
    #[serde(default)]
    web_url: String,
}

pub(crate) async fn list_projects(c: &ApiClient) -> Res<Vec<RawProject>> {
    let all: Vec<Project> = get_pages(
        c,
        "projects?per_page=100&archived=false&membership=true&simple=false",
    )
    .await?;
    Ok(all.into_iter().map(RawProject::from).collect())
}

pub(crate) async fn get_project(c: &ApiClient, path: &str) -> Res<RawProject> {
    let p: Project = c
        .get_json(&format!("projects/{}", path_escape(path)))
        .await?;
    Ok(p.into())
}

pub(crate) async fn list_branches(c: &ApiClient, repo: RepoRef<'_>) -> Res<Vec<RawBranch>> {
    let branches: Vec<Branch> = get_pages(
        c,
        &format!("projects/{}/repository/branches?per_page=100", repo.id),
    )
    .await?;
    Ok(branches
        .into_iter()
        .map(|b| RawBranch {
            name: b.name,
            sha: String::new(),
            committed_date: b.commit.committed_date,
        })
        .collect())
}

pub(crate) async fn tree(c: &ApiClient, repo: RepoRef<'_>, rev: &str) -> Res<Vec<String>> {
    let entries: Vec<TreeEntry> = get_pages(
        c,
        &format!(
            "projects/{}/repository/tree?ref={}&recursive=true&per_page=100",
            repo.id,
            path_escape(rev)
        ),
    )
    .await?;
    Ok(entries
        .into_iter()
        .filter(|e| e.entry_type == "blob")
        .map(|e| e.path)
        .collect())
}

pub(crate) async fn read_file(
    c: &ApiClient,
    repo: RepoRef<'_>,
    path: &str,
    rev: &str,
) -> Res<String> {
    c.get_text(&format!(
        "projects/{}/repository/files/{}/raw?ref={}",
        repo.id,
        path_escape(path),
        path_escape(rev)
    ))
    .await
}

/// The blob-search endpoint answers for the default branch in one call and
/// returns each hit's matching text.
pub(crate) async fn search(c: &ApiClient, repo: RepoRef<'_>) -> Res<Vec<RawBlobHit>> {
    let hits: Vec<BlobHit> = c
        .get_json(&format!(
            "projects/{}/search?scope=blobs&search=forklift&per_page=100",
            repo.id
        ))
        .await?;
    Ok(hits
        .into_iter()
        .map(|h| RawBlobHit {
            path: h.path,
            data: Some(h.data),
        })
        .collect())
}

pub(crate) async fn last_commit(
    c: &ApiClient,
    repo: RepoRef<'_>,
    rev: &str,
) -> Res<Option<RawCommit>> {
    let commits: Vec<Commit> = c
        .get_json(&format!(
            "projects/{}/repository/commits?ref_name={}&per_page=1",
            repo.id,
            path_escape(rev)
        ))
        .await?;
    Ok(commits.into_iter().next().map(|c| RawCommit {
        short_id: c.short_id,
        title: c.title,
        author_name: c.author_name,
        committed_date: c.committed_date,
        web_url: c.web_url,
    }))
}
