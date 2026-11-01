//! Fixed-config browser Origin validation, independent of untrusted Host headers.

use axum::http::{header, HeaderMap};
use phoenix_config::ServerConfig;

pub(crate) fn origin_allowed(
    server: &ServerConfig,
    headers: &HeaderMap,
    allow_absent: bool,
) -> bool {
    let mut origins = headers.get_all(header::ORIGIN).iter();
    let Some(origin) = origins.next() else {
        return allow_absent;
    };
    if origins.next().is_some() {
        return false;
    }
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    let Ok(parsed) = url::Url::parse(origin) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.origin().ascii_serialization() != origin
    {
        return false;
    }
    if server
        .cors_origins
        .iter()
        .any(|allowed| allowed.trim_end_matches('/').eq_ignore_ascii_case(origin))
    {
        return true;
    }
    if server
        .public_url
        .as_ref()
        .and_then(|public| url::Url::parse(public).ok())
        .is_some_and(|public| {
            matches!(public.scheme(), "http" | "https") && public.origin() == parsed.origin()
        })
    {
        return true;
    }
    let host = if server.bind.contains(':') && !server.bind.starts_with('[') {
        format!("[{}]", server.bind)
    } else {
        server.bind.clone()
    };
    url::Url::parse(&format!("http://{host}:{}", server.port))
        .ok()
        .is_some_and(|local| local.origin() == parsed.origin())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(origin: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::ORIGIN, origin.parse().unwrap());
        headers
    }

    #[test]
    fn same_origin_explicit_frontends_and_public_https_are_allowed() {
        let mut server = ServerConfig::default();
        let local = format!("http://{}:{}", server.bind, server.port);
        assert!(origin_allowed(&server, &headers(&local), false));
        server.cors_origins = vec!["http://127.0.0.1:3000".into()];
        assert!(origin_allowed(
            &server,
            &headers("http://127.0.0.1:3000"),
            false
        ));
        server.public_url = Some("https://phoenix.example".into());
        assert!(origin_allowed(
            &server,
            &headers("https://phoenix.example"),
            false
        ));
        assert!(!origin_allowed(
            &server,
            &headers("http://phoenix.example"),
            false
        ));
    }

    #[test]
    fn spoofed_host_duplicate_malformed_and_missing_browser_origins_fail_closed() {
        let server = ServerConfig::default();
        let mut spoofed = headers("http://attacker.example");
        spoofed.insert(header::HOST, "attacker.example".parse().unwrap());
        assert!(!origin_allowed(&server, &spoofed, false));
        for origin in [
            "null",
            "file:///app",
            "http://127.0.0.1:8181/",
            "http://user:password@127.0.0.1:8181",
        ] {
            assert!(!origin_allowed(&server, &headers(origin), false));
        }
        let mut duplicate = headers("http://127.0.0.1:8181");
        duplicate.append(header::ORIGIN, "http://127.0.0.1:8181".parse().unwrap());
        assert!(!origin_allowed(&server, &duplicate, false));
        assert!(!origin_allowed(&server, &HeaderMap::new(), false));
        assert!(
            origin_allowed(&server, &HeaderMap::new(), true),
            "native bearer WebSocket clients may omit Origin"
        );
    }
}
