//! Startup check that GHES is reachable and accepts the token, before any
//! controller starts.

use std::time::{Duration, Instant};

use crate::github::{self, Viewer};

const REQUIRED_SCOPE: &str = "admin:org";
const MAX_BACKOFF: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
#[error("GHES preflight failed after {attempts} attempt(s): {last_error}")]
pub struct Error {
    pub attempts: u32,
    pub last_error: github::Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub version: Option<String>,
    pub viewer: Viewer,
    pub attempts: u32,
    pub latency: Duration,
}

impl Report {
    /// Problems that do not stop the operator but will fail its writes.
    pub fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(scopes) = &self.viewer.scopes
            && !scopes.iter().any(|s| s == REQUIRED_SCOPE)
        {
            out.push(format!(
                "token scopes [{}] lack {REQUIRED_SCOPE}, team and organization changes will be rejected",
                scopes.join(", ")
            ));
        }
        out
    }
}

async fn check(gh: &github::Client) -> Result<(Option<String>, Viewer), github::Error> {
    let version = gh.installed_version().await?;
    let viewer = gh.viewer().await?;
    Ok((version, viewer))
}

/// Calls `GET /meta` and `GET /user`. Network errors, server errors, and
/// rate limits are retried up to `attempts` times with a doubling backoff.
/// Any other failure, such as a rejected token, fails at once.
pub async fn run(gh: &github::Client, attempts: u32, backoff: Duration) -> Result<Report, Error> {
    let started = Instant::now();
    let mut delay = backoff;
    let mut attempt = 1;
    loop {
        match check(gh).await {
            Ok((version, viewer)) => {
                return Ok(Report {
                    version,
                    viewer,
                    attempts: attempt,
                    latency: started.elapsed(),
                });
            }
            Err(source) if source.is_transient() && attempt < attempts => {
                let wait = source.retry_after().unwrap_or(delay).min(MAX_BACKOFF);
                tracing::warn!(
                    attempt,
                    retry_in_ms = wait.as_millis(),
                    "GHES preflight attempt failed, {source}"
                );
                tokio::time::sleep(wait).await;
                delay = (delay * 2).min(MAX_BACKOFF);
                attempt += 1;
            }
            Err(source) => {
                return Err(Error {
                    attempts: attempt,
                    last_error: source,
                });
            }
        }
    }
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

    #[tokio::test]
    async fn passes_with_version_and_viewer() {
        let (server, gh) = setup().await;
        meta(&server).await;
        user(&server, ok_user("admin:org, repo")).await;

        let r = run(&gh, 3, Duration::ZERO).await.unwrap();
        assert_eq!(r.version.as_deref(), Some("3.17.2"));
        assert_eq!(r.viewer.login, "site-admin");
        assert!(r.viewer.site_admin);
        assert_eq!(r.attempts, 1);
        assert_eq!(r.warnings(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn warns_on_a_missing_scope() {
        let (server, gh) = setup().await;
        meta(&server).await;
        user(&server, ok_user("repo")).await;

        let r = run(&gh, 1, Duration::ZERO).await.unwrap();
        let w = r.warnings();
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("lack admin:org"), "{w:?}");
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

        let err = run(&gh, 5, Duration::ZERO).await.unwrap_err();
        assert_eq!(err.attempts, 1);
        assert_eq!(err.last_error.status(), Some(401));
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

        let r = run(&gh, 3, Duration::ZERO).await.unwrap();
        assert_eq!(r.attempts, 3);
    }

    #[tokio::test]
    async fn unreachable_host_fails_after_all_attempts() {
        crate::install_crypto_provider();
        let gh = testing::client("http://127.0.0.1:1");
        let err = run(&gh, 2, Duration::ZERO).await.unwrap_err();
        assert_eq!(err.attempts, 2);
        assert!(matches!(err.last_error, github::Error::Transport { .. }));
    }
}
