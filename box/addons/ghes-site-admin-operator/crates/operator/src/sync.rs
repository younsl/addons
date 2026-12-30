//! Makes GitHub and GitLab match the custom resources: teams, organization
//! roles, push mirrors, and synced actions.

pub mod actions_sync;
pub mod ci;
pub mod organization;
pub mod push_mirror;
mod roles;
pub mod team;

use crate::crd::UserIssue;
use crate::github::{self, Account, OrgRole};
use crate::gitlab;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("parent team {0} not found")]
    ParentNotFound(String),

    #[error("GitLab group {0} not found")]
    GroupNotFound(String),

    #[error("invalid spec: {0}")]
    InvalidSpec(String),

    #[error("invalid URL {url}: {reason}")]
    InvalidUrl { url: String, reason: String },

    #[error(transparent)]
    GitHub(#[from] github::Error),

    #[error(transparent)]
    GitLab(#[from] gitlab::Error),
}

impl Error {
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::ParentNotFound(_) => "ParentTeamNotFound",
            Self::GroupNotFound(_) => "GroupNotFound",
            Self::InvalidSpec(_) => "InvalidSpec",
            Self::InvalidUrl { .. } => "InvalidURL",
            Self::GitHub(github::Error::RateLimited { .. })
            | Self::GitLab(gitlab::Error::RateLimited { .. }) => "RateLimited",
            Self::GitHub(_) => "GitHubError",
            Self::GitLab(_) => "GitLabError",
        }
    }

    pub const fn retry_after(&self) -> Option<std::time::Duration> {
        match self {
            Self::GitHub(e) => e.retry_after(),
            Self::GitLab(e) => e.retry_after(),
            _ => None,
        }
    }
}

fn failure(login: &str, err: &github::Error) -> UserIssue {
    UserIssue {
        login: login.to_string(),
        reason: err.to_string(),
    }
}

/// Whether a login that is not on the team or in the organization yet can
/// be added now.
#[derive(Debug, PartialEq, Eq)]
pub enum Gate {
    Ready,
    /// No usable account yet. On an SSO instance the account appears at the
    /// user's first sign-in, and a later pass adds it.
    Waiting(UserIssue),
    Failed(UserIssue),
}

/// Checks that `login` has an active account and, with `join_org`, makes it
/// an organization member first when it is not one, so adding it to a team
/// never depends on an invitation.
pub async fn gate_new_login(
    gh: &github::Client,
    org: &str,
    login: &str,
    join_org: bool,
) -> Result<Gate, Error> {
    let account = gh.account(login).await?;
    if account != Account::Active {
        return Ok(Gate::Waiting(UserIssue {
            login: login.to_string(),
            reason: account.reason().to_string(),
        }));
    }
    if join_org && gh.get_org_membership(org, login).await?.is_none() {
        match gh.set_org_membership(org, login, OrgRole::Member).await {
            Ok(_) => {}
            Err(e) if e.is_user_scoped() => return Ok(Gate::Failed(failure(login, &e))),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(Gate::Ready)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::testing;
    use serde_json::json;
    use wiremock::matchers::{body_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn user(server: &MockServer, login: &str, status: u16, body: serde_json::Value) {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/users/{login}")))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(server)
            .await;
    }

    #[test]
    fn error_reasons() {
        assert_eq!(
            Error::ParentNotFound("eng".into()).reason(),
            "ParentTeamNotFound"
        );
        let gh = github::Error::RateLimited {
            method: "GET".into(),
            path: "/".into(),
            retry_after: std::time::Duration::from_secs(1),
        };
        assert_eq!(Error::from(gh).reason(), "RateLimited");
        let gh = github::Error::Api {
            method: "GET".into(),
            path: "/".into(),
            status: 500,
            message: String::new(),
        };
        assert_eq!(Error::from(gh).reason(), "GitHubError");
        let gl = gitlab::Error::RateLimited {
            method: "GET".into(),
            path: "/".into(),
            retry_after: std::time::Duration::from_secs(2),
        };
        let gl = Error::from(gl);
        assert_eq!(gl.reason(), "RateLimited");
        assert_eq!(gl.retry_after(), Some(std::time::Duration::from_secs(2)));
        let gl = gitlab::Error::Api {
            method: "GET".into(),
            path: "/".into(),
            status: 401,
            message: String::new(),
        };
        assert_eq!(Error::from(gl).reason(), "GitLabError");
        assert_eq!(Error::GroupNotFound("g".into()).reason(), "GroupNotFound");
        assert_eq!(Error::GroupNotFound("g".into()).retry_after(), None);
    }

    #[tokio::test]
    async fn gate_waits_for_missing_and_suspended_accounts() {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let gh = testing::client(&server.uri());
        user(&server, "ghost", 404, json!({"message": "Not Found"})).await;
        user(
            &server,
            "sus",
            200,
            json!({"login": "sus", "suspended_at": "2026-01-01T00:00:00Z"}),
        )
        .await;

        let g = gate_new_login(&gh, "acme", "ghost", true).await.unwrap();
        assert_eq!(
            g,
            Gate::Waiting(UserIssue {
                login: "ghost".into(),
                reason: "NotFound".into()
            })
        );
        let g = gate_new_login(&gh, "acme", "sus", true).await.unwrap();
        assert!(
            matches!(g, Gate::Waiting(ref i) if i.reason == "Suspended"),
            "{g:?}"
        );
    }

    #[tokio::test]
    async fn gate_joins_the_org_only_when_needed() {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let gh = testing::client(&server.uri());
        for login in ["alice", "bob", "carol", "dave"] {
            user(&server, login, 200, json!({"login": login})).await;
        }
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/acme/memberships/alice"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"state": "active", "role": "admin"})),
            )
            .mount(&server)
            .await;
        for login in ["bob", "carol", "dave"] {
            Mock::given(method("GET"))
                .and(path(format!("/api/v3/orgs/acme/memberships/{login}")))
                .respond_with(ResponseTemplate::new(404))
                .mount(&server)
                .await;
        }
        Mock::given(method("PUT"))
            .and(path("/api/v3/orgs/acme/memberships/bob"))
            .and(body_json(json!({"role": "member"})))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"state": "active", "role": "member"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/v3/orgs/acme/memberships/carol"))
            .respond_with(ResponseTemplate::new(422).set_body_json(json!({"message": "blocked"})))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/v3/orgs/acme/memberships/dave"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;

        assert_eq!(
            gate_new_login(&gh, "acme", "alice", true).await.unwrap(),
            Gate::Ready
        );
        assert_eq!(
            gate_new_login(&gh, "acme", "bob", true).await.unwrap(),
            Gate::Ready
        );
        assert_eq!(
            gate_new_login(&gh, "acme", "bob", false).await.unwrap(),
            Gate::Ready
        );
        let g = gate_new_login(&gh, "acme", "carol", true).await.unwrap();
        assert!(
            matches!(g, Gate::Failed(ref i) if i.reason.contains("blocked")),
            "{g:?}"
        );
        assert!(gate_new_login(&gh, "acme", "dave", true).await.is_err());
    }
}
