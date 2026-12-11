//! The provider-neutral view of a Git host the crawl reads: projects, branches,
//! trees, files and commits. Each provider maps its own API onto these.

use reqwest::header::{HeaderMap, HeaderValue};
use tokio_util::sync::CancellationToken;

use crate::coverage::client::{ApiClient, ApiOptions, header_value, new_api_client};
use crate::coverage::provider::Provider;
use crate::coverage::{Res, github, gitlab};

/// RawProject is the subset of a project, or a GitHub repository, the scan
/// reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RawProject {
    pub(crate) id: i64,
    /// The full path, "group/subgroup/name" on GitLab and "owner/name" on
    /// GitHub. This is the key every verdict, mute and exclusion is stored under.
    pub(crate) path_with_namespace: String,
    pub(crate) web_url: String,
    pub(crate) default_branch: String,
    pub(crate) topics: Vec<String>,
    pub(crate) last_activity_at: String,
}

impl RawProject {
    pub(crate) fn repo(&self) -> RepoRef<'_> {
        RepoRef {
            id: self.id,
            path: &self.path_with_namespace,
        }
    }
}

/// RepoRef addresses one project: GitLab by its numeric id, GitHub by its
/// owner/name path.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RepoRef<'a> {
    pub(crate) id: i64,
    pub(crate) path: &'a str,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RawBranch {
    pub(crate) name: String,
    /// The tip commit, when the provider reported it. Reads pinned to it are
    /// immune to a push landing mid-scan and to a ref name a URL cannot carry.
    pub(crate) sha: String,
    pub(crate) committed_date: String,
}

impl RawBranch {
    /// The revision to read the branch's files at.
    pub(crate) fn rev(&self) -> &str {
        if self.sha.is_empty() {
            &self.name
        } else {
            &self.sha
        }
    }
}

/// RawBlobHit is one search result. `data` is absent where the provider's
/// search returns paths only, and the caller reads the file itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RawBlobHit {
    pub(crate) path: String,
    pub(crate) data: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RawCommit {
    pub(crate) short_id: String,
    pub(crate) title: String,
    pub(crate) author_name: String,
    pub(crate) committed_date: String,
    pub(crate) web_url: String,
}

/// SourceClient is the crawl's view of one Git host.
pub struct SourceClient {
    pub(crate) provider: Provider,
    pub(crate) api: ApiClient,
    pub(crate) graphql_url: String,
}

/// Builds a client for `web_url`, the host's web base such as
/// https://git.example.com.
pub fn new_source_client(
    provider: Provider,
    web_url: &str,
    token: &str,
    cancel: CancellationToken,
) -> SourceClient {
    let mut headers = HeaderMap::new();
    match provider {
        Provider::GitLab => {
            if !token.is_empty() {
                headers.insert("PRIVATE-TOKEN", sensitive(token));
            }
        }
        Provider::GitHub => {
            if !token.is_empty() {
                headers.insert(
                    reqwest::header::AUTHORIZATION,
                    sensitive(&format!("Bearer {token}")),
                );
            }
            for (k, v) in github::default_headers() {
                headers.insert(k, v);
            }
        }
    }
    SourceClient {
        provider,
        api: new_api_client(ApiOptions {
            api_base_url: provider.api_base(web_url),
            headers,
            label: provider.as_str(),
            cancel,
        }),
        graphql_url: provider.graphql_url(web_url),
    }
}

fn sensitive(v: &str) -> HeaderValue {
    let mut h = header_value(v);
    h.set_sensitive(true);
    h
}

impl SourceClient {
    /// ConcurrencyStats reports the limiter's current and peak in-flight limit.
    pub fn concurrency_stats(&self) -> (i64, i64) {
        self.api.concurrency_stats()
    }

    /// Every project the token can see that is not archived. What is in scope
    /// is decided by the token, not by a setting.
    pub(crate) async fn list_projects(&self) -> Res<Vec<RawProject>> {
        match self.provider {
            Provider::GitLab => gitlab::list_projects(&self.api).await,
            Provider::GitHub => github::list_projects(&self.api).await,
        }
    }

    pub(crate) async fn get_project(&self, path: &str) -> Res<RawProject> {
        match self.provider {
            Provider::GitLab => gitlab::get_project(&self.api, path).await,
            Provider::GitHub => github::get_project(&self.api, path).await,
        }
    }

    pub(crate) async fn list_branches(&self, repo: RepoRef<'_>) -> Res<Vec<RawBranch>> {
        match self.provider {
            Provider::GitLab => gitlab::list_branches(&self.api, repo).await,
            Provider::GitHub => github::list_branches(self, repo).await,
        }
    }

    /// The blob paths of one revision, recursively.
    pub(crate) async fn tree(&self, repo: RepoRef<'_>, rev: &str) -> Res<Vec<String>> {
        match self.provider {
            Provider::GitLab => gitlab::tree(&self.api, repo, rev).await,
            Provider::GitHub => github::tree(&self.api, repo, rev).await,
        }
    }

    pub(crate) async fn read_file(&self, repo: RepoRef<'_>, path: &str, rev: &str) -> Res<String> {
        match self.provider {
            Provider::GitLab => gitlab::read_file(&self.api, repo, path, rev).await,
            Provider::GitHub => github::read_file(&self.api, repo, path, rev).await,
        }
    }

    /// Searches the default branch for files mentioning forklift.
    pub(crate) async fn search(&self, repo: RepoRef<'_>) -> Res<Vec<RawBlobHit>> {
        match self.provider {
            Provider::GitLab => gitlab::search(&self.api, repo).await,
            Provider::GitHub => github::search(&self.api, repo).await,
        }
    }

    /// The tip commit of `rev`, `None` when the ref has none.
    pub(crate) async fn last_commit(&self, repo: RepoRef<'_>, rev: &str) -> Res<Option<RawCommit>> {
        match self.provider {
            Provider::GitLab => gitlab::last_commit(&self.api, repo, rev).await,
            Provider::GitHub => github::last_commit(&self.api, repo, rev).await,
        }
    }
}
