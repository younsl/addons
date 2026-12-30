//! Repositories, collaborators, and repository invitations.

use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde_json::json;

use super::{Client, Error, seg};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Repository {
    pub full_name: String,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub default_branch: Option<String>,
}

/// A repository as an organization lists it.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct OrgRepository {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// Kilobytes, rounded down, so a tiny repository can report `0` too.
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub pushed_at: Option<String>,
}

#[derive(Deserialize)]
struct Content {
    name: String,
    /// `file`, `dir`, `symlink`, or `submodule`.
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Permission {
    permission: String,
}

#[derive(Deserialize)]
struct Branch {}

#[derive(Deserialize)]
struct Invitation {
    id: i64,
}

/// The web root of a GHES instance: the base URL without `/api/v3`.
pub fn web_root(url: &str) -> String {
    let base = url.trim_end_matches('/');
    base.strip_suffix("/api/v3").unwrap_or(base).to_string()
}

impl Client {
    fn repo_path(org: &str, name: &str) -> String {
        format!("/repos/{}/{}", seg(org), seg(name))
    }

    pub async fn get_repo(&self, org: &str, name: &str) -> Result<Option<Repository>, Error> {
        match self
            .json(Method::GET, &Self::repo_path(org, name), None)
            .await
        {
            Ok(r) => Ok(Some(r)),
            Err(e) if e.is_not_found() => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn list_org_repos(&self, org: &str) -> Result<Vec<OrgRepository>, Error> {
        self.pages(&format!("/orgs/{}/repos", seg(org))).await
    }

    fn contents_path(org: &str, name: &str, path: &str) -> String {
        let path: Vec<String> = path.split('/').map(seg).collect();
        format!("{}/contents/{}", Self::repo_path(org, name), path.join("/"))
    }

    /// Whether the default branch has the file.
    pub async fn has_file(&self, org: &str, name: &str, file: &str) -> Result<bool, Error> {
        match self
            .send(Method::GET, &Self::contents_path(org, name, file), None)
            .await
        {
            Ok(_) => Ok(true),
            Err(e) if e.is_not_found() => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// The names of the files in a directory of the default branch, none when
    /// it does not exist.
    pub async fn list_files(&self, org: &str, name: &str, dir: &str) -> Result<Vec<String>, Error> {
        match self
            .json::<Vec<Content>>(Method::GET, &Self::contents_path(org, name, dir), None)
            .await
        {
            Ok(entries) => Ok(entries
                .into_iter()
                .filter(|e| e.kind == "file")
                .map(|e| e.name)
                .collect()),
            Err(e) if e.is_not_found() => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    /// Whether the repository has no branch yet. GHES answers `409` for some
    /// reads of an empty repository, which also counts as empty.
    pub async fn is_empty_repo(&self, org: &str, name: &str) -> Result<bool, Error> {
        match self
            .json::<Vec<Branch>>(
                Method::GET,
                &format!("{}/branches?per_page=1", Self::repo_path(org, name)),
                None,
            )
            .await
        {
            Ok(branches) => Ok(branches.is_empty()),
            Err(e) if e.status() == Some(409) => Ok(true),
            Err(e) => Err(e),
        }
    }

    /// Creates an empty repository in the organization.
    pub async fn create_org_repo(
        &self,
        org: &str,
        name: &str,
        visibility: &str,
        description: Option<&str>,
    ) -> Result<Repository, Error> {
        let mut body = json!({
            "name": name,
            "visibility": visibility,
            "private": visibility == "private",
            "auto_init": false,
        });
        if let Some(d) = description {
            body["description"] = d.into();
        }
        self.json(
            Method::POST,
            &format!("/orgs/{}/repos", seg(org)),
            Some(&body),
        )
        .await
    }

    /// GHES answers `422` while `branch` does not exist in the repository.
    pub async fn set_default_branch(
        &self,
        org: &str,
        name: &str,
        branch: &str,
    ) -> Result<(), Error> {
        self.send(
            Method::PATCH,
            &Self::repo_path(org, name),
            Some(&json!({ "default_branch": branch })),
        )
        .await
        .map(drop)
    }

    /// Replaces every topic of the repository. GHES answers `422` for a name
    /// that is not a valid topic.
    pub async fn replace_topics(
        &self,
        org: &str,
        name: &str,
        topics: &[String],
    ) -> Result<(), Error> {
        self.send(
            Method::PUT,
            &format!("{}/topics", Self::repo_path(org, name)),
            Some(&json!({ "names": topics })),
        )
        .await
        .map(drop)
    }

    /// Lets workflows outside the repository use its actions: `enterprise`,
    /// `organization`, `user`, or `none`. Applies to internal and private
    /// repositories only.
    pub async fn set_actions_access(
        &self,
        org: &str,
        name: &str,
        level: &str,
    ) -> Result<(), Error> {
        self.send(
            Method::PUT,
            &format!("{}/actions/permissions/access", Self::repo_path(org, name)),
            Some(&json!({ "access_level": level })),
        )
        .await
        .map(drop)
    }

    /// Whether `login` can push: the `admin` or `write` permission, which
    /// also covers the maintain role.
    pub async fn can_push(&self, org: &str, name: &str, login: &str) -> Result<bool, Error> {
        match self
            .json::<Permission>(
                Method::GET,
                &format!(
                    "{}/collaborators/{}/permission",
                    Self::repo_path(org, name),
                    seg(login)
                ),
                None,
            )
            .await
        {
            Ok(p) => Ok(matches!(p.permission.as_str(), "admin" | "write")),
            Err(e) if e.is_not_found() => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Gives `login` the push permission. Returns the invitation ID when
    /// GitHub invites the user instead of adding it at once.
    pub async fn add_pusher(
        &self,
        org: &str,
        name: &str,
        login: &str,
    ) -> Result<Option<i64>, Error> {
        let path = format!(
            "{}/collaborators/{}",
            Self::repo_path(org, name),
            seg(login)
        );
        let resp = self
            .send(Method::PUT, &path, Some(&json!({ "permission": "push" })))
            .await?;
        if resp.status() != StatusCode::CREATED {
            return Ok(None);
        }
        let invitation: Invitation = resp.json().await.map_err(|source| Error::Decode {
            method: "PUT".into(),
            path,
            source,
        })?;
        Ok(Some(invitation.id))
    }

    /// Accepts a repository invitation addressed to the token's user.
    pub async fn accept_invitation(&self, id: i64) -> Result<(), Error> {
        self.send(
            Method::PATCH,
            &format!("/user/repository_invitations/{id}"),
            None,
        )
        .await
        .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::testing;
    use wiremock::matchers::{body_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn server() -> (MockServer, Client) {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let client = testing::client(&server.uri());
        (server, client)
    }

    #[test]
    fn web_root_drops_the_api_suffix() {
        assert_eq!(
            web_root("https://github.example.com/api/v3/"),
            "https://github.example.com"
        );
        assert_eq!(
            web_root("https://github.example.com/"),
            "https://github.example.com"
        );
    }

    #[tokio::test]
    async fn gets_and_creates_repositories() {
        let (server, client) = server().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/acme/app"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "full_name": "acme/app", "html_url": "https://github.example.com/acme/app",
                "default_branch": "develop"
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/acme/new"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v3/orgs/acme/repos"))
            .and(body_json(json!({
                "name": "new", "visibility": "internal", "private": false,
                "auto_init": false, "description": "Mirror"
            })))
            .respond_with(
                ResponseTemplate::new(201).set_body_json(json!({"full_name": "acme/new"})),
            )
            .expect(1)
            .mount(&server)
            .await;

        let r = client.get_repo("acme", "app").await.unwrap().unwrap();
        assert_eq!(r.full_name, "acme/app");
        assert_eq!(r.default_branch.as_deref(), Some("develop"));
        assert_eq!(client.get_repo("acme", "new").await.unwrap(), None);
        let created = client
            .create_org_repo("acme", "new", "internal", Some("Mirror"))
            .await
            .unwrap();
        assert_eq!(created.full_name, "acme/new");
        assert_eq!(created.html_url, None);
    }

    #[tokio::test]
    async fn sets_the_default_branch() {
        let (server, client) = server().await;
        Mock::given(method("PATCH"))
            .and(path("/api/v3/repos/acme/app"))
            .and(body_json(json!({"default_branch": "develop"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("PATCH"))
            .and(path("/api/v3/repos/acme/new"))
            .respond_with(ResponseTemplate::new(422).set_body_json(json!({})))
            .mount(&server)
            .await;
        client
            .set_default_branch("acme", "app", "develop")
            .await
            .unwrap();
        let err = client
            .set_default_branch("acme", "new", "develop")
            .await
            .unwrap_err();
        assert_eq!(err.status(), Some(422));
    }

    #[tokio::test]
    async fn replaces_topics() {
        let (server, client) = server().await;
        Mock::given(method("PUT"))
            .and(path("/api/v3/repos/acme/app/topics"))
            .and(body_json(json!({"names": ["backend", "rust"]})))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"names": ["backend", "rust"]})),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/v3/repos/acme/gone/topics"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        client
            .replace_topics("acme", "app", &["backend".into(), "rust".into()])
            .await
            .unwrap();
        let err = client
            .replace_topics("acme", "gone", &[])
            .await
            .unwrap_err();
        assert!(err.is_not_found());
    }

    #[tokio::test]
    async fn sets_the_actions_access_level() {
        let (server, client) = server().await;
        Mock::given(method("PUT"))
            .and(path(
                "/api/v3/repos/acme/checkout/actions/permissions/access",
            ))
            .and(body_json(json!({"access_level": "enterprise"})))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        client
            .set_actions_access("acme", "checkout", "enterprise")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn tells_empty_repositories_apart() {
        let (server, client) = server().await;
        for (name, status, body) in [
            ("new", 200, json!([])),
            ("used", 200, json!([{"name": "main"}])),
            ("bare", 409, json!({"message": "Git Repository is empty."})),
            ("broken", 500, json!({})),
        ] {
            Mock::given(method("GET"))
                .and(path(format!("/api/v3/repos/acme/{name}/branches")))
                .respond_with(ResponseTemplate::new(status).set_body_json(body))
                .mount(&server)
                .await;
        }
        assert!(client.is_empty_repo("acme", "new").await.unwrap());
        assert!(!client.is_empty_repo("acme", "used").await.unwrap());
        assert!(client.is_empty_repo("acme", "bare").await.unwrap());
        assert!(client.is_empty_repo("acme", "broken").await.is_err());
    }

    #[tokio::test]
    async fn checks_and_grants_push() {
        let (server, client) = server().await;
        for (login, permission) in [("owner", "admin"), ("dev", "write"), ("viewer", "read")] {
            Mock::given(method("GET"))
                .and(path(format!(
                    "/api/v3/repos/acme/app/collaborators/{login}/permission"
                )))
                .respond_with(
                    ResponseTemplate::new(200).set_body_json(json!({"permission": permission})),
                )
                .mount(&server)
                .await;
        }
        Mock::given(method("GET"))
            .and(path(
                "/api/v3/repos/acme/app/collaborators/ghost/permission",
            ))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/v3/repos/acme/app/collaborators/member"))
            .and(body_json(json!({"permission": "push"})))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/v3/repos/acme/app/collaborators/outsider"))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 42})))
            .mount(&server)
            .await;
        Mock::given(method("PATCH"))
            .and(path("/api/v3/user/repository_invitations/42"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;

        assert!(client.can_push("acme", "app", "owner").await.unwrap());
        assert!(client.can_push("acme", "app", "dev").await.unwrap());
        assert!(!client.can_push("acme", "app", "viewer").await.unwrap());
        assert!(!client.can_push("acme", "app", "ghost").await.unwrap());
        assert_eq!(
            client.add_pusher("acme", "app", "member").await.unwrap(),
            None
        );
        assert_eq!(
            client.add_pusher("acme", "app", "outsider").await.unwrap(),
            Some(42)
        );
        client.accept_invitation(42).await.unwrap();
    }
}
