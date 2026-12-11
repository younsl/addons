//! The REST client the crawl runs on, shared by every Git provider.

use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderValue};
use serde::de::DeserializeOwned;
use tokio_util::sync::CancellationToken;

use crate::coverage::adaptive::{
    AdaptiveLimiter, OUTCOME_BACK_PRESSURE, OUTCOME_IGNORED, OUTCOME_OK, new_adaptive_limiter,
    sleep_cancellable,
};
use crate::coverage::{Error, Res};

/// maxResponseBytes caps a single API response body. A repository file is
/// read whole into memory, and the scan reads many of them concurrently.
const MAX_RESPONSE_BYTES: usize = 8 << 20;

/// apiTimeout bounds one request. Tree listings on a large monorepo are the
/// slow case.
const API_TIMEOUT: Duration = Duration::from_secs(60);

/// saturationThreshold is how long a caller must wait for a slot before the
/// limit counts as the thing holding the scan back. A non-zero floor keeps
/// scheduling noise from reading as demand.
const SATURATION_THRESHOLD: Duration = Duration::from_millis(1);

/// retries bounds how often one request is re-attempted after a retryable
/// failure. It is a constant rather than a setting: the useful range is small,
/// and how hard to push is now the limiter's decision, not a number to tune.
const RETRIES: i64 = 3;

/// maxPages bounds pagination so an instance that keeps advertising a next
/// page cannot make one scan run forever.
const MAX_PAGES: i64 = 500;

/// maxRateLimitPause caps the wait a rate-limit reset time asks for. GitHub
/// names the end of its hourly window, which can be most of an hour away.
const MAX_RATE_LIMIT_PAUSE: Duration = Duration::from_secs(300);

/// ApiOptions configures a client.
#[derive(Debug, Clone, Default)]
pub struct ApiOptions {
    pub api_base_url: String,
    /// Sent on every request: the credential, and whatever else the provider
    /// requires, such as GitHub's User-Agent and API version.
    pub headers: HeaderMap,
    /// Names the provider in error messages and logs.
    pub label: &'static str,
    /// Cancels every in-flight and future request.
    pub cancel: CancellationToken,
}

/// ApiClient is a REST client that finds its own safe request rate.
///
/// It has no rate setting. In-flight requests are bounded by an adaptive limiter
/// that ramps up while the instance keeps answering promptly and cuts back the
/// moment it does not; see `adaptive.rs`. Back-pressure applies to every caller
/// rather than only the one that hit it, because per-request backoff alone
/// leaves the other scan workers firing at the same rate and the instance never
/// gets back under its limit.
pub struct ApiClient {
    api_base_url: String,
    label: &'static str,
    client: reqwest::Client,
    limiter: Arc<AdaptiveLimiter>,
    cancel: CancellationToken,
}

pub fn new_api_client(o: ApiOptions) -> ApiClient {
    let client = crate::outbound::client_builder()
        .timeout(API_TIMEOUT)
        .default_headers(o.headers)
        // The credential travels in a header that is not stripped on a
        // cross-host redirect, so following one would hand it to whatever the
        // instance named.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_default();
    ApiClient {
        api_base_url: o.api_base_url.trim_end_matches('/').to_string(),
        label: if o.label.is_empty() { "api" } else { o.label },
        client,
        limiter: new_adaptive_limiter(),
        cancel: o.cancel,
    }
}

/// One request: a path under the API base or an absolute URL already checked
/// to be under it, an optional Accept override and an optional JSON body,
/// which makes it a POST.
struct Call<'a> {
    path: &'a str,
    accept: Option<&'static str>,
    body: Option<&'a serde_json::Value>,
}

impl ApiClient {
    /// ConcurrencyStats reports the limiter's current and peak in-flight limit,
    /// so a scan can say what rate it settled on instead of that being invisible.
    pub fn concurrency_stats(&self) -> (i64, i64) {
        self.limiter.stats()
    }

    pub(crate) const fn label(&self) -> &'static str {
        self.label
    }

    fn url_for(&self, path: &str) -> String {
        if path.starts_with("http://") || path.starts_with("https://") {
            path.to_string()
        } else {
            format!("{}/{}", self.api_base_url, path.trim_start_matches('/'))
        }
    }

    /// do performs one request with rate limiting, retrying transport errors,
    /// rate limits and 5xx. The caller owns reading the returned body.
    async fn do_request(&self, call: &Call<'_>) -> Res<reqwest::Response> {
        let url = self.url_for(call.path);
        let label = self.label;
        let path = call.path;

        let mut last_err: Option<Error> = None;
        for attempt in 0..=RETRIES {
            // Waiting for a slot is itself the signal that the limit, not the
            // workload, is the constraint; the limiter only ramps up on that
            // evidence.
            let wait_start = Instant::now();
            self.limiter.acquire(&self.cancel).await?;
            let saturated = wait_start.elapsed() > SATURATION_THRESHOLD;

            let mut req = match call.body {
                Some(body) => self.client.post(&url).json(body),
                None => self.client.get(&url),
            };
            if let Some(accept) = call.accept {
                req = req.header(reqwest::header::ACCEPT, accept);
            }
            let started = Instant::now();
            let sent = req.send().await;
            let rtt = started.elapsed();
            let resp = match sent {
                Ok(resp) => resp,
                Err(e) => {
                    // A transport failure or a timeout is what an overloaded
                    // instance looks like from here, so it counts as back-pressure.
                    self.limiter.release(OUTCOME_BACK_PRESSURE, rtt, saturated);
                    if self.cancel.is_cancelled() {
                        return Err(Error::Cancelled);
                    }
                    last_err = Some(Error::Http(e.to_string()));
                    sleep_cancellable(
                        &self.cancel,
                        Duration::from_millis(((attempt + 1) * 500) as u64),
                    )
                    .await?;
                    continue;
                }
            };

            let status = resp.status();
            if let Some(wait) = rate_limit_wait(status, resp.headers()) {
                // The service named a wait, so honour it; the limiter's own cut
                // is not a substitute for a Retry-After.
                if !wait.is_zero() {
                    tracing::warn!(r#for = ?wait, provider = label, "coverage: the API asked for a pause");
                    self.limiter.pause(wait);
                }
                drain(resp).await;
                self.limiter.release(OUTCOME_BACK_PRESSURE, rtt, saturated);
                last_err = Some(Error::Msg(format!(
                    "{label} API rate limited ({})",
                    status.as_u16()
                )));
                continue;
            }
            if is_not_found(status) {
                drain(resp).await;
                // A missing or invisible resource says nothing about capacity.
                self.limiter.release(OUTCOME_IGNORED, rtt, saturated);
                return Err(Error::NotFoundAt {
                    path: path.to_string(),
                    status: status.as_u16(),
                });
            }
            if status.as_u16() >= 500 {
                drain(resp).await;
                self.limiter.release(OUTCOME_BACK_PRESSURE, rtt, saturated);
                last_err = Some(Error::Msg(format!(
                    "{label} API {path} returned {}",
                    status.as_u16()
                )));
                sleep_cancellable(
                    &self.cancel,
                    Duration::from_millis(((attempt + 1) * 500) as u64),
                )
                .await?;
                continue;
            }
            if status.as_u16() >= 300 {
                drain(resp).await;
                self.limiter.release(OUTCOME_IGNORED, rtt, saturated);
                return Err(Error::Msg(format!(
                    "{label} API {path} returned {}",
                    status.as_u16()
                )));
            }

            // The body is still to be read by the caller, so the slot is released
            // here rather than after: what the limiter measures is the service's
            // response time, not how long forklift takes to parse it.
            self.limiter.release(OUTCOME_OK, rtt, saturated);
            return Ok(resp);
        }
        Err(last_err.unwrap_or_else(|| Error::Msg(format!("{label} API {path} failed"))))
    }

    /// GetJSON decodes one JSON response into `T`.
    pub async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Res<T> {
        let resp = self
            .do_request(&Call {
                path,
                accept: None,
                body: None,
            })
            .await?;
        let body = read_capped(resp).await?;
        serde_json::from_slice(&body).map_err(Error::from)
    }

    /// GetText reads one response body as text, capped at
    /// [`MAX_RESPONSE_BYTES`].
    pub async fn get_text(&self, path: &str) -> Res<String> {
        self.get_text_as(path, None).await
    }

    /// GetTextAs is GetText with an Accept override, which is how GitHub is
    /// asked for a file's raw bytes instead of its JSON envelope.
    pub(crate) async fn get_text_as(
        &self,
        path: &str,
        accept: Option<&'static str>,
    ) -> Res<String> {
        let resp = self
            .do_request(&Call {
                path,
                accept,
                body: None,
            })
            .await?;
        let body = read_capped(resp).await?;
        Ok(String::from_utf8_lossy(&body).into_owned())
    }

    /// PostJSON sends a JSON body and decodes the JSON answer. GitHub's GraphQL
    /// endpoint is the only caller.
    pub(crate) async fn post_json<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Res<T> {
        let resp = self
            .do_request(&Call {
                path,
                accept: None,
                body: Some(body),
            })
            .await?;
        let body = read_capped(resp).await?;
        serde_json::from_slice(&body).map_err(Error::from)
    }

    /// A Link header may only lead back under the API base: following one
    /// anywhere else would send the credential there.
    fn same_api(&self, url: &str) -> bool {
        url.starts_with(&format!("{}/", self.api_base_url))
    }
}

/// is_not_found covers every status that means "nothing readable here": 404,
/// a 403 that is not a rate limit, and the 409 GitHub answers for an empty
/// repository.
const fn is_not_found(status: reqwest::StatusCode) -> bool {
    matches!(status.as_u16(), 403 | 404 | 409)
}

/// rate_limit_wait reports whether a response is a rate limit and how long the
/// service asked to wait, zero when it named no time.
///
/// GitLab answers 429 with Retry-After. GitHub answers 403 or 429 with either
/// Retry-After (secondary limits) or `x-ratelimit-remaining: 0` and a reset
/// time (the primary hourly window). A plain 403 is a permission problem.
fn rate_limit_wait(status: reqwest::StatusCode, headers: &HeaderMap) -> Option<Duration> {
    let code = status.as_u16();
    if code != 429 && code != 403 {
        return None;
    }
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let retry_after = header("retry-after").and_then(|v| v.trim().parse::<u64>().ok());
    let exhausted = header("x-ratelimit-remaining").is_some_and(|v| v.trim() == "0");
    if code == 403 && retry_after.is_none() && !exhausted {
        return None;
    }
    let wait = retry_after.map(Duration::from_secs).or_else(|| {
        let reset = header("x-ratelimit-reset")?.trim().parse::<i64>().ok()?;
        let secs = reset - chrono::Utc::now().timestamp();
        Some(Duration::from_secs(secs.max(1) as u64))
    });
    Some(wait.map_or(Duration::ZERO, |w| w.min(MAX_RATE_LIMIT_PAUSE)))
}

async fn drain(resp: reqwest::Response) {
    let _ = resp.bytes().await;
}

async fn read_capped(resp: reqwest::Response) -> Res<Vec<u8>> {
    let body = resp.bytes().await.map_err(|e| Error::Http(e.to_string()))?;
    let end = body.len().min(MAX_RESPONSE_BYTES);
    Ok(body[..end].to_vec())
}

/// next_link reads the `rel="next"` target of an RFC 8288 Link header.
fn next_link(headers: &HeaderMap) -> Option<String> {
    let value = headers.get("link")?.to_str().ok()?;
    value.split(',').find_map(|part| {
        let (target, params) = part.split_once(';')?;
        let is_next = params
            .split(';')
            .any(|p| p.trim().eq_ignore_ascii_case("rel=\"next\""));
        if !is_next {
            return None;
        }
        Some(
            target
                .trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_string(),
        )
    })
}

/// get_pages follows GitLab's `x-next-page` header or GitHub's `Link` header,
/// appending each page's items. `T` is decoded per page rather than accumulated
/// as raw JSON so a large project list is not held twice.
pub async fn get_pages<T: DeserializeOwned>(c: &ApiClient, path: &str) -> Res<Vec<T>> {
    let mut collected: Vec<T> = Vec::new();
    let mut page: i64 = 1;
    let sep = if path.contains('?') { "&" } else { "?" };
    let mut next_url = format!("{path}{sep}page={page}");
    for _ in 0..MAX_PAGES {
        let resp = c
            .do_request(&Call {
                path: &next_url,
                accept: None,
                body: None,
            })
            .await?;
        let headers = resp.headers().clone();
        let body = read_capped(resp).await?;
        let batch: Vec<T> = serde_json::from_slice(&body)?;
        collected.extend(batch);

        let gitlab_next = headers
            .get("x-next-page")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<i64>().ok());
        if let Some(parsed) = gitlab_next {
            if parsed <= page {
                break;
            }
            page = parsed;
            next_url = format!("{path}{sep}page={page}");
            continue;
        }
        match next_link(&headers) {
            Some(link) if c.same_api(&link) => next_url = link,
            Some(link) => {
                return Err(Error::Msg(format!(
                    "{} API pagination pointed outside the API base: {link}",
                    c.label()
                )));
            }
            None => break,
        }
    }
    Ok(collected)
}

pub(crate) fn header_value(v: &str) -> HeaderValue {
    HeaderValue::from_str(v).unwrap_or_else(|_| HeaderValue::from_static(""))
}

#[cfg(test)]
mod tests {
    use reqwest::header::HeaderMap;

    use super::{MAX_RATE_LIMIT_PAUSE, header_value, next_link, rate_limit_wait};

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, header_value(v));
        }
        h
    }

    #[test]
    fn next_link_reads_rel_next() {
        let h = headers(&[(
            "link",
            r#"<https://ghe.example.com/api/v3/user/repos?page=2>; rel="next", <https://ghe.example.com/api/v3/user/repos?page=5>; rel="last""#,
        )]);
        assert_eq!(
            next_link(&h).as_deref(),
            Some("https://ghe.example.com/api/v3/user/repos?page=2")
        );
        let last_only = headers(&[("link", r#"<https://x.example.com/a?page=1>; rel="prev""#)]);
        assert_eq!(next_link(&last_only), None);
    }

    #[test]
    fn rate_limit_wait_tells_a_limit_from_a_permission_error() {
        let forbidden = reqwest::StatusCode::FORBIDDEN;
        assert_eq!(rate_limit_wait(forbidden, &HeaderMap::new()), None);
        assert_eq!(
            rate_limit_wait(forbidden, &headers(&[("retry-after", "7")])),
            Some(std::time::Duration::from_secs(7))
        );
        let far = (chrono::Utc::now().timestamp() + 3600).to_string();
        assert_eq!(
            rate_limit_wait(
                forbidden,
                &headers(&[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", &far)])
            ),
            Some(MAX_RATE_LIMIT_PAUSE)
        );
        assert_eq!(
            rate_limit_wait(reqwest::StatusCode::TOO_MANY_REQUESTS, &HeaderMap::new()),
            Some(std::time::Duration::ZERO)
        );
        assert_eq!(
            rate_limit_wait(reqwest::StatusCode::NOT_FOUND, &HeaderMap::new()),
            None
        );
    }
}
