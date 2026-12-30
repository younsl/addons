//! GitHub Enterprise Server REST API client for teams, memberships, and
//! repositories.

mod error;
mod repo;

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderMap};
use reqwest::{Method, Response, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

pub use error::Error;
pub use repo::{OrgRepository, web_root};

use crate::telemetry::metrics::RequestLabels;

const PER_PAGE: usize = 100;
const MAX_PAGES: usize = 100;
const DEFAULT_RETRY_AFTER: Duration = Duration::from_mins(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    Maintainer,
    Member,
}

impl Role {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Maintainer => "maintainer",
            Self::Member => "member",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OrgRole {
    Admin,
    Member,
}

impl OrgRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Member => "member",
        }
    }
}

/// Whether a login can be added to an organization or team yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Account {
    Active,
    /// No such user: on an SSO instance, one who has never signed in.
    NotFound,
    Suspended,
}

impl Account {
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Active => "Active",
            Self::NotFound => "NotFound",
            Self::Suspended => "Suspended",
        }
    }
}

#[derive(Deserialize)]
struct GhUser {
    #[serde(default)]
    suspended_at: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct GhTeam {
    pub id: i64,
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub privacy: Option<String>,
    #[serde(default)]
    pub notification_setting: Option<String>,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub parent: Option<GhParent>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct GhParent {
    pub id: i64,
    pub slug: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
struct Meta {
    #[serde(default)]
    installed_version: Option<String>,
}

/// The user the token belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Viewer {
    pub login: String,
    pub site_admin: bool,
    /// Classic token scopes from `X-OAuth-Scopes`. `None` when GitHub sends
    /// no such header, as for fine-grained tokens.
    pub scopes: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct ViewerBody {
    login: String,
    #[serde(default)]
    site_admin: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct OrgRoleInfo {
    pub id: i64,
    pub name: String,
}

#[derive(Deserialize)]
struct OrgRoleList {
    #[serde(default)]
    roles: Vec<OrgRoleInfo>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Membership {
    pub state: String,
    pub role: String,
}

#[derive(Deserialize)]
struct Login {
    login: Option<String>,
}

/// Team fields to create or update. `None` leaves a field out of the request.
/// `parent_team_id: Some(None)` sends `null`, which makes the team top-level.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TeamParams {
    pub name: Option<String>,
    pub description: Option<String>,
    pub privacy: Option<&'static str>,
    pub notification_setting: Option<&'static str>,
    #[allow(
        clippy::option_option,
        reason = "None leaves the field out, Some(None) sends null"
    )]
    pub parent_team_id: Option<Option<i64>>,
}

impl TeamParams {
    pub const fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.description.is_none()
            && self.privacy.is_none()
            && self.notification_setting.is_none()
            && self.parent_team_id.is_none()
    }

    fn to_json(&self) -> Value {
        let mut m = Map::new();
        if let Some(v) = &self.name {
            m.insert("name".into(), v.clone().into());
        }
        if let Some(v) = &self.description {
            m.insert("description".into(), v.clone().into());
        }
        if let Some(v) = self.privacy {
            m.insert("privacy".into(), v.into());
        }
        if let Some(v) = self.notification_setting {
            m.insert("notification_setting".into(), v.into());
        }
        if let Some(v) = self.parent_team_id {
            m.insert("parent_team_id".into(), v.map_or(Value::Null, Value::from));
        }
        Value::Object(m)
    }
}

pub struct Config {
    /// The GHES base URL, such as `https://github.example.com`.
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

/// Percent-encodes one path segment.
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

/// The REST API root of a GHES instance.
pub fn api_root(url: &str) -> String {
    let base = url.trim_end_matches('/');
    if base.ends_with("/api/v3") {
        base.to_string()
    } else {
        format!("{base}/api/v3")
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
    if let Some(reset) = header("x-ratelimit-reset") {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let wait = reset - now;
        return Duration::from_secs(wait.max(1).unsigned_abs());
    }
    DEFAULT_RETRY_AFTER
}

fn is_rate_limited(status: StatusCode, headers: &HeaderMap) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS
        || (status == StatusCode::FORBIDDEN
            && (headers.contains_key("retry-after")
                || headers
                    .get("x-ratelimit-remaining")
                    .is_some_and(|v| v.as_bytes() == b"0")))
}

/// The `message` of a GitHub error body, with the `errors` details appended.
fn error_message(body: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return body.chars().take(200).collect();
    };
    let mut msg = v
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if let Some(errors) = v.get("errors").and_then(Value::as_array) {
        let details: Vec<String> = errors
            .iter()
            .map(|e| {
                e.get("message")
                    .or_else(|| e.get("code"))
                    .and_then(Value::as_str)
                    .map_or_else(|| e.to_string(), str::to_string)
            })
            .collect();
        if !details.is_empty() {
            msg = format!("{msg} ({})", details.join(", "));
        }
    }
    msg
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
            .header(AUTHORIZATION, format!("Bearer {}", self.token))
            .header(ACCEPT, "application/vnd.github+json");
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
        if is_rate_limited(status, resp.headers()) {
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

    async fn pages<T: DeserializeOwned>(&self, path: &str) -> Result<Vec<T>, Error> {
        let sep = if path.contains('?') { '&' } else { '?' };
        let mut out = Vec::new();
        for page in 1..=MAX_PAGES {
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
                break;
            }
        }
        Ok(out)
    }

    fn team_path(org: &str, slug: &str) -> String {
        format!("/orgs/{}/teams/{}", seg(org), seg(slug))
    }

    pub async fn get_team(&self, org: &str, slug: &str) -> Result<Option<GhTeam>, Error> {
        match self
            .json(Method::GET, &Self::team_path(org, slug), None)
            .await
        {
            Ok(t) => Ok(Some(t)),
            Err(e) if e.is_not_found() => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn find_team_by_name(&self, org: &str, name: &str) -> Result<Option<GhTeam>, Error> {
        let teams: Vec<GhTeam> = self.pages(&format!("/orgs/{}/teams", seg(org))).await?;
        Ok(teams
            .into_iter()
            .find(|t| t.name.eq_ignore_ascii_case(name)))
    }

    pub async fn create_team(&self, org: &str, params: &TeamParams) -> Result<GhTeam, Error> {
        self.json(
            Method::POST,
            &format!("/orgs/{}/teams", seg(org)),
            Some(&params.to_json()),
        )
        .await
    }

    pub async fn update_team(
        &self,
        org: &str,
        slug: &str,
        params: &TeamParams,
    ) -> Result<GhTeam, Error> {
        self.json(
            Method::PATCH,
            &Self::team_path(org, slug),
            Some(&params.to_json()),
        )
        .await
    }

    /// Deletes the team. A team that is already gone counts as deleted.
    pub async fn delete_team(&self, org: &str, slug: &str) -> Result<(), Error> {
        match self
            .send(Method::DELETE, &Self::team_path(org, slug), None)
            .await
        {
            Ok(_) => Ok(()),
            Err(e) if e.is_not_found() => Ok(()),
            Err(e) => Err(e),
        }
    }

    pub async fn list_members(
        &self,
        org: &str,
        slug: &str,
        role: Role,
    ) -> Result<Vec<String>, Error> {
        let logins: Vec<Login> = self
            .pages(&format!(
                "{}/members?role={}",
                Self::team_path(org, slug),
                role.as_str()
            ))
            .await?;
        Ok(logins.into_iter().filter_map(|l| l.login).collect())
    }

    /// Logins with a pending invitation to the team. Email-only invitations
    /// have no login and are skipped. GHES with SAML, LDAP, or CAS
    /// authentication has no invitations and answers 404, read as none.
    pub async fn list_invitations(&self, org: &str, slug: &str) -> Result<Vec<String>, Error> {
        match self
            .pages::<Login>(&format!("{}/invitations", Self::team_path(org, slug)))
            .await
        {
            Ok(logins) => Ok(logins.into_iter().filter_map(|l| l.login).collect()),
            Err(e) if e.is_not_found() => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    pub async fn set_membership(
        &self,
        org: &str,
        slug: &str,
        login: &str,
        role: Role,
    ) -> Result<Membership, Error> {
        self.json(
            Method::PUT,
            &format!("{}/memberships/{}", Self::team_path(org, slug), seg(login)),
            Some(&serde_json::json!({ "role": role.as_str() })),
        )
        .await
    }

    /// The GHES version from `GET /meta`, `None` when the instance does not
    /// report it.
    pub async fn installed_version(&self) -> Result<Option<String>, Error> {
        match self.json::<Meta>(Method::GET, "/meta", None).await {
            Ok(m) => Ok(m.installed_version),
            Err(e) if e.is_not_found() => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn viewer(&self) -> Result<Viewer, Error> {
        let resp = self.send(Method::GET, "/user", None).await?;
        let scopes = resp
            .headers()
            .get("x-oauth-scopes")
            .and_then(|v| v.to_str().ok())
            .map(|v| {
                v.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            });
        let body: ViewerBody = resp.json().await.map_err(|source| Error::Decode {
            method: "GET".into(),
            path: "/user".into(),
            source,
        })?;
        Ok(Viewer {
            login: body.login,
            site_admin: body.site_admin,
            scopes,
        })
    }

    pub async fn account(&self, login: &str) -> Result<Account, Error> {
        match self
            .json::<GhUser>(Method::GET, &format!("/users/{}", seg(login)), None)
            .await
        {
            Ok(u) if u.suspended_at.is_some() => Ok(Account::Suspended),
            Ok(_) => Ok(Account::Active),
            Err(e) if e.is_not_found() => Ok(Account::NotFound),
            Err(e) => Err(e),
        }
    }

    pub async fn list_org_members(&self, org: &str, role: OrgRole) -> Result<Vec<String>, Error> {
        let logins: Vec<Login> = self
            .pages(&format!(
                "/orgs/{}/members?role={}",
                seg(org),
                role.as_str()
            ))
            .await?;
        Ok(logins.into_iter().filter_map(|l| l.login).collect())
    }

    /// Logins with a pending invitation to the organization, empty on GHES
    /// with external authentication, which answers 404.
    pub async fn list_org_invitations(&self, org: &str) -> Result<Vec<String>, Error> {
        match self
            .pages::<Login>(&format!("/orgs/{}/invitations", seg(org)))
            .await
        {
            Ok(logins) => Ok(logins.into_iter().filter_map(|l| l.login).collect()),
            Err(e) if e.is_not_found() => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    /// Whether the organization exists. A user account of that name is not
    /// one.
    pub async fn org_exists(&self, org: &str) -> Result<bool, Error> {
        match self
            .send(Method::GET, &format!("/orgs/{}", seg(org)), None)
            .await
        {
            Ok(_) => Ok(true),
            Err(e) if e.is_not_found() => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Creates an organization with `admin` as its owner (`POST
    /// /admin/organizations`, site administrators only).
    pub async fn create_org(&self, org: &str, admin: &str) -> Result<(), Error> {
        self.send(
            Method::POST,
            "/admin/organizations",
            Some(&serde_json::json!({ "login": org, "admin": admin })),
        )
        .await
        .map(drop)
    }

    /// The login's organization membership, `None` when it has none.
    pub async fn get_org_membership(
        &self,
        org: &str,
        login: &str,
    ) -> Result<Option<Membership>, Error> {
        match self
            .json(
                Method::GET,
                &format!("/orgs/{}/memberships/{}", seg(org), seg(login)),
                None,
            )
            .await
        {
            Ok(m) => Ok(Some(m)),
            Err(e) if e.is_not_found() => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn set_org_membership(
        &self,
        org: &str,
        login: &str,
        role: OrgRole,
    ) -> Result<Membership, Error> {
        self.json(
            Method::PUT,
            &format!("/orgs/{}/memberships/{}", seg(org), seg(login)),
            Some(&serde_json::json!({ "role": role.as_str() })),
        )
        .await
    }

    /// Organization roles, predefined and custom (`GET
    /// /orgs/{org}/organization-roles`, GHES 3.14 and later).
    pub async fn list_org_roles(&self, org: &str) -> Result<Vec<OrgRoleInfo>, Error> {
        let list: OrgRoleList = self
            .json(
                Method::GET,
                &format!("/orgs/{}/organization-roles", seg(org)),
                None,
            )
            .await?;
        Ok(list.roles)
    }

    fn org_role_path(org: &str, kind: &str, subject: &str, role_id: i64) -> String {
        format!(
            "/orgs/{}/organization-roles/{kind}/{}/{role_id}",
            seg(org),
            seg(subject)
        )
    }

    pub async fn assign_org_role_user(
        &self,
        org: &str,
        login: &str,
        role_id: i64,
    ) -> Result<(), Error> {
        self.send(
            Method::PUT,
            &Self::org_role_path(org, "users", login, role_id),
            None,
        )
        .await
        .map(drop)
    }

    pub async fn assign_org_role_team(
        &self,
        org: &str,
        slug: &str,
        role_id: i64,
    ) -> Result<(), Error> {
        self.send(
            Method::PUT,
            &Self::org_role_path(org, "teams", slug, role_id),
            None,
        )
        .await
        .map(drop)
    }

    /// Revokes the role. A user without it counts as revoked.
    pub async fn remove_org_role_user(
        &self,
        org: &str,
        login: &str,
        role_id: i64,
    ) -> Result<(), Error> {
        self.delete_ok_if_missing(&Self::org_role_path(org, "users", login, role_id))
            .await
    }

    /// Revokes the role. A team without it counts as revoked.
    pub async fn remove_org_role_team(
        &self,
        org: &str,
        slug: &str,
        role_id: i64,
    ) -> Result<(), Error> {
        self.delete_ok_if_missing(&Self::org_role_path(org, "teams", slug, role_id))
            .await
    }

    async fn delete_ok_if_missing(&self, path: &str) -> Result<(), Error> {
        match self.send(Method::DELETE, path, None).await {
            Ok(_) => Ok(()),
            Err(e) if e.is_not_found() => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Removes the login from the team, or cancels its pending invitation.
    pub async fn remove_membership(&self, org: &str, slug: &str, login: &str) -> Result<(), Error> {
        match self
            .send(
                Method::DELETE,
                &format!("{}/memberships/{}", Self::team_path(org, slug), seg(login)),
                None,
            )
            .await
        {
            Ok(_) => Ok(()),
            Err(e) if e.is_not_found() => Ok(()),
            Err(e) => Err(e),
        }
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
                token: "test-token".into(),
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

    fn team_json(slug: &str) -> Value {
        serde_json::json!({
            "id": 7, "slug": slug, "name": "Platform", "description": "d",
            "privacy": "closed", "notification_setting": "notifications_enabled",
            "html_url": format!("https://github.example.com/orgs/acme/teams/{slug}"),
            "parent": {"id": 3, "slug": "eng"}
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
            api_root("https://github.example.com/"),
            "https://github.example.com/api/v3"
        );
        assert_eq!(
            api_root("https://github.example.com/api/v3"),
            "https://github.example.com/api/v3"
        );
    }

    #[test]
    fn segments_are_percent_encoded() {
        assert_eq!(seg("a-b_c.d"), "a-b_c.d");
        assert_eq!(seg("a b/c"), "a%20b%2Fc");
    }

    #[test]
    fn params_serialize_only_set_fields() {
        let p = TeamParams {
            name: Some("x".into()),
            parent_team_id: Some(None),
            ..Default::default()
        };
        assert_eq!(
            p.to_json(),
            serde_json::json!({"name": "x", "parent_team_id": null})
        );
        assert!(!p.is_empty());
        assert!(TeamParams::default().is_empty());
        let p = TeamParams {
            description: Some("d".into()),
            privacy: Some("secret"),
            notification_setting: Some("notifications_disabled"),
            parent_team_id: Some(Some(3)),
            ..Default::default()
        };
        assert_eq!(
            p.to_json(),
            serde_json::json!({"description": "d", "privacy": "secret",
                "notification_setting": "notifications_disabled", "parent_team_id": 3})
        );
    }

    #[test]
    fn error_messages_include_details() {
        assert_eq!(
            error_message(
                r#"{"message":"Validation Failed","errors":[{"code":"invalid"},{"message":"Name taken"}]}"#
            ),
            "Validation Failed (invalid, Name taken)"
        );
        assert_eq!(error_message(r#"{"message":"Not Found"}"#), "Not Found");
        assert_eq!(error_message("plain"), "plain");
    }

    #[test]
    fn retry_after_prefers_the_header() {
        let mut h = HeaderMap::new();
        assert_eq!(retry_after(&h), DEFAULT_RETRY_AFTER);
        h.insert("x-ratelimit-reset", "0".parse().unwrap());
        assert_eq!(retry_after(&h), Duration::from_secs(1));
        h.insert("retry-after", "30".parse().unwrap());
        assert_eq!(retry_after(&h), Duration::from_secs(30));
        assert!(is_rate_limited(StatusCode::FORBIDDEN, &h));
        assert!(!is_rate_limited(StatusCode::FORBIDDEN, &HeaderMap::new()));
        assert!(is_rate_limited(
            StatusCode::TOO_MANY_REQUESTS,
            &HeaderMap::new()
        ));
    }

    #[test]
    fn debug_hides_the_token() {
        let c = testing::client("https://github.example.com");
        assert!(!format!("{c:?}").contains("test-token"));
    }

    #[test]
    fn missing_ca_file_fails() {
        let err = Client::new(
            Config {
                url: "https://github.example.com".into(),
                token: String::new(),
                ca_file: Some("/nonexistent/ca.crt".into()),
                timeout: Duration::from_secs(1),
            },
            Family::default(),
        )
        .unwrap_err();
        assert!(matches!(err, Error::CaFile { .. }), "{err}");
    }

    #[test]
    fn invalid_ca_file_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ca.crt");
        std::fs::write(
            &path,
            "-----BEGIN CERTIFICATE-----\nnot base64\n-----END CERTIFICATE-----\n",
        )
        .unwrap();
        let err = Client::new(
            Config {
                url: "https://github.example.com".into(),
                token: String::new(),
                ca_file: Some(path),
                timeout: Duration::from_secs(1),
            },
            Family::default(),
        )
        .unwrap_err();
        assert!(matches!(err, Error::CaParse { .. }), "{err}");
    }

    #[tokio::test]
    async fn get_team_sends_auth_and_maps_404() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/teams/platform"))
            .and(header("authorization", "Bearer test-token"))
            .and(header("accept", "application/vnd.github+json"))
            .respond_with(ResponseTemplate::new(200).set_body_json(team_json("platform")))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/teams/missing"))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(serde_json::json!({"message": "Not Found"})),
            )
            .mount(&server)
            .await;

        let t = client.get_team("acme", "platform").await.unwrap().unwrap();
        assert_eq!(t.id, 7);
        assert_eq!(t.parent.unwrap().slug, "eng");
        assert!(client.get_team("acme", "missing").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn invitations_404_reads_as_none() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/teams/platform/invitations"))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(serde_json::json!({"message": "Not Found"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/invitations"))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(serde_json::json!({"message": "Not Found"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/boom/invitations"))
            .respond_with(ResponseTemplate::new(500).set_body_string("oops"))
            .mount(&server)
            .await;

        let none: Vec<String> = Vec::new();
        assert_eq!(
            client.list_invitations("acme", "platform").await.unwrap(),
            none
        );
        assert_eq!(client.list_org_invitations("acme").await.unwrap(), none);
        assert!(client.list_org_invitations("boom").await.is_err());
    }

    #[tokio::test]
    async fn server_errors_and_rate_limits_surface() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/teams/boom"))
            .respond_with(ResponseTemplate::new(500).set_body_string("oops"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/teams/slow"))
            .respond_with(
                ResponseTemplate::new(403)
                    .insert_header("x-ratelimit-remaining", "0")
                    .insert_header("retry-after", "7"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/teams/garbled"))
            .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
            .mount(&server)
            .await;

        let err = client.get_team("acme", "boom").await.unwrap_err();
        assert_eq!(err.status(), Some(500));
        let err = client.get_team("acme", "slow").await.unwrap_err();
        assert_eq!(err.retry_after(), Some(Duration::from_secs(7)));
        let err = client.get_team("acme", "garbled").await.unwrap_err();
        assert!(matches!(err, Error::Decode { .. }), "{err}");
    }

    #[tokio::test]
    async fn transport_errors_surface() {
        crate::install_crypto_provider();
        let client = testing::client("http://127.0.0.1:1");
        let err = client.get_team("acme", "x").await.unwrap_err();
        assert!(matches!(err, Error::Transport { .. }), "{err}");
    }

    #[tokio::test]
    async fn create_update_delete_team() {
        let (server, client) = server().await;
        Mock::given(method("POST"))
            .and(path("/api/v3/orgs/acme/teams"))
            .and(body_json(
                serde_json::json!({"name": "Platform", "privacy": "closed"}),
            ))
            .respond_with(ResponseTemplate::new(201).set_body_json(team_json("platform")))
            .mount(&server)
            .await;
        Mock::given(method("PATCH"))
            .and(path("/api/v3/orgs/acme/teams/platform"))
            .and(body_json(serde_json::json!({"parent_team_id": null})))
            .respond_with(ResponseTemplate::new(200).set_body_json(team_json("platform")))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v3/orgs/acme/teams/platform"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v3/orgs/acme/teams/gone"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v3/orgs/acme/teams/denied"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;

        let created = client
            .create_team(
                "acme",
                &TeamParams {
                    name: Some("Platform".into()),
                    privacy: Some("closed"),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(created.slug, "platform");
        client
            .update_team(
                "acme",
                "platform",
                &TeamParams {
                    parent_team_id: Some(None),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        client.delete_team("acme", "platform").await.unwrap();
        client.delete_team("acme", "gone").await.unwrap();
        assert_eq!(
            client
                .delete_team("acme", "denied")
                .await
                .unwrap_err()
                .status(),
            Some(401)
        );
    }

    #[tokio::test]
    async fn lists_paginate_until_a_short_page() {
        let (server, client) = server().await;
        let full: Vec<Value> = (0..PER_PAGE)
            .map(|i| serde_json::json!({"login": format!("user{i}")}))
            .collect();
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/teams/platform/members"))
            .and(query_param("role", "maintainer"))
            .and(query_param("page", "1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(&full))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/teams/platform/members"))
            .and(query_param("role", "maintainer"))
            .and(query_param("page", "2"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!([{"login": "last"}])),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/teams/platform/invitations"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!([{"login": "invitee"}, {"login": null, "email": "a@example.com"}]),
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/teams"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!([team_json("platform")])),
            )
            .mount(&server)
            .await;

        let maintainers = client
            .list_members("acme", "platform", Role::Maintainer)
            .await
            .unwrap();
        assert_eq!(maintainers.len(), PER_PAGE + 1);
        assert_eq!(maintainers.last().unwrap(), "last");
        assert_eq!(
            client.list_invitations("acme", "platform").await.unwrap(),
            vec!["invitee"]
        );
        let found = client.find_team_by_name("acme", "PLATFORM").await.unwrap();
        assert_eq!(found.unwrap().slug, "platform");
        assert!(
            client
                .find_team_by_name("acme", "other")
                .await
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn enum_strings() {
        assert_eq!(OrgRole::Admin.as_str(), "admin");
        assert_eq!(OrgRole::Member.as_str(), "member");
        assert_eq!(Role::Member.as_str(), "member");
        assert_eq!(Account::Active.reason(), "Active");
        assert_eq!(Account::NotFound.reason(), "NotFound");
        assert_eq!(Account::Suspended.reason(), "Suspended");
    }

    #[tokio::test]
    async fn accounts() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/users/alice"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"login": "alice"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/users/sus"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"login": "sus", "suspended_at": "2026-01-01T00:00:00Z"}),
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/users/ghost"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/users/boom"))
            .respond_with(ResponseTemplate::new(502))
            .mount(&server)
            .await;
        assert_eq!(client.account("alice").await.unwrap(), Account::Active);
        assert_eq!(client.account("sus").await.unwrap(), Account::Suspended);
        assert_eq!(client.account("ghost").await.unwrap(), Account::NotFound);
        assert!(client.account("boom").await.is_err());
    }

    #[tokio::test]
    async fn meta_and_viewer() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/meta"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"installed_version": "3.17.2"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/user"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("x-oauth-scopes", "admin:org, repo")
                    .set_body_json(serde_json::json!({"login": "bot", "site_admin": true})),
            )
            .mount(&server)
            .await;
        assert_eq!(
            client.installed_version().await.unwrap().as_deref(),
            Some("3.17.2")
        );
        let v = client.viewer().await.unwrap();
        assert_eq!(v.login, "bot");
        assert!(v.site_admin);
        assert_eq!(v.scopes, Some(vec!["admin:org".into(), "repo".into()]));
    }

    #[tokio::test]
    async fn meta_without_a_version_and_viewer_without_scopes() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/meta"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/user"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"login": "bot"})),
            )
            .mount(&server)
            .await;
        assert_eq!(client.installed_version().await.unwrap(), None);
        let v = client.viewer().await.unwrap();
        assert!(!v.site_admin);
        assert_eq!(v.scopes, None);
    }

    #[tokio::test]
    async fn organization_roles() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/organization-roles"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "total_count": 2,
                "roles": [{"id": 8, "name": "security_manager"}, {"id": 9, "name": "Auditor"}]
            })))
            .mount(&server)
            .await;
        for (verb, status) in [("PUT", 204), ("DELETE", 204)] {
            Mock::given(method(verb))
                .and(path("/api/v3/orgs/acme/organization-roles/users/alice/8"))
                .respond_with(ResponseTemplate::new(status))
                .mount(&server)
                .await;
            Mock::given(method(verb))
                .and(path("/api/v3/orgs/acme/organization-roles/teams/sec/8"))
                .respond_with(ResponseTemplate::new(status))
                .mount(&server)
                .await;
        }
        Mock::given(method("DELETE"))
            .and(path("/api/v3/orgs/acme/organization-roles/users/gone/8"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/v3/orgs/acme/organization-roles/teams/missing/8"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v3/orgs/acme/organization-roles/teams/denied/8"))
            .respond_with(ResponseTemplate::new(403))
            .mount(&server)
            .await;

        let roles = client.list_org_roles("acme").await.unwrap();
        assert_eq!(
            roles[0],
            OrgRoleInfo {
                id: 8,
                name: "security_manager".into()
            }
        );
        client
            .assign_org_role_user("acme", "alice", 8)
            .await
            .unwrap();
        client.assign_org_role_team("acme", "sec", 8).await.unwrap();
        client
            .remove_org_role_user("acme", "alice", 8)
            .await
            .unwrap();
        client
            .remove_org_role_user("acme", "gone", 8)
            .await
            .unwrap();
        client.remove_org_role_team("acme", "sec", 8).await.unwrap();
        assert!(
            client
                .assign_org_role_team("acme", "missing", 8)
                .await
                .unwrap_err()
                .is_not_found()
        );
        assert!(
            client
                .remove_org_role_team("acme", "denied", 8)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn org_memberships() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/members"))
            .and(query_param("role", "admin"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!([{"login": "root"}])),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/invitations"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!([{"login": "newbie"}])),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/memberships/alice"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"state": "active", "role": "admin"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/memberships/bob"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/memberships/boom"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/v3/orgs/acme/memberships/bob"))
            .and(body_json(serde_json::json!({"role": "member"})))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"state": "active", "role": "member"})),
            )
            .mount(&server)
            .await;

        assert_eq!(
            client
                .list_org_members("acme", OrgRole::Admin)
                .await
                .unwrap(),
            vec!["root"]
        );
        assert_eq!(
            client.list_org_invitations("acme").await.unwrap(),
            vec!["newbie"]
        );
        assert_eq!(
            client
                .get_org_membership("acme", "alice")
                .await
                .unwrap()
                .unwrap()
                .role,
            "admin"
        );
        assert!(
            client
                .get_org_membership("acme", "bob")
                .await
                .unwrap()
                .is_none()
        );
        assert!(client.get_org_membership("acme", "boom").await.is_err());
        let m = client
            .set_org_membership("acme", "bob", OrgRole::Member)
            .await
            .unwrap();
        assert_eq!(m.role, "member");
    }

    #[tokio::test]
    async fn memberships_set_and_remove() {
        let (server, client) = server().await;
        Mock::given(method("PUT"))
            .and(path("/api/v3/orgs/acme/teams/platform/memberships/alice"))
            .and(body_json(serde_json::json!({"role": "maintainer"})))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"state": "active", "role": "maintainer"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v3/orgs/acme/teams/platform/memberships/bob"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v3/orgs/acme/teams/platform/memberships/carol"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v3/orgs/acme/teams/platform/memberships/dave"))
            .respond_with(ResponseTemplate::new(403))
            .mount(&server)
            .await;

        let m = client
            .set_membership("acme", "platform", "alice", Role::Maintainer)
            .await
            .unwrap();
        assert_eq!(m.state, "active");
        client
            .remove_membership("acme", "platform", "bob")
            .await
            .unwrap();
        client
            .remove_membership("acme", "platform", "carol")
            .await
            .unwrap();
        assert!(
            client
                .remove_membership("acme", "platform", "dave")
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn checks_and_creates_organizations() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"login": "acme"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/new"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/broken"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v3/admin/organizations"))
            .and(body_json(
                serde_json::json!({"login": "new", "admin": "site-admin"}),
            ))
            .respond_with(
                ResponseTemplate::new(201).set_body_json(serde_json::json!({"login": "new"})),
            )
            .expect(1)
            .mount(&server)
            .await;

        assert!(client.org_exists("acme").await.unwrap());
        assert!(!client.org_exists("new").await.unwrap());
        assert!(client.org_exists("broken").await.is_err());
        client.create_org("new", "site-admin").await.unwrap();
    }
}
