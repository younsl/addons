//! The connection check the console runs against the configured Git host.

use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::coverage::host::{GitLabCheck, validate_gitlab_url};
use crate::coverage::{Provider, Scanner, github};

/// checkTimeout bounds the connection check. The console calls it on load, so
/// an unreachable instance has to fail quickly rather than hang the page.
const CHECK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Default, Deserialize)]
struct VersionBody {
    #[serde(default)]
    version: String,
}

impl Scanner {
    /// CheckGitHost asks the configured instance who it is, with the token.
    ///
    /// Both endpoints require authentication, so a 200 proves the URL is
    /// reachable and the token is accepted, while a 401 separates a bad token
    /// from a bad URL. GitLab answers `/api/v4/version` with its version.
    /// GitHub answers `/user`, and Enterprise Server names its version in the
    /// `x-github-enterprise-version` header. The request is made directly
    /// rather than through the scan client so the raw status survives instead
    /// of being folded into the retry and back-pressure classification a crawl
    /// needs.
    pub async fn check_git_host(&self) -> GitLabCheck {
        let base = self.git_url();
        let provider = self.provider();
        let mut out = GitLabCheck {
            url: base.clone(),
            provider,
            ..GitLabCheck::default()
        };
        if base.is_empty() || self.git_token.is_empty() {
            return out;
        }
        let msg = validate_gitlab_url(&base);
        if !msg.is_empty() {
            out.error = msg;
            return out;
        }
        out.configured = true;

        let client = match crate::outbound::client_builder()
            .timeout(CHECK_TIMEOUT)
            // A redirect would carry the token somewhere the configuration never
            // named, so the check reports the redirect instead of following it.
            .redirect(reqwest::redirect::Policy::none())
            .build()
        {
            Ok(client) => client,
            Err(e) => {
                out.error = e.to_string();
                return out;
            }
        };

        let api = provider.api_base(&base);
        let req = match provider {
            Provider::GitLab => client
                .get(format!("{api}/version"))
                .header("PRIVATE-TOKEN", &self.git_token),
            Provider::GitHub => github::default_headers().into_iter().fold(
                client
                    .get(format!("{api}/user"))
                    .bearer_auth(&self.git_token),
                |req, (k, v)| req.header(k, v),
            ),
        };

        let started = Instant::now();
        let sent = req.send().await;
        out.latency_ms = started.elapsed().as_millis() as i64;
        let resp = match sent {
            Ok(resp) => resp,
            Err(e) => {
                out.error = e.to_string();
                return out;
            }
        };
        let status = resp.status();
        out.status = i64::from(status.as_u16());
        let enterprise_version = resp
            .headers()
            .get("x-github-enterprise-version")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string();

        let body = resp.bytes().await.unwrap_or_default();
        let body = &body[..body.len().min(8 << 10)];
        if status == reqwest::StatusCode::OK {
            out.version = match provider {
                Provider::GitLab => {
                    serde_json::from_slice::<VersionBody>(body).map_or_default(|v| v.version)
                }
                Provider::GitHub => enterprise_version,
            };
            out.reachable = true;
        } else if status == reqwest::StatusCode::UNAUTHORIZED
            || status == reqwest::StatusCode::FORBIDDEN
        {
            out.error = format!(
                "the access token was rejected; {}",
                provider.token_scope_hint()
            );
        } else {
            out.error = format!("the API returned HTTP {}", status.as_u16());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use crate::coverage::scan::tests::{HOST, install_crypto_provider, new_mem_store, with_host};
    use crate::coverage::{Provider, Scanner, ScannerOptions, Store};

    #[tokio::test]
    async fn github_check_reads_the_enterprise_version() {
        install_crypto_provider();
        let srv = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/user"))
            .and(header("authorization", "Bearer test-token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("x-github-enterprise-version", "3.22.8")
                    .set_body_json(serde_json::json!({"login": "forklift-bot"})),
            )
            .mount(&srv)
            .await;
        let scanner = Scanner::new(ScannerOptions {
            store: new_mem_store(with_host(HOST)) as Arc<dyn Store>,
            enabled: true,
            provider: Provider::GitHub,
            git_url: srv.uri(),
            git_token: "test-token".to_string(),
            forklift_host: format!("https://{HOST}"),
        });
        let got = scanner.check_git_host().await;
        assert!(got.reachable, "{got:?}");
        assert_eq!(got.version, "3.22.8");
        assert_eq!(got.provider, Provider::GitHub);
    }
}
