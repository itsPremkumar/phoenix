//! Same-origin Vite asset serving without disguising missing API/assets as HTML.

use std::path::Path;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};

pub(crate) fn attach<S: Clone + Send + Sync + 'static>(
    router: Router<S>,
    directory: &Path,
) -> Router<S> {
    let files = ServeDir::new(directory);
    let index = ServeFile::new(directory.join("index.html"));
    router.fallback_service(tower::service_fn(move |request: Request| {
        let files = files.clone();
        let index = index.clone();
        async move {
            let path = request.uri().path();
            if path == "/api" || path.starts_with("/api/") || path.starts_with("/.well-known/") {
                // An empty native 404 is the compatibility relay's missing-route
                // contract. It is never a successful SPA document.
                return Ok::<Response, std::convert::Infallible>(
                    StatusCode::NOT_FOUND.into_response(),
                );
            }
            let spa = path == "/"
                || path
                    .strip_prefix("/bots/")
                    .is_some_and(|name| !name.is_empty() && !name.contains('/'));
            let assets = path.starts_with("/assets/");
            let response = if spa {
                index.oneshot(request).await
            } else {
                files.oneshot(request).await
            };
            let mut response = response
                .unwrap_or_else(|error| match error {})
                .map(Body::new);
            if spa {
                response
                    .headers_mut()
                    .insert(header::CACHE_CONTROL, "no-cache".parse().unwrap());
            } else if assets && response.status().is_success() {
                response.headers_mut().insert(
                    header::CACHE_CONTROL,
                    "public, max-age=31536000, immutable".parse().unwrap(),
                );
            }
            Ok(response)
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::routing::get;

    fn application() -> (Router, tempfile::TempDir) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("assets")).unwrap();
        std::fs::write(
            directory.path().join("index.html"),
            "<html>verified-vite</html>",
        )
        .unwrap();
        std::fs::write(
            directory.path().join("assets/app-fixture.js"),
            "console.log('verified');",
        )
        .unwrap();
        (
            attach(
                Router::new().route("/api/live", get(|| async { "native-api" })),
                directory.path(),
            ),
            directory,
        )
    }

    #[tokio::test]
    async fn spa_routes_and_hashed_assets_are_served_with_distinct_cache_contracts() {
        let (app, _directory) = application();
        for path in ["/", "/bots/fixture?view=chat"] {
            let response = app
                .clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
            assert_eq!(
                to_bytes(response.into_body(), 4096).await.unwrap(),
                "<html>verified-vite</html>"
            );
        }
        let response = app
            .oneshot(
                Request::get("/assets/app-fixture.js")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
    }

    #[tokio::test]
    async fn unknown_api_protocol_and_asset_paths_never_become_successful_html() {
        let (app, _directory) = application();
        for path in [
            "/api/missing",
            "/api",
            "/.well-known/missing",
            "/assets/missing.js",
            "/other-page",
            "/bots/one/extra",
        ] {
            let response = app
                .clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
            assert!(
                !String::from_utf8_lossy(&to_bytes(response.into_body(), 4096).await.unwrap())
                    .contains("verified-vite"),
                "{path}"
            );
        }
        let response = app
            .oneshot(Request::get("/api/live").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(
            to_bytes(response.into_body(), 4096).await.unwrap(),
            "native-api"
        );
    }
}
