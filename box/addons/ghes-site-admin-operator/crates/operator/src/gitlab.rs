//! GitLab REST API client for groups, projects, and push mirrors.

mod error;

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use reqwest::header::HeaderMap;
use reqwest::{Method, Response, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub use error::Error;

use crate::telemetry::metrics::RequestLabels;

const PER_PAGE: usize = 100;
const MAX_PAGES: usize = 500;
const DEFAULT_RETRY_AFTER: Duration = Duration::from_mins(1);

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Group {
    pub id: i64,
    pub full_path: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Project {
    pub id: i64,
    pub path: String,
    pub path_with_namespace: String,
    #[serde(default)]
    pub web_url: Option<String>,
    #[serde(default)]
    pub namespace: Option<Namespace>,
    /// Unset while the project has no branch.
    #[serde(default)]
    pub default_branch: Option<String>,
    #[serde(default)]
    pub topics: Vec<String>,
    #[serde(default)]
    pub last_activity_at: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Namespace {
    /// `group` or `user`.
    pub kind: String,
}

/// A push mirror as GitLab lists it. GitLab masks the credentials in `url`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RemoteMirror {
    pub id: i64,
    pub url: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub only_protected_branches: bool,
    #[serde(default)]
    pub keep_divergent_refs: Option<bool>,
    #[serde(default)]
    pub update_status: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub last_successful_update_at: Option<String>,
}

/// The push mirror settings the operator owns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MirrorOptions {
    pub enabled: bool,
    pub only_protected_branches: bool,
    pub keep_divergent_refs: bool,
}

impl MirrorOptions {
    pub fn matches(self, mirror: &RemoteMirror) -> bool {
        mirror.enabled == self.enabled
            && mirror.only_protected_branches == self.only_protected_branches
            && mirror.keep_divergent_refs.unwrap_or(false) == self.keep_divergent_refs
    }

    fn to_json(self) -> Value {
        json!({
            "enabled": self.enabled,
            "only_protected_branches": self.only_protected_branches,
            "keep_divergent_refs": self.keep_divergent_refs,
        })
    }
}

/// The token's user. GitLab includes `is_admin` only for administrators.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct User {
    pub username: String,
    #[serde(default)]
    pub is_admin: bool,
}

#[derive(Deserialize)]
struct CiSettings {
    #[serde(default)]
    ci_config_path: Option<String>,
}

#[derive(Deserialize)]
struct TreeEntry {
    name: String,
    /// `blob` or `tree`.
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Version {
    version: String,
}

#[derive(Deserialize)]
struct TokenInfo {
    #[serde(default)]
    scopes: Vec<String>,
}

pub struct Config {
    /// The GitLab base URL, such as `https://gitlab.example.com`.
    pub url: String,
    pub token: String,
    pub ca_file: Option<PathBuf>,
    pub timeout: Duration,
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    api: String,
    token: String,
    requests: Family<RequestLabels, Counter>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("api", &self.api)
            .finish_non_exhaustive()
    }
}

/// Percent-encodes a path segment, slashes included, as GitLab expects for
/// a namespaced ID such as `group%2Fsubgroup`.
fn seg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// The REST API root of a GitLab instance.
pub fn api_root(url: &str) -> String {
    let base = url.trim_end_matches('/');
    if base.ends_with("/api/v4") {
        base.to_string()
    } else {
        format!("{base}/api/v4")
    }
}

fn retry_after(headers: &HeaderMap) -> Duration {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<i64>().ok())
    };
    if let Some(secs) = header("retry-after") {
        return Duration::from_secs(secs.max(1).unsigned_abs());
    }
    if let Some(reset) = header("ratelimit-reset") {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        return Duration::from_secs((reset - now).max(1).unsigned_abs());
    }
    DEFAULT_RETRY_AFTER
}

/// The `message` or `error` of a GitLab error body. A structured message,
/// such as field validation errors, is kept as JSON.
fn error_message(body: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return body.chars().take(200).collect();
    };
    match v.get("message").or_else(|| v.get("error")) {
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => body.chars().take(200).collect(),
    }
}

impl Client {
    pub fn new(config: Config, requests: Family<RequestLabels, Counter>) -> Result<Self, Error> {
        let mut builder = reqwest::Client::builder()
            .timeout(config.timeout)
            .connect_timeout(Duration::from_secs(10))
            .user_agent(concat!(
                "ghes-site-admin-operator/",
                env!("CARGO_PKG_VERSION")
            ));
        if let Some(path) = &config.ca_file {
            let display = path.display().to_string();
            let pem = std::fs::read(path).map_err(|source| Error::CaFile {
                path: display.clone(),
                source,
            })?;
            for cert in
                reqwest::Certificate::from_pem_bundle(&pem).map_err(|source| Error::CaParse {
                    path: display.clone(),
                    source,
                })?
            {
                builder = builder.add_root_certificate(cert);
            }
        }
        Ok(Self {
            http: builder.build().map_err(Error::Client)?,
            api: api_root(&config.url),
            token: config.token,
            requests,
        })
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Response, Error> {
        let mut req = self
            .http
            .request(method.clone(), format!("{}{path}", self.api))
            .header("PRIVATE-TOKEN", &self.token);
        if let Some(body) = body {
            req = req.json(body);
        }
        let result = req.send().await;
        let code = result
            .as_ref()
            .map_or_else(|_| "error".to_string(), |r| r.status().as_u16().to_string());
        self.requests
            .get_or_create(&RequestLabels {
                method: method.as_str().to_string(),
                code,
            })
            .inc();
        let resp = result.map_err(|source| Error::Transport {
            method: method.to_string(),
            path: path.to_string(),
            source,
        })?;
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(Error::RateLimited {
                method: method.to_string(),
                path: path.to_string(),
                retry_after: retry_after(resp.headers()),
            });
        }
        let text = resp.text().await.unwrap_or_default();
        Err(Error::Api {
            method: method.to_string(),
            path: path.to_string(),
            status: status.as_u16(),
            message: error_message(&text),
        })
    }

    async fn json<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<T, Error> {
        let resp = self.send(method.clone(), path, body).await?;
        resp.json().await.map_err(|source| Error::Decode {
            method: method.to_string(),
            path: path.to_string(),
            source,
        })
    }

    /// Every page of a list. A list longer than `MAX_PAGES` pages fails
    /// instead of returning a part, since a missing project would lose its
    /// mirror.
    async fn pages<T: DeserializeOwned>(&self, path: &str) -> Result<Vec<T>, Error> {
        self.pages_up_to(path, MAX_PAGES).await
    }

    async fn pages_up_to<T: DeserializeOwned>(
        &self,
        path: &str,
        max_pages: usize,
    ) -> Result<Vec<T>, Error> {
        let sep = if path.contains('?') { '&' } else { '?' };
        let mut out = Vec::new();
        for page in 1..=max_pages {
            let items: Vec<T> = self
                .json(
                    Method::GET,
                    &format!("{path}{sep}per_page={PER_PAGE}&page={page}"),
                    None,
                )
                .await?;
            let last = items.len() < PER_PAGE;
            out.extend(items);
            if last {
                return Ok(out);
            }
        }
        Err(Error::TooManyPages {
            path: path.to_string(),
            pages: max_pages,
        })
    }

    /// The token's user, for the startup check.
    pub async fn current_user(&self) -> Result<User, Error> {
        self.json(Method::GET, "/user", None).await
    }

    /// The GitLab version, `None` when the instance hides it.
    pub async fn version(&self) -> Result<Option<String>, Error> {
        match self.json::<Version>(Method::GET, "/version", None).await {
            Ok(v) => Ok(Some(v.version)),
            Err(e) if e.is_not_found() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The scopes of the token. `None` when GitLab cannot tell, as for an
    /// instance older than the `personal_access_tokens/self` endpoint or a
    /// token type it does not cover.
    pub async fn token_scopes(&self) -> Result<Option<Vec<String>>, Error> {
        match self
            .json::<TokenInfo>(Method::GET, "/personal_access_tokens/self", None)
            .await
        {
            Ok(t) => Ok(Some(t.scopes)),
            Err(e) if matches!(e.status(), Some(403 | 404)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn get_group(&self, full_path: &str) -> Result<Option<Group>, Error> {
        match self
            .json(Method::GET, &format!("/groups/{}", seg(full_path)), None)
            .await
        {
            Ok(g) => Ok(Some(g)),
            Err(e) if e.is_not_found() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Every project of the group and its subgroups, archived ones included.
    pub async fn list_group_projects(&self, group_id: i64) -> Result<Vec<Project>, Error> {
        self.pages(&format!(
            "/groups/{group_id}/projects?include_subgroups=true&simple=true&order_by=id&sort=asc"
        ))
        .await
    }

    /// Every project in a group namespace the token can see, archived ones
    /// included. Projects in personal namespaces are left out.
    pub async fn list_all_group_projects(&self) -> Result<Vec<Project>, Error> {
        let projects: Vec<Project> = self
            .pages("/projects?simple=true&order_by=id&sort=asc")
            .await?;
        Ok(projects
            .into_iter()
            .filter(|p| p.namespace.as_ref().is_some_and(|n| n.kind == "group"))
            .collect())
    }

    /// The CI/CD configuration path set on the project, unset for the default.
    pub async fn ci_config_path(&self, project_id: i64) -> Result<Option<String>, Error> {
        let settings: CiSettings = self
            .json(Method::GET, &format!("/projects/{project_id}"), None)
            .await?;
        Ok(settings.ci_config_path.filter(|p| !p.is_empty()))
    }

    pub async fn has_file(&self, project_id: i64, file: &str, branch: &str) -> Result<bool, Error> {
        let path = format!(
            "/projects/{project_id}/repository/files/{}?ref={}",
            seg(file),
            seg(branch)
        );
        match self.send(Method::HEAD, &path, None).await {
            Ok(_) => Ok(true),
            Err(e) if e.is_not_found() => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// The names of the files in a directory, none when it does not exist.
    pub async fn list_files(
        &self,
        project_id: i64,
        dir: &str,
        branch: &str,
    ) -> Result<Vec<String>, Error> {
        let path = format!(
            "/projects/{project_id}/repository/tree?path={}&ref={}",
            seg(dir),
            seg(branch)
        );
        match self.pages::<TreeEntry>(&path).await {
            Ok(entries) => Ok(entries
                .into_iter()
                .filter(|e| e.kind == "blob")
                .map(|e| e.name)
                .collect()),
            Err(e) if e.is_not_found() => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    fn mirrors_path(project_id: i64) -> String {
        format!("/projects/{project_id}/remote_mirrors")
    }

    pub async fn list_remote_mirrors(&self, project_id: i64) -> Result<Vec<RemoteMirror>, Error> {
        self.pages(&Self::mirrors_path(project_id)).await
    }

    /// Creates a push mirror. `url` carries the push credentials, so it is
    /// never logged.
    pub async fn create_remote_mirror(
        &self,
        project_id: i64,
        url: &str,
        options: MirrorOptions,
    ) -> Result<RemoteMirror, Error> {
        let mut body = options.to_json();
        body["url"] = Value::from(url);
        self.json(Method::POST, &Self::mirrors_path(project_id), Some(&body))
            .await
    }

    pub async fn update_remote_mirror(
        &self,
        project_id: i64,
        mirror_id: i64,
        options: MirrorOptions,
    ) -> Result<RemoteMirror, Error> {
        self.json(
            Method::PUT,
            &format!("{}/{mirror_id}", Self::mirrors_path(project_id)),
            Some(&options.to_json()),
        )
        .await
    }

    /// Deletes a push mirror. A mirror or project that is already gone
    /// counts as deleted.
    pub async fn delete_remote_mirror(&self, project_id: i64, mirror_id: i64) -> Result<(), Error> {
        match self
            .send(
                Method::DELETE,
                &format!("{}/{mirror_id}", Self::mirrors_path(project_id)),
                None,
            )
            .await
        {
            Ok(_) => Ok(()),
            Err(e) if e.is_not_found() => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Starts a push now instead of waiting for the next change.
    pub async fn sync_remote_mirror(&self, project_id: i64, mirror_id: i64) -> Result<(), Error> {
        self.send(
            Method::POST,
            &format!("{}/{mirror_id}/sync", Self::mirrors_path(project_id)),
            None,
        )
        .await
        .map(drop)
    }
}

#[cfg(test)]
pub mod testing {
    use super::{Client, Config};
    use std::time::Duration;

    pub fn client(url: &str) -> Client {
        Client::new(
            Config {
                url: url.to_string(),
                token: "gitlab-test-token".into(),
                ca_file: None,
                timeout: Duration::from_secs(5),
            },
            prometheus_client::metrics::family::Family::default(),
        )
        .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_json, header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const OPTIONS: MirrorOptions = MirrorOptions {
        enabled: true,
        only_protected_branches: false,
        keep_divergent_refs: true,
    };

    fn mirror(id: i64) -> Value {
        json!({
            "id": id, "url": "https://*****:*****@github.example.com/acme/app.git",
            "enabled": true, "only_protected_branches": false, "keep_divergent_refs": true,
            "update_status": "finished", "last_error": null,
            "last_successful_update_at": "2026-12-01T00:00:00Z"
        })
    }

    async fn server() -> (MockServer, Client) {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let client = testing::client(&server.uri());
        (server, client)
    }

    #[test]
    fn api_root_appends_once() {
        assert_eq!(
            api_root("https://gitlab.example.com/"),
            "https://gitlab.example.com/api/v4"
        );
        assert_eq!(
            api_root("https://gitlab.example.com/api/v4"),
            "https://gitlab.example.com/api/v4"
        );
    }

    #[test]
    fn group_paths_encode_slashes() {
        assert_eq!(seg("platform/backend"), "platform%2Fbackend");
        assert_eq!(seg("a-b_c.d"), "a-b_c.d");
    }

    #[test]
    fn error_messages() {
        assert_eq!(
            error_message(r#"{"message":"404 Not Found"}"#),
            "404 Not Found"
        );
        assert_eq!(
            error_message(r#"{"message":{"url":["is blocked"]}}"#),
            r#"{"url":["is blocked"]}"#
        );
        assert_eq!(
            error_message(r#"{"error":"insufficient_scope"}"#),
            "insufficient_scope"
        );
        assert_eq!(error_message(r#"{"other":1}"#), r#"{"other":1}"#);
        assert_eq!(error_message("plain"), "plain");
    }

    #[test]
    fn retry_after_prefers_the_header() {
        let mut h = HeaderMap::new();
        assert_eq!(retry_after(&h), DEFAULT_RETRY_AFTER);
        h.insert("ratelimit-reset", "0".parse().unwrap());
        assert_eq!(retry_after(&h), Duration::from_secs(1));
        h.insert("retry-after", "7".parse().unwrap());
        assert_eq!(retry_after(&h), Duration::from_secs(7));
    }

    #[test]
    fn options_compare_with_a_listed_mirror() {
        let m: RemoteMirror = serde_json::from_value(mirror(1)).unwrap();
        assert!(OPTIONS.matches(&m));
        let paused = MirrorOptions {
            enabled: false,
            ..OPTIONS
        };
        assert!(!paused.matches(&m));
        let unset: RemoteMirror = serde_json::from_value(json!({"id": 2, "url": "u"})).unwrap();
        assert!(
            MirrorOptions {
                enabled: false,
                only_protected_branches: false,
                keep_divergent_refs: false
            }
            .matches(&unset)
        );
    }

    #[tokio::test]
    async fn sends_the_token_and_reads_the_user() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v4/user"))
            .and(header("private-token", "gitlab-test-token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"username": "bot"})))
            .mount(&server)
            .await;
        assert_eq!(
            client.current_user().await.unwrap(),
            User {
                username: "bot".into(),
                is_admin: false
            }
        );
    }

    #[tokio::test]
    async fn reads_the_version_and_token_scopes() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v4/version"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"version": "18.6.1-ee"})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v4/personal_access_tokens/self"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"scopes": ["api", "read_user"]})),
            )
            .mount(&server)
            .await;
        assert_eq!(
            client.version().await.unwrap().as_deref(),
            Some("18.6.1-ee")
        );
        assert_eq!(
            client.token_scopes().await.unwrap(),
            Some(vec!["api".to_string(), "read_user".to_string()])
        );

        server.reset().await;
        Mock::given(method("GET"))
            .and(path("/api/v4/version"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v4/personal_access_tokens/self"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        assert_eq!(client.version().await.unwrap(), None);
        assert_eq!(client.token_scopes().await.unwrap(), None);

        server.reset().await;
        Mock::given(method("GET"))
            .and(path("/api/v4/personal_access_tokens/self"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        assert!(client.token_scopes().await.is_err());
    }

    #[tokio::test]
    async fn group_lookup_maps_404() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v4/groups/platform%2Fbackend"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"id": 9, "full_path": "platform/backend"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v4/groups/missing"))
            .respond_with(
                ResponseTemplate::new(404).set_body_json(json!({"message": "404 Group Not Found"})),
            )
            .mount(&server)
            .await;
        assert_eq!(
            client.get_group("platform/backend").await.unwrap(),
            Some(Group {
                id: 9,
                full_path: "platform/backend".into()
            })
        );
        assert_eq!(client.get_group("missing").await.unwrap(), None);
    }

    #[tokio::test]
    async fn lists_projects_across_pages() {
        let (server, client) = server().await;
        let page1: Vec<Value> = (0..100)
            .map(|i| json!({"id": i, "path": format!("p{i}"), "path_with_namespace": format!("g/p{i}")}))
            .collect();
        Mock::given(method("GET"))
            .and(path("/api/v4/groups/9/projects"))
            .and(query_param("include_subgroups", "true"))
            .and(query_param("page", "1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(page1))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v4/groups/9/projects"))
            .and(query_param("page", "2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id": 100, "path": "last", "path_with_namespace": "g/last", "web_url": "https://gitlab.example.com/g/last"}
            ])))
            .mount(&server)
            .await;
        let projects = client.list_group_projects(9).await.unwrap();
        assert_eq!(projects.len(), 101);
        assert_eq!(projects[100].path, "last");
    }

    #[tokio::test]
    async fn lists_projects_of_every_group() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v4/projects"))
            .and(query_param("simple", "true"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id": 1, "path": "api", "path_with_namespace": "platform/api", "namespace": {"kind": "group"}},
                {"id": 2, "path": "notes", "path_with_namespace": "alice/notes", "namespace": {"kind": "user"}},
                {"id": 3, "path": "old", "path_with_namespace": "x/old"}
            ])))
            .mount(&server)
            .await;
        let projects = client.list_all_group_projects().await.unwrap();
        let ids: Vec<i64> = projects.iter().map(|p| p.id).collect();
        assert_eq!(ids, [1]);
    }

    #[tokio::test]
    async fn a_list_past_the_page_limit_fails() {
        let (server, client) = server().await;
        let full: Vec<Value> = (0..100).map(|i| json!({"id": i, "url": "u"})).collect();
        Mock::given(method("GET"))
            .and(path("/api/v4/projects/1/remote_mirrors"))
            .respond_with(ResponseTemplate::new(200).set_body_json(full))
            .mount(&server)
            .await;
        let err = client
            .pages_up_to::<RemoteMirror>("/projects/1/remote_mirrors", 2)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::TooManyPages { pages: 2, .. }),
            "{err:?}"
        );
        assert!(!err.is_transient());
    }

    #[tokio::test]
    async fn manages_remote_mirrors() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v4/projects/5/remote_mirrors"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([mirror(1)])))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v4/projects/5/remote_mirrors"))
            .and(body_json(json!({
                "url": "https://u:p@github.example.com/acme/app.git",
                "enabled": true, "only_protected_branches": false, "keep_divergent_refs": true
            })))
            .respond_with(ResponseTemplate::new(201).set_body_json(mirror(2)))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/v4/projects/5/remote_mirrors/2"))
            .and(body_json(OPTIONS.to_json()))
            .respond_with(ResponseTemplate::new(200).set_body_json(mirror(2)))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v4/projects/5/remote_mirrors/2/sync"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v4/projects/5/remote_mirrors/2"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v4/projects/5/remote_mirrors/3"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v4/projects/5/remote_mirrors/4"))
            .respond_with(ResponseTemplate::new(403))
            .mount(&server)
            .await;

        let listed = client.list_remote_mirrors(5).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].update_status.as_deref(), Some("finished"));
        let created = client
            .create_remote_mirror(5, "https://u:p@github.example.com/acme/app.git", OPTIONS)
            .await
            .unwrap();
        assert_eq!(created.id, 2);
        client.update_remote_mirror(5, 2, OPTIONS).await.unwrap();
        client.sync_remote_mirror(5, 2).await.unwrap();
        client.delete_remote_mirror(5, 2).await.unwrap();
        client.delete_remote_mirror(5, 3).await.unwrap();
        assert!(client.delete_remote_mirror(5, 4).await.is_err());
    }

    #[tokio::test]
    async fn maps_rate_limits_and_errors() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v4/projects/1/remote_mirrors"))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "4"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v4/projects/2/remote_mirrors"))
            .respond_with(
                ResponseTemplate::new(401).set_body_json(json!({"message": "401 Unauthorized"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v4/projects/3/remote_mirrors"))
            .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
            .mount(&server)
            .await;

        let err = client.list_remote_mirrors(1).await.unwrap_err();
        assert_eq!(err.retry_after(), Some(Duration::from_secs(4)));
        let err = client.list_remote_mirrors(2).await.unwrap_err();
        assert_eq!(err.status(), Some(401));
        assert!(err.to_string().contains("401 Unauthorized"), "{err}");
        let err = client.list_remote_mirrors(3).await.unwrap_err();
        assert!(matches!(err, Error::Decode { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn transport_errors_are_transient() {
        crate::install_crypto_provider();
        let client = testing::client("http://127.0.0.1:1");
        let err = client.current_user().await.unwrap_err();
        assert!(err.is_transient(), "{err:?}");
    }

    #[test]
    fn missing_ca_file_fails() {
        let err = Client::new(
            Config {
                url: "https://gitlab.example.com".into(),
                token: "t".into(),
                ca_file: Some(PathBuf::from("/nonexistent/ca.pem")),
                timeout: Duration::from_secs(1),
            },
            Family::default(),
        )
        .unwrap_err();
        assert!(matches!(err, Error::CaFile { .. }), "{err:?}");
    }
}
