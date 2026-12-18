//! The console pages of ghes-site-admin-operator: the React bundle built from
//! `web/`, embedded so the operator image serves it without a second
//! container. Every path is relative, so the console also works behind a
//! path prefix.

use axum::Router;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;

const SHELL: &str = include_str!("shell.html");
const SCRIPT: &str = include_str!("../web/dist/app.js");
const STYLESHEET: &str = include_str!("../web/dist/app.css");
const FAVICON: &str = include_str!("favicon.svg");
const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

fn respond(content_type: &'static str, body: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        body,
    )
        .into_response()
}

pub fn router() -> Router {
    Router::new()
        .route(
            "/",
            get(|| async { respond("text/html; charset=utf-8", SHELL) }),
        )
        .route(
            "/assets/app.js",
            get(|| async { respond("text/javascript; charset=utf-8", SCRIPT) }),
        )
        .route(
            "/assets/app.css",
            get(|| async { respond("text/css; charset=utf-8", STYLESHEET) }),
        )
        .route(
            "/assets/favicon.svg",
            get(|| async { respond("image/svg+xml", FAVICON) }),
        )
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt as _;
    use tower::ServiceExt as _;

    use super::*;

    async fn get(uri: &str) -> (StatusCode, String, String) {
        let resp = router()
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let csp = resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .map_or_else(String::new, |v| v.to_str().unwrap().to_string());
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        (status, csp, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn serves_the_shell_and_its_assets_relatively() {
        let (status, csp, body) = get("/").await;
        assert_eq!(status, StatusCode::OK);
        assert!(csp.contains("script-src 'self'"), "{csp}");
        assert!(body.contains(r#"src="assets/app.js""#), "{body}");
        assert!(body.contains(r#"href="assets/app.css""#), "{body}");
        for asset in ["/assets/app.js", "/assets/app.css", "/assets/favicon.svg"] {
            let (status, _, body) = get(asset).await;
            assert_eq!(status, StatusCode::OK, "{asset}");
            assert!(!body.is_empty(), "{asset}");
        }
        assert_eq!(get("/assets/missing.js").await.0, StatusCode::NOT_FOUND);
    }
}
