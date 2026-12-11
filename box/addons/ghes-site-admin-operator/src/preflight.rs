//! Startup checks, in order, before any controller starts: GitLab is
//! reachable and its token has the permissions `PushMirror` needs (when GitLab
//! is configured), then GHES is reachable and its tokens have the
//! permissions the controllers need.

use std::fmt::Display;
use std::future::Future;
use std::time::{Duration, Instant};

use crate::github::{self, Viewer};
use crate::gitlab;

const GHES_SCOPES: [&str; 1] = ["admin:org"];
const GHES_MIRRORING_SCOPES: [&str; 2] = ["admin:org", "repo"];
const MIRROR_SCOPES: [&str; 2] = ["repo", "workflow"];
const GITLAB_SCOPES: [&str; 1] = ["api"];
const MAX_BACKOFF: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("GitLab preflight failed after {attempts} attempt(s): {source}")]
    GitLab {
        attempts: u32,
        #[source]
        source: gitlab::Error,
    },
    #[error("GHES preflight failed after {attempts} attempt(s): {source}")]
    Ghes {
        attempts: u32,
        #[source]
        source: github::Error,
    },
    #[error("GHES mirror token preflight failed after {attempts} attempt(s): {source}")]
    MirrorToken {
        attempts: u32,
        #[source]
        source: github::Error,
    },
    #[error("{token} scopes [{have}] lack {missing}")]
    Permission {
        token: &'static str,
        have: String,
        missing: String,
    },
}

#[cfg(test)]
impl Error {
    const fn attempts(&self) -> Option<u32> {
        match self {
            Self::GitLab { attempts, .. }
            | Self::Ghes { attempts, .. }
            | Self::MirrorToken { attempts, .. } => Some(*attempts),
            Self::Permission { .. } => None,
        }
    }
}

/// Fails when known scopes lack a required one. Unknown scopes, as for a
/// fine-grained token, cannot be checked and only produce a warning.
fn require(
    token: &'static str,
    scopes: Option<&[String]>,
    required: &[&str],
) -> Result<Vec<String>, Error> {
    let Some(scopes) = scopes else {
        return Ok(vec![format!(
            "{token} reports no scopes, so its permissions cannot be checked before the first sync"
        )]);
    };
    let missing: Vec<&str> = required
        .iter()
        .copied()
        .filter(|want| !scopes.iter().any(|s| s == want))
        .collect();
    if missing.is_empty() {
        Ok(Vec::new())
    } else {
        Err(Error::Permission {
            token,
            have: scopes.join(", "),
            missing: missing.join(", "),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitLabReport {
    pub version: Option<String>,
    pub user: gitlab::User,
    pub scopes: Option<Vec<String>>,
    pub attempts: u32,
    pub latency: Duration,
}

impl GitLabReport {
    /// Fails on a missing `api` scope. A token that is not an administrator
    /// only warns, since it still mirrors the groups it can see.
    pub fn check(&self) -> Result<Vec<String>, Error> {
        let mut warnings = require("GitLab token", self.scopes.as_deref(), &GITLAB_SCOPES)?;
        if !self.user.is_admin {
            warnings.push(format!(
                "GitLab user {} is not an administrator, allGroups mirrors only the projects it can see",
                self.user.username
            ));
        }
        Ok(warnings)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub version: Option<String>,
    pub viewer: Viewer,
    pub attempts: u32,
    pub latency: Duration,
}

impl Report {
    /// Fails when the token lacks `admin:org`, or `repo` too when `PushMirror`
    /// is configured, since it creates repositories and grants push access.
    pub fn check(&self, mirroring: bool) -> Result<Vec<String>, Error> {
        let required: &[&str] = if mirroring {
            &GHES_MIRRORING_SCOPES
        } else {
            &GHES_SCOPES
        };
        require("GHES token", self.viewer.scopes.as_deref(), required)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirrorReport {
    pub viewer: Viewer,
    pub attempts: u32,
}

impl MirrorReport {
    /// Fails without `repo` and `workflow`: GitLab pushes with this token,
    /// and GHES rejects a push that changes `.github/workflows` without
    /// `workflow`.
    pub fn check(&self) -> Result<Vec<String>, Error> {
        require(
            "GHES mirror token",
            self.viewer.scopes.as_deref(),
            &MIRROR_SCOPES,
        )
    }
}

trait Retryable: Display {
    fn transient(&self) -> bool;
    fn delay(&self) -> Option<Duration>;
}

impl Retryable for github::Error {
    fn transient(&self) -> bool {
        self.is_transient()
    }
    fn delay(&self) -> Option<Duration> {
        self.retry_after()
    }
}

impl Retryable for gitlab::Error {
    fn transient(&self) -> bool {
        self.is_transient()
    }
    fn delay(&self) -> Option<Duration> {
        self.retry_after()
    }
}

/// Runs `check` until it succeeds, retrying network errors, server errors,
/// and rate limits up to `attempts` times with a doubling backoff. Returns
/// the attempt count with the result.
async fn retry<T, E, F, Fut>(
    what: &str,
    attempts: u32,
    backoff: Duration,
    mut check: F,
) -> Result<(T, u32), (E, u32)>
where
    E: Retryable,
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let mut delay = backoff;
    let mut attempt = 1;
    loop {
        match check().await {
            Ok(v) => return Ok((v, attempt)),
            Err(e) if e.transient() && attempt < attempts => {
                let wait = e.delay().unwrap_or(delay).min(MAX_BACKOFF);
                tracing::warn!(
                    attempt,
                    retry_in_ms = wait.as_millis(),
                    "{what} preflight attempt failed, {e}"
                );
                tokio::time::sleep(wait).await;
                delay = (delay * 2).min(MAX_BACKOFF);
                attempt += 1;
            }
            Err(e) => return Err((e, attempt)),
        }
    }
}

async fn gitlab_probe(
    gl: &gitlab::Client,
) -> Result<(Option<String>, gitlab::User, Option<Vec<String>>), gitlab::Error> {
    let version = gl.version().await?;
    let user = gl.current_user().await?;
    let scopes = gl.token_scopes().await?;
    Ok((version, user, scopes))
}

/// Calls GitLab `GET /version`, `GET /user`, and `GET
/// /personal_access_tokens/self`.
pub async fn gitlab(
    gl: &gitlab::Client,
    attempts: u32,
    backoff: Duration,
) -> Result<GitLabReport, Error> {
    let started = Instant::now();
    let ((version, user, scopes), attempt) =
        retry("GitLab", attempts, backoff, || gitlab_probe(gl))
            .await
            .map_err(|(source, attempts)| Error::GitLab { attempts, source })?;
    Ok(GitLabReport {
        version,
        user,
        scopes,
        attempts: attempt,
        latency: started.elapsed(),
    })
}

async fn ghes_probe(gh: &github::Client) -> Result<(Option<String>, Viewer), github::Error> {
    let version = gh.installed_version().await?;
    let viewer = gh.viewer().await?;
    Ok((version, viewer))
}

/// Calls GHES `GET /meta` and `GET /user` with the operator token.
pub async fn ghes(gh: &github::Client, attempts: u32, backoff: Duration) -> Result<Report, Error> {
    let started = Instant::now();
    let ((version, viewer), attempt) = retry("GHES", attempts, backoff, || ghes_probe(gh))
        .await
        .map_err(|(source, attempts)| Error::Ghes { attempts, source })?;
    Ok(Report {
        version,
        viewer,
        attempts: attempt,
        latency: started.elapsed(),
    })
}

/// Calls GHES `GET /user` with the mirror token, whose login goes into every
/// push URL.
pub async fn mirror_token(
    pusher: &github::Client,
    attempts: u32,
    backoff: Duration,
) -> Result<MirrorReport, Error> {
    let (viewer, attempt) = retry("GHES mirror token", attempts, backoff, || pusher.viewer())
        .await
        .map_err(|(source, attempts)| Error::MirrorToken { attempts, source })?;
    Ok(MirrorReport {
        viewer,
        attempts: attempt,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::testing;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn meta(server: &MockServer) {
        Mock::given(method("GET"))
            .and(path("/api/v3/meta"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"installed_version": "3.17.2"})),
            )
            .mount(server)
            .await;
    }

    async fn user(server: &MockServer, template: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path("/api/v3/user"))
            .respond_with(template)
            .mount(server)
            .await;
    }

    fn ok_user(scopes: &str) -> ResponseTemplate {
        ResponseTemplate::new(200)
            .insert_header("x-oauth-scopes", scopes)
            .set_body_json(json!({"login": "site-admin", "site_admin": true}))
    }

    async fn setup() -> (MockServer, github::Client) {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let gh = testing::client(&server.uri());
        (server, gh)
    }

    async fn gitlab_server(
        server: &MockServer,
        user: serde_json::Value,
        scopes: ResponseTemplate,
    ) -> gitlab::Client {
        Mock::given(method("GET"))
            .and(path("/gl/api/v4/version"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"version": "18.6.1"})))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/gl/api/v4/user"))
            .respond_with(ResponseTemplate::new(200).set_body_json(user))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/gl/api/v4/personal_access_tokens/self"))
            .respond_with(scopes)
            .mount(server)
            .await;
        gitlab::testing::client(&format!("{}/gl", server.uri()))
    }

    fn viewer(scopes: Option<&[&str]>) -> Viewer {
        Viewer {
            login: "bot".into(),
            site_admin: false,
            scopes: scopes.map(|s| s.iter().map(|x| (*x).to_string()).collect()),
        }
    }

    #[test]
    fn require_fails_only_on_known_missing_scopes() {
        let have = vec!["repo".to_string()];
        let err = require("GHES token", Some(&have), &["admin:org", "repo"]).unwrap_err();
        assert_eq!(err.to_string(), "GHES token scopes [repo] lack admin:org");
        assert_eq!(err.attempts(), None);
        assert_eq!(
            require("GHES token", Some(&have), &["repo"]).unwrap(),
            Vec::<String>::new()
        );
        let w = require("GHES token", None, &["repo"]).unwrap();
        assert!(w[0].contains("reports no scopes"), "{w:?}");
    }

    #[tokio::test]
    async fn ghes_passes_with_version_and_viewer() {
        let (server, gh) = setup().await;
        meta(&server).await;
        user(&server, ok_user("admin:org, repo")).await;

        let r = ghes(&gh, 3, Duration::ZERO).await.unwrap();
        assert_eq!(r.version.as_deref(), Some("3.17.2"));
        assert_eq!(r.viewer.login, "site-admin");
        assert!(r.viewer.site_admin);
        assert_eq!(r.attempts, 1);
        assert_eq!(r.check(true).unwrap(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn ghes_needs_repo_only_with_mirroring() {
        let (server, gh) = setup().await;
        meta(&server).await;
        user(&server, ok_user("admin:org")).await;

        let r = ghes(&gh, 1, Duration::ZERO).await.unwrap();
        assert_eq!(r.check(false).unwrap(), Vec::<String>::new());
        let err = r.check(true).unwrap_err();
        assert!(err.to_string().contains("lack repo"), "{err}");
    }

    #[tokio::test]
    async fn rejected_token_fails_without_retry() {
        let (server, gh) = setup().await;
        meta(&server).await;
        Mock::given(method("GET"))
            .and(path("/api/v3/user"))
            .respond_with(
                ResponseTemplate::new(401).set_body_json(json!({"message": "Bad credentials"})),
            )
            .expect(1)
            .mount(&server)
            .await;

        let err = ghes(&gh, 5, Duration::ZERO).await.unwrap_err();
        assert_eq!(err.attempts(), Some(1));
        assert!(matches!(&err, Error::Ghes { source, .. } if source.status() == Some(401)));
        assert!(err.to_string().contains("Bad credentials"), "{err}");
    }

    #[tokio::test]
    async fn server_errors_are_retried_until_success() {
        let (server, gh) = setup().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/meta"))
            .respond_with(ResponseTemplate::new(503))
            .up_to_n_times(2)
            .mount(&server)
            .await;
        meta(&server).await;
        user(&server, ok_user("admin:org")).await;

        let r = ghes(&gh, 3, Duration::ZERO).await.unwrap();
        assert_eq!(r.attempts, 3);
    }

    #[tokio::test]
    async fn gitlab_checks_reachability_and_permissions() {
        let (server, _) = setup().await;
        let gl = gitlab_server(
            &server,
            json!({"username": "gl-admin", "is_admin": true}),
            ResponseTemplate::new(200).set_body_json(json!({"scopes": ["api"]})),
        )
        .await;
        let r = gitlab(&gl, 3, Duration::ZERO).await.unwrap();
        assert_eq!(r.version.as_deref(), Some("18.6.1"));
        assert_eq!(r.user.username, "gl-admin");
        assert_eq!(r.check().unwrap(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn gitlab_fails_without_api_and_warns_for_non_admins() {
        let (server, _) = setup().await;
        let gl = gitlab_server(
            &server,
            json!({"username": "gl-bot"}),
            ResponseTemplate::new(200).set_body_json(json!({"scopes": ["read_api"]})),
        )
        .await;
        let r = gitlab(&gl, 1, Duration::ZERO).await.unwrap();
        let err = r.check().unwrap_err();
        assert_eq!(err.to_string(), "GitLab token scopes [read_api] lack api");

        let ok = GitLabReport {
            scopes: Some(vec!["api".into()]),
            ..r
        };
        let w = ok.check().unwrap();
        assert!(w[0].contains("not an administrator"), "{w:?}");
    }

    #[tokio::test]
    async fn gitlab_retries_and_reports_a_rejected_token() {
        let (server, _) = setup().await;
        Mock::given(method("GET"))
            .and(path("/gl/api/v4/version"))
            .respond_with(ResponseTemplate::new(503))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/gl/api/v4/version"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let gl = gitlab::testing::client(&format!("{}/gl", server.uri()));
        let err = gitlab(&gl, 3, Duration::ZERO).await.unwrap_err();
        assert!(matches!(err, Error::GitLab { attempts: 2, .. }), "{err:?}");
    }

    #[tokio::test]
    async fn mirror_token_needs_repo_and_workflow() {
        let (server, gh) = setup().await;
        user(
            &server,
            ResponseTemplate::new(200)
                .insert_header("x-oauth-scopes", "repo")
                .set_body_json(json!({"login": "mirror-bot"})),
        )
        .await;
        let r = mirror_token(&gh, 1, Duration::ZERO).await.unwrap();
        assert_eq!(r.viewer.login, "mirror-bot");
        let err = r.check().unwrap_err();
        assert!(err.to_string().contains("lack workflow"), "{err}");
        let ok = MirrorReport {
            viewer: viewer(Some(&["repo", "workflow"])),
            attempts: 1,
        };
        assert_eq!(ok.check().unwrap(), Vec::<String>::new());

        server.reset().await;
        user(&server, ResponseTemplate::new(401)).await;
        let err = mirror_token(&gh, 3, Duration::ZERO).await.unwrap_err();
        assert!(err.to_string().contains("mirror token"), "{err}");
    }

    #[tokio::test]
    async fn unreachable_host_fails_after_all_attempts() {
        crate::install_crypto_provider();
        let gh = testing::client("http://127.0.0.1:1");
        let err = ghes(&gh, 2, Duration::ZERO).await.unwrap_err();
        assert_eq!(err.attempts(), Some(2));
        assert!(matches!(
            err,
            Error::Ghes {
                source: github::Error::Transport { .. },
                ..
            }
        ));
    }
}
