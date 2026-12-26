use std::path::Path;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};

/// Browser-facing diagnostic used when the built UI is not installed.
///
/// The old behavior redirected `/` to a Vite dev server, so a broken install
/// looked like a healthy server with a useful UI. There is no dev server in a
/// production install; the operator needs the reason and the remedy instead.
pub(crate) const MISSING_FRONTEND_HTML: &str = "<!doctype html>\
<html lang=\"en\"><head><meta charset=\"utf-8\">\
<title>Phoenix UI build missing</title></head>\
<body><h1>Phoenix UI build missing</h1>\
<p>The server started, but the built frontend could not be found. \
No request was redirected to a development server.</p>\
<p>Checked directory: <code>{DIR}</code>. Build the UI with \
<code>bun run build</code> in <code>frontend/</code>, or set \
<code>PHOENIX_FRONTEND_DIR</code> to the directory that contains \
<code>index.html</code>, then restart Phoenix.</p></body></html>";

/// Vite emits content-hashed names (`app-a1b2c3d4e5.js`). Only those may be
/// cached forever; a reused plain filename must be revalidated or a stale UI
/// would be served for a year after a redeploy.
fn is_hashed_asset(path: &str) -> bool {
    let Some(name) = path.rsplit('/').next() else {
        return false;
    };
    let stem = name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(name);
    stem.split(['.', '-', '_']).any(|part| {
        part.len() >= 8
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

/// The static shell (HTML, JS, CSS) is intentionally unauthenticated: it holds
/// no operator data and the HttpOnly session cookie is checked by the `/api/*`
/// routes. Unknown `/api/*` paths are auth-gated by the host fallback guard in
/// `lib.rs` (401 without credentials when auth is on); a credentialed caller
/// still receives this fallback's 404/503.
pub(crate) fn attach<S: Clone + Send + Sync + 'static>(
    router: Router<S>,
    directory: &Path,
) -> Router<S> {
    // The frontend build emits `.br`/`.gz` siblings next to each asset;
    // tower-http negotiates them on `Accept-Encoding` and falls back to the
    // raw file when the client offers no supported encoding.
    let files = ServeDir::new(directory)
        .precompressed_br()
        .precompressed_gzip();
    let index = ServeFile::new(directory.join("index.html"));
    router.fallback_service(tower::service_fn(move |request: Request| {
        let files = files.clone();
        let index = index.clone();
        async move {
            // Own the path: `request` is moved into oneshot below, so no
            // borrow of it may survive past this point.
            let path = request.uri().path().to_string();
            if path == "/api" || path.starts_with("/api/") || path.starts_with("/.well-known/") {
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
            if spa || response.status().is_success() {
                if assets && is_hashed_asset(&path) {
                    response.headers_mut().insert(
                        header::CACHE_CONTROL,
                        "public, max-age=31536000, immutable".parse().unwrap(),
                    );
                } else {
                    // HTML shell and every non-hashed file are revalidated,
                    // including plain-named files served from `/assets/`.
                    response
                        .headers_mut()
                        .insert(header::CACHE_CONTROL, "no-cache".parse().unwrap());
                }
            }
            Ok(response)
        }
    }))
}

/// Serve an honest, non-redirecting diagnostic when `index.html` is absent.
///
/// `attach` is only called by the host when a real dist directory exists; this
/// fallback is what the host must use in the other branch so `/` never becomes
/// a 307 to a dev server that is not there in a production install.
pub(crate) fn attach_missing<S: Clone + Send + Sync + 'static>(
    router: Router<S>,
    directory: &Path,
) -> Router<S> {
    let body = MISSING_FRONTEND_HTML.replace("{DIR}", &directory.to_string_lossy());
    router.fallback_service(tower::service_fn(move |request: Request| {
        let body = body.clone();
        async move {
            let path = request.uri().path();
            if path == "/api" || path.starts_with("/api/") || path.starts_with("/.well-known/") {
                return Ok::<Response, std::convert::Infallible>(
                    StatusCode::NOT_FOUND.into_response(),
                );
            }
            let mut response = (
                StatusCode::SERVICE_UNAVAILABLE,
                [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                body,
            )
                .into_response();
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
            Ok::<Response, std::convert::Infallible>(response)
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
            directory.path().join("assets/app-a1b2c3d4e5.js"),
            "console.log('verified');",
        )
        .unwrap();
        // The build emits precompressed siblings next to each asset. The server
        // does not validate compressed bytes, so sentinels make the negotiated
        // variant unambiguous in assertions.
        std::fs::write(
            directory.path().join("assets/app-a1b2c3d4e5.js.br"),
            b"br-body",
        )
        .unwrap();
        std::fs::write(
            directory.path().join("assets/app-a1b2c3d4e5.js.gz"),
            b"gz-body",
        )
        .unwrap();
        std::fs::write(directory.path().join("brand.svg"), "<svg/>").unwrap();
        std::fs::write(
            directory.path().join("assets/app-fixture.js"),
            "console.log('plain');",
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
            .clone()
            .oneshot(
                Request::get("/assets/app-a1b2c3d4e5.js")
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
    async fn precompressed_assets_are_negotiated_and_keep_the_hashed_cache_contract() {
        let (app, _directory) = application();
        // (accept-encoding, expected body, expected content-encoding)
        let cases: [(Option<&str>, &str, Option<&str>); 3] = [
            (Some("br"), "br-body", Some("br")),
            (Some("gzip"), "gz-body", Some("gzip")),
            (None, "console.log('verified');", None),
        ];
        for (accept_encoding, expected_body, expected_encoding) in cases {
            let mut request = Request::get("/assets/app-a1b2c3d4e5.js");
            if let Some(encoding) = accept_encoding {
                request = request.header(header::ACCEPT_ENCODING, encoding);
            }
            let response = app
                .clone()
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{accept_encoding:?}");
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                "public, max-age=31536000, immutable",
                "{accept_encoding:?}"
            );
            match expected_encoding {
                Some(encoding) => assert_eq!(
                    response.headers()[header::CONTENT_ENCODING],
                    encoding,
                    "{accept_encoding:?}"
                ),
                None => assert!(
                    !response.headers().contains_key(header::CONTENT_ENCODING),
                    "no content-encoding without accept-encoding"
                ),
            }
            assert_eq!(
                to_bytes(response.into_body(), 4096).await.unwrap(),
                expected_body,
                "{accept_encoding:?}"
            );
        }
    }

    #[tokio::test]
    async fn non_hashed_assets_are_explicitly_revalidated() {
        let (app, _directory) = application();
        for path in ["/brand.svg", "/assets/app-fixture.js"] {
            let response = app
                .clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                "no-cache",
                "{path}"
            );
        }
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

    #[tokio::test]
    async fn a_missing_build_serves_a_diagnostic_and_never_redirects() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("README.txt"), "no build here").unwrap();
        let app = attach_missing(
            Router::new().route("/api/live", get(|| async { "native-api" })),
            directory.path(),
        );
        for path in ["/", "/bots/fixture", "/brand.svg"] {
            let response = app
                .clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE, "{path}");
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
            let body =
                String::from_utf8_lossy(&to_bytes(response.into_body(), 8192).await.unwrap())
                    .into_owned();
            assert!(body.contains("Phoenix UI build missing"), "{path}: {body}");
            assert!(body.contains("bun run build"), "{path}: {body}");
            assert!(body.contains(&directory.path().to_string_lossy().into_owned()));
            assert!(!body.contains("3000"), "must not redirect to a dev server");
        }
        let response = app
            .clone()
            .oneshot(Request::get("/api/live").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            to_bytes(response.into_body(), 4096).await.unwrap(),
            "native-api"
        );
        for path in ["/api/missing", "/api", "/.well-known/missing"] {
            let response = app
                .clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }

    #[test]
    fn only_content_hashed_names_are_cacheable_forever() {
        assert!(is_hashed_asset("/assets/app-a1b2c3d4e5.js"));
        assert!(!is_hashed_asset("/assets/app.js"));
        assert!(!is_hashed_asset("/brand.svg"));
    }
}
