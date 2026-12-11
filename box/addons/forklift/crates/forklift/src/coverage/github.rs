//! The GitHub REST and GraphQL APIs behind the crawl, as GitHub Enterprise
//! Server (3.x) and github.com serve them.

use reqwest::header::{HeaderName, HeaderValue};
use serde::Deserialize;
use serde_json::json;

use crate::coverage::client::{ApiClient, get_pages, header_value};
use crate::coverage::source::{
    RawBlobHit, RawBranch, RawCommit, RawProject, RepoRef, SourceClient,
};
use crate::coverage::views::path_escape;
use crate::coverage::{Error, Res};

/// The REST API version every path here was written against. GHES has served
/// it since 3.9.
const API_VERSION: &str = "2022-11-28";

/// Asks the contents endpoint for the file bytes instead of a base64 envelope,
/// which also lifts the 1 MB envelope limit.
const RAW_MEDIA_TYPE: &str = "application/vnd.github.raw+json";

/// Bounds GraphQL branch pagination, as `MAX_PAGES` does for REST.
const MAX_BRANCH_PAGES: usize = 50;

/// The headers GitHub requires on every call: it refuses a request without a
/// User-Agent.
pub(crate) fn default_headers() -> Vec<(HeaderName, HeaderValue)> {
    vec![
        (
            reqwest::header::ACCEPT,
            HeaderValue::from_static("application/vnd.github+json"),
        ),
        (
            HeaderName::from_static("x-github-api-version"),
            HeaderValue::from_static(API_VERSION),
        ),
        (
            reqwest::header::USER_AGENT,
            header_value(&format!("forklift/{}", crate::version::VERSION)),
        ),
    ]
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Repo {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    full_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    default_branch: Option<String>,
    #[serde(default)]
    topics: Option<Vec<String>>,
    #[serde(default)]
    pushed_at: Option<String>,
    #[serde(default)]
    archived: bool,
}

impl From<Repo> for RawProject {
    fn from(r: Repo) -> Self {
        Self {
            id: r.id,
            path_with_namespace: r.full_name,
            web_url: r.html_url,
            default_branch: r.default_branch.unwrap_or_default(),
            topics: r.topics.unwrap_or_default(),
            last_activity_at: r.pushed_at.unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Tree {
    #[serde(default)]
    tree: Vec<TreeEntry>,
    #[serde(default)]
    truncated: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct TreeEntry {
    #[serde(default, rename = "type")]
    entry_type: String,
    #[serde(default)]
    path: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct CodeSearch {
    #[serde(default)]
    items: Vec<CodeSearchItem>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct CodeSearchItem {
    #[serde(default)]
    path: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Commit {
    #[serde(default)]
    sha: String,
    #[serde(default)]
    html_url: String,
    #[serde(default, rename = "commit")]
    detail: CommitDetail,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct CommitDetail {
    #[serde(default)]
    message: String,
    #[serde(default)]
    author: Option<Signature>,
    #[serde(default)]
    committer: Option<Signature>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Signature {
    #[serde(default)]
    name: String,
    #[serde(default)]
    date: String,
}

#[derive(Debug, Default, Deserialize)]
struct GraphQlResponse {
    #[serde(default)]
    data: Option<RefsData>,
    #[serde(default)]
    errors: Vec<GraphQlError>,
}

#[derive(Debug, Default, Deserialize)]
struct GraphQlError {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Default, Deserialize)]
struct RefsData {
    repository: Option<RefsRepository>,
}

#[derive(Debug, Default, Deserialize)]
struct RefsRepository {
    refs: Option<Refs>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Refs {
    page_info: PageInfo,
    #[serde(default)]
    nodes: Vec<RefNode>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RefNode {
    name: String,
    target: Option<RefTarget>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefTarget {
    #[serde(default)]
    oid: String,
    #[serde(default)]
    committed_date: Option<String>,
}

/// Branch names and their tip commits with commit dates, in one GraphQL call
/// per 100 branches. REST lists branches without dates, which would cost a
/// commit lookup per branch.
const BRANCHES_QUERY: &str = r#"query($owner: String!, $name: String!, $cursor: String) {
  repository(owner: $owner, name: $name) {
    refs(refPrefix: "refs/heads/", first: 100, after: $cursor) {
      pageInfo { hasNextPage endCursor }
      nodes { name target { oid ... on Commit { committedDate } } }
    }
  }
}"#;

/// Escapes "owner/name" segment by segment, keeping the slash GitHub routes on.
fn repo_path(repo: RepoRef<'_>) -> Res<String> {
    let (owner, name) = split_repo(repo.path)?;
    Ok(format!(
        "repos/{}/{}",
        path_escape(owner),
        path_escape(name)
    ))
}

fn split_repo(path: &str) -> Res<(&str, &str)> {
    match path.split_once('/') {
        Some((owner, name)) if !owner.is_empty() && !name.is_empty() && !name.contains('/') => {
            Ok((owner, name))
        }
        _ => Err(Error::NotFound),
    }
}

/// Escapes a file path segment by segment, so its slashes stay path separators.
fn escape_file_path(path: &str) -> String {
    path.split('/')
        .map(|s| path_escape(s).replace('+', "%20"))
        .collect::<Vec<_>>()
        .join("/")
}

fn is_commit_sha(rev: &str) -> bool {
    rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) async fn list_projects(c: &ApiClient) -> Res<Vec<RawProject>> {
    let all: Vec<Repo> = get_pages(c, "user/repos?per_page=100&sort=full_name").await?;
    Ok(all
        .into_iter()
        .filter(|r| !r.archived)
        .map(RawProject::from)
        .collect())
}

pub(crate) async fn get_project(c: &ApiClient, path: &str) -> Res<RawProject> {
    let repo: Repo = c.get_json(&repo_path(RepoRef { id: 0, path })?).await?;
    Ok(repo.into())
}

pub(crate) async fn list_branches(s: &SourceClient, repo: RepoRef<'_>) -> Res<Vec<RawBranch>> {
    let (owner, name) = split_repo(repo.path)?;
    let mut out: Vec<RawBranch> = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_BRANCH_PAGES {
        let body = json!({
            "query": BRANCHES_QUERY,
            "variables": {"owner": owner, "name": name, "cursor": cursor},
        });
        let resp: GraphQlResponse = s.api.post_json(&s.graphql_url, &body).await?;
        if let Some(e) = resp.errors.first() {
            if e.kind == "NOT_FOUND" {
                return Err(Error::NotFound);
            }
            return Err(Error::Msg(format!("github GraphQL: {}", e.message)));
        }
        let Some(refs) = resp.data.and_then(|d| d.repository).and_then(|r| r.refs) else {
            return Err(Error::NotFound);
        };
        for node in refs.nodes {
            let target = node.target.unwrap_or_default();
            out.push(RawBranch {
                name: node.name,
                sha: target.oid,
                committed_date: target.committed_date.unwrap_or_default(),
            });
        }
        if !refs.page_info.has_next_page {
            break;
        }
        cursor = refs.page_info.end_cursor;
        if cursor.is_none() {
            break;
        }
    }
    Ok(out)
}

/// Resolves a branch, tag or "HEAD" to its commit through a query parameter,
/// which carries a ref with slashes where a path segment would not.
async fn resolve_sha(c: &ApiClient, repo: RepoRef<'_>, rev: &str) -> Res<String> {
    if is_commit_sha(rev) {
        return Ok(rev.to_string());
    }
    let commits: Vec<Commit> = c
        .get_json(&format!(
            "{}/commits?sha={}&per_page=1",
            repo_path(repo)?,
            path_escape(rev)
        ))
        .await?;
    commits
        .into_iter()
        .next()
        .map(|c| c.sha)
        .filter(|s| !s.is_empty())
        .ok_or(Error::NotFound)
}

pub(crate) async fn tree(c: &ApiClient, repo: RepoRef<'_>, rev: &str) -> Res<Vec<String>> {
    let sha = resolve_sha(c, repo, rev).await?;
    let tree: Tree = c
        .get_json(&format!("{}/git/trees/{sha}?recursive=1", repo_path(repo)?))
        .await?;
    if tree.truncated {
        tracing::warn!(
            repo = repo.path,
            rev,
            "coverage: github truncated the tree listing; files past the limit are not read"
        );
    }
    Ok(tree
        .tree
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
    c.get_text_as(
        &format!(
            "{}/contents/{}?ref={}",
            repo_path(repo)?,
            escape_file_path(path),
            path_escape(rev)
        ),
        Some(RAW_MEDIA_TYPE),
    )
    .await
}

/// Code search returns paths without contents, so each hit leaves `data` empty
/// and the caller reads the files it keeps.
pub(crate) async fn search(c: &ApiClient, repo: RepoRef<'_>) -> Res<Vec<RawBlobHit>> {
    split_repo(repo.path)?;
    let found: CodeSearch = c
        .get_json(&format!(
            "search/code?q={}&per_page=100",
            path_escape(&format!("forklift repo:{}", repo.path))
        ))
        .await?;
    Ok(found
        .items
        .into_iter()
        .map(|i| RawBlobHit {
            path: i.path,
            data: None,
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
            "{}/commits?sha={}&per_page=1",
            repo_path(repo)?,
            path_escape(rev)
        ))
        .await?;
    Ok(commits.into_iter().next().map(|c| {
        let author = c.detail.author.unwrap_or_default();
        let committed = c.detail.committer.unwrap_or_default();
        RawCommit {
            short_id: c.sha.chars().take(7).collect(),
            title: c
                .detail
                .message
                .lines()
                .next()
                .unwrap_or_default()
                .to_string(),
            author_name: author.name,
            committed_date: if committed.date.is_empty() {
                author.date
            } else {
                committed.date
            },
            web_url: c.html_url,
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::{escape_file_path, is_commit_sha, split_repo};

    #[test]
    fn escape_file_path_keeps_separators() {
        assert_eq!(
            escape_file_path(".github/workflows/build ci.yml"),
            ".github/workflows/build%20ci.yml"
        );
    }

    #[test]
    fn split_repo_wants_owner_and_name() {
        assert!(split_repo("team/app").is_ok());
        assert!(split_repo("team").is_err());
        assert!(split_repo("team/app/extra").is_err());
    }

    #[test]
    fn commit_sha_shape() {
        assert!(is_commit_sha("0123456789abcdef0123456789abcdef01234567"));
        assert!(!is_commit_sha("main"));
    }
}

#[cfg(test)]
mod scan_tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use serde_json::{Value, json};
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    use crate::coverage::scan::tests::{HOST, install_crypto_provider, new_mem_store, with_host};
    use crate::coverage::types::{STATE_APPLIED, STATE_NOT_APPLIED};
    use crate::coverage::{Provider, Scanner, ScannerOptions, Store};

    struct FakeRepo {
        id: i64,
        full_name: &'static str,
        archived: bool,
        topics: Vec<&'static str>,
        /// branch name to its files, path to body.
        branches: Vec<(&'static str, Vec<(&'static str, String)>)>,
    }

    /// The GitHub Enterprise Server endpoints the scanner calls, under /api/v3
    /// and /api/graphql. Every branch tip gets a distinct 40-hex sha, so a read
    /// by branch name is told apart from a read pinned to the commit.
    struct FakeGitHub {
        base: String,
        repos: Vec<FakeRepo>,
    }

    fn sha(repo: usize, branch: usize) -> String {
        format!("{:040x}", (repo + 1) * 1000 + branch + 1)
    }

    impl FakeGitHub {
        fn repo(&self, owner: &str, name: &str) -> Option<(usize, &FakeRepo)> {
            let full = format!("{owner}/{name}");
            self.repos
                .iter()
                .enumerate()
                .find(|(_, r)| r.full_name == full)
        }

        fn repo_json(&self, r: &FakeRepo) -> Value {
            json!({
                "id": r.id,
                "full_name": r.full_name,
                "html_url": format!("{}/{}", self.base, r.full_name),
                "default_branch": "main",
                "topics": r.topics,
                "pushed_at": "2026-12-01T00:00:00Z",
                "archived": r.archived,
            })
        }

        /// Resolves a branch name or a sha to (branch index), as GitHub does.
        fn branch_of(ri: usize, r: &FakeRepo, rev: &str) -> Option<usize> {
            r.branches
                .iter()
                .enumerate()
                .find(|(bi, (name, _))| *name == rev || sha(ri, *bi) == rev)
                .map(|(bi, _)| bi)
        }

        fn graphql(&self, req: &Request) -> ResponseTemplate {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
            let owner = body["variables"]["owner"].as_str().unwrap_or_default();
            let name = body["variables"]["name"].as_str().unwrap_or_default();
            let Some((ri, r)) = self.repo(owner, name) else {
                return ResponseTemplate::new(200).set_body_json(json!({
                    "data": {"repository": null},
                    "errors": [{"type": "NOT_FOUND", "message": "Could not resolve to a Repository"}],
                }));
            };
            let nodes: Vec<Value> = r
                .branches
                .iter()
                .enumerate()
                .map(|(bi, (b, _))| {
                    json!({"name": b, "target": {"oid": sha(ri, bi), "committedDate": "2026-12-01T00:00:00Z"}})
                })
                .collect();
            ResponseTemplate::new(200).set_body_json(json!({
                "data": {"repository": {"refs": {
                    "pageInfo": {"hasNextPage": false, "endCursor": null},
                    "nodes": nodes,
                }}}
            }))
        }
    }

    impl Respond for FakeGitHub {
        fn respond(&self, req: &Request) -> ResponseTemplate {
            if req.headers.get("user-agent").is_none() {
                return ResponseTemplate::new(403).set_body_string("missing user agent");
            }
            if req
                .headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                != Some("Bearer test-token")
            {
                return ResponseTemplate::new(401);
            }
            let path = percent_encoding::percent_decode_str(req.url.path())
                .decode_utf8_lossy()
                .into_owned();
            if path == "/api/graphql" {
                return self.graphql(req);
            }
            let query: HashMap<String, String> = req.url.query_pairs().into_owned().collect();
            if path == "/api/v3/user/repos" {
                // Two pages, linked the way GitHub links them.
                let page = query.get("page").map_or("1", String::as_str);
                let (slice, next) = if page == "1" {
                    (&self.repos[..1], true)
                } else {
                    (&self.repos[1..], false)
                };
                let out: Vec<Value> = slice.iter().map(|r| self.repo_json(r)).collect();
                let mut resp = ResponseTemplate::new(200).set_body_json(out);
                if next {
                    resp = resp.insert_header(
                        "link",
                        format!(
                            r#"<{}/api/v3/user/repos?per_page=100&sort=full_name&page=2>; rel="next""#,
                            self.base
                        )
                        .as_str(),
                    );
                }
                return resp;
            }
            let Some(rest) = path.strip_prefix("/api/v3/repos/") else {
                return ResponseTemplate::new(404);
            };
            let mut parts = rest.splitn(3, '/');
            let (owner, name) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            let tail = parts.next().unwrap_or("");
            let Some((ri, r)) = self.repo(owner, name) else {
                return ResponseTemplate::new(404);
            };
            if tail.is_empty() {
                return ResponseTemplate::new(200).set_body_json(self.repo_json(r));
            }
            if tail == "commits" {
                let rev = query.get("sha").cloned().unwrap_or_default();
                let Some(bi) = Self::branch_of(ri, r, &rev) else {
                    return ResponseTemplate::new(404);
                };
                return ResponseTemplate::new(200).set_body_json(json!([{
                    "sha": sha(ri, bi),
                    "html_url": format!("{}/{}/commit/{}", self.base, r.full_name, sha(ri, bi)),
                    "commit": {
                        "message": "wire forklift\n\nbody",
                        "author": {"name": "dev", "date": "2026-12-01T00:00:00Z"},
                        "committer": {"name": "dev", "date": "2026-12-02T00:00:00Z"},
                    },
                }]));
            }
            if let Some(rev) = tail.strip_prefix("git/trees/") {
                // Only commit shas are accepted, as the scanner always pins them.
                let Some(bi) = r
                    .branches
                    .iter()
                    .enumerate()
                    .find(|(bi, _)| sha(ri, *bi) == rev)
                    .map(|(bi, _)| bi)
                else {
                    return ResponseTemplate::new(404);
                };
                let tree: Vec<Value> = r.branches[bi]
                    .1
                    .iter()
                    .map(|(p, _)| json!({"path": p, "type": "blob"}))
                    .chain(std::iter::once(json!({"path": ".github", "type": "tree"})))
                    .collect();
                return ResponseTemplate::new(200)
                    .set_body_json(json!({"sha": rev, "tree": tree, "truncated": false}));
            }
            if let Some(file) = tail.strip_prefix("contents/") {
                let accept = req
                    .headers
                    .get("accept")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default();
                if !accept.contains("raw") {
                    return ResponseTemplate::new(415);
                }
                let rev = query.get("ref").cloned().unwrap_or_default();
                let Some(bi) = Self::branch_of(ri, r, &rev) else {
                    return ResponseTemplate::new(404);
                };
                return match r.branches[bi].1.iter().find(|(p, _)| *p == file) {
                    Some((_, body)) => ResponseTemplate::new(200).set_body_string(body.clone()),
                    None => ResponseTemplate::new(404),
                };
            }
            ResponseTemplate::new(404)
        }
    }

    async fn fake_github(repos: Vec<FakeRepo>) -> MockServer {
        install_crypto_provider();
        let srv = MockServer::start().await;
        Mock::given(any())
            .respond_with(FakeGitHub {
                base: srv.uri(),
                repos,
            })
            .mount(&srv)
            .await;
        srv
    }

    fn github_scanner(srv: &MockServer) -> Arc<Scanner> {
        Scanner::new(ScannerOptions {
            store: new_mem_store(with_host(HOST)) as Arc<dyn Store>,
            enabled: true,
            provider: Provider::GitHub,
            git_url: srv.uri(),
            git_token: "test-token".to_string(),
            forklift_host: format!("https://{HOST}"),
        })
    }

    #[tokio::test]
    async fn scan_reads_github_enterprise() {
        let srv = fake_github(vec![
            FakeRepo {
                id: 1,
                full_name: "acme/checkout-api",
                archived: false,
                topics: vec![],
                branches: vec![(
                    "main",
                    vec![
                        (
                            ".github/workflows/build.yml",
                            format!("jobs:\n  build:\n    container: {HOST}/docker/base:1\n"),
                        ),
                        (".npmrc", format!("registry=https://{HOST}/npm/npmjs/\n")),
                    ],
                )],
            },
            FakeRepo {
                id: 2,
                full_name: "platform/worker",
                archived: false,
                topics: vec![],
                branches: vec![
                    (
                        "main",
                        vec![(".github/workflows/ci.yaml", "jobs: {}\n".to_string())],
                    ),
                    (
                        "feature/forklift",
                        vec![
                            (
                                ".github/workflows/ci.yaml",
                                format!("env:\n  REGISTRY: {HOST}/docker\n"),
                            ),
                            (
                                "pom.xml",
                                format!("<url>https://{HOST}/maven/central/</url>"),
                            ),
                        ],
                    ),
                ],
            },
            FakeRepo {
                id: 3,
                full_name: "legacy/old",
                archived: true,
                topics: vec![],
                branches: vec![("main", vec![])],
            },
            FakeRepo {
                id: 4,
                full_name: "data/etl",
                archived: false,
                topics: vec!["forklift.excluded"],
                branches: vec![("main", vec![])],
            },
        ])
        .await;
        let scanner = github_scanner(&srv);
        scanner.scan("tester").await.expect("Scan");

        let overview = scanner.overview();
        assert_eq!(overview.provider, Provider::GitHub);
        let by: HashMap<String, _> = overview
            .projects
            .iter()
            .map(|p| (p.path.clone(), p.clone()))
            .collect();
        assert!(
            !by.contains_key("legacy/old"),
            "an archived repository was scanned"
        );
        assert_eq!(
            overview
                .excluded_projects
                .iter()
                .map(|p| p.path.as_str())
                .collect::<Vec<_>>(),
            vec!["data/etl"],
            "the topic exclusion works on GitHub topics"
        );

        let got = &by["acme/checkout-api"];
        assert_eq!(got.applied, STATE_APPLIED, "{got:?}");
        assert_eq!(got.format, "docker/npm");
        assert_eq!(got.group, "acme");
        assert!(got.web_url.ends_with("/acme/checkout-api"));

        let got = &by["platform/worker"];
        assert_eq!(got.applied, STATE_APPLIED, "{got:?}");
        assert_eq!(got.branch, "feature/forklift");
        assert_eq!(got.on_default, Some(false));

        let pipeline = scanner
            .pipeline("platform/worker", "")
            .await
            .expect("Pipeline");
        assert_eq!(pipeline.ref_, "feature/forklift");
        assert_eq!(
            pipeline
                .files
                .iter()
                .map(|f| f.path.as_str())
                .collect::<Vec<_>>(),
            vec![".github/workflows/ci.yaml"],
            "only the workflow is a CI definition"
        );
        assert!(pipeline.files[0].matches_forklift);

        let commit = scanner
            .last_commit("platform/worker")
            .await
            .expect("LastCommit")
            .expect("a commit");
        assert_eq!(commit.ref_, "feature/forklift");
        assert_eq!(commit.short_id.len(), 7);
        assert_eq!(commit.title, "wire forklift");
        assert_eq!(commit.author_name, "dev");

        let detail = scanner
            .project_detail("data/etl")
            .await
            .expect("ProjectDetail");
        assert!(!detail.scanned);
        assert_eq!(detail.project.applied, STATE_NOT_APPLIED);
    }

    #[tokio::test]
    async fn project_detail_looks_up_an_unscanned_github_repository() {
        let srv = fake_github(vec![
            FakeRepo {
                id: 7,
                full_name: "team/new",
                archived: false,
                topics: vec![],
                branches: vec![("main", vec![])],
            },
            FakeRepo {
                id: 8,
                full_name: "team/other",
                archived: false,
                topics: vec![],
                branches: vec![("main", vec![])],
            },
        ])
        .await;
        let detail = github_scanner(&srv)
            .project_detail("team/new")
            .await
            .expect("ProjectDetail");
        assert_eq!(detail.project.path, "team/new");
        assert_eq!(detail.project.id, 7);
    }
}
