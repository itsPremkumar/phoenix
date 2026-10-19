//! Proxy environment variables injected into sandboxed children.
//!
//! Values and key list follow the Codex network-proxy surface so ordinary tooling (npm, pip,
//! cargo, docker clients, node) routes through the Phoenix proxy without configuration.

/// Keys that receive the HTTP proxy URL.
pub const PROXY_URL_ENV_KEYS: &[&str] = &[
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "WS_PROXY",
    "WSS_PROXY",
    "ALL_PROXY",
    "FTP_PROXY",
    "YARN_HTTP_PROXY",
    "YARN_HTTPS_PROXY",
    "NPM_CONFIG_HTTP_PROXY",
    "NPM_CONFIG_HTTPS_PROXY",
    "NPM_CONFIG_PROXY",
    "BUNDLE_HTTP_PROXY",
    "BUNDLE_HTTPS_PROXY",
    "PIP_PROXY",
    "DOCKER_HTTP_PROXY",
    "DOCKER_HTTPS_PROXY",
];

/// `NO_PROXY` value used when loopback/private destinations stay reachable.
pub const DEFAULT_NO_PROXY_VALUE: &str =
    "localhost,127.0.0.1,::1,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16";

/// Build the environment additions for a child that must route through `http_url`.
pub fn proxy_env(
    http_url: &str,
    socks_url: Option<&str>,
    allow_local_binding: bool,
) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = Vec::new();
    let mut push = |key: &str, value: &str| env.push((key.to_string(), value.to_string()));

    push("PHOENIX_NETWORK_PROXY_ACTIVE", "1");
    push(
        "PHOENIX_NETWORK_ALLOW_LOCAL_BINDING",
        if allow_local_binding { "1" } else { "0" },
    );

    let socks_value = socks_url.unwrap_or(http_url);
    for key in PROXY_URL_ENV_KEYS {
        let value = match *key {
            "ALL_PROXY" | "FTP_PROXY" => socks_value,
            _ => http_url,
        };
        push(key, value);
        push(&key.to_ascii_lowercase(), value);
    }
    // npm reads its lowercased variables case-sensitively on some platforms; the lowercasing
    // pass above already produced `npm_config_*` and `ws_proxy`/`wss_proxy`.

    let no_proxy = if allow_local_binding {
        DEFAULT_NO_PROXY_VALUE
    } else {
        ""
    };
    for key in [
        "NO_PROXY",
        "no_proxy",
        "npm_config_noproxy",
        "NPM_CONFIG_NOPROXY",
        "BUNDLE_NO_PROXY",
    ] {
        push(key, no_proxy);
    }
    push("ELECTRON_GET_USE_PROXY", "true");
    push("NODE_USE_ENV_PROXY", "1");
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_points_at_the_proxy() {
        let env = proxy_env(
            "http://127.0.0.1:3128",
            Some("socks5h://127.0.0.1:8081"),
            false,
        );
        let get = |key: &str| {
            env.iter()
                .find(|(candidate, _)| candidate == key)
                .map(|(_, value)| value.clone())
        };
        assert_eq!(get("HTTP_PROXY").as_deref(), Some("http://127.0.0.1:3128"));
        assert_eq!(get("http_proxy").as_deref(), Some("http://127.0.0.1:3128"));
        assert_eq!(
            get("ALL_PROXY").as_deref(),
            Some("socks5h://127.0.0.1:8081")
        );
        assert_eq!(get("NO_PROXY").as_deref(), Some(""));
        assert_eq!(
            get("PHOENIX_NETWORK_ALLOW_LOCAL_BINDING").as_deref(),
            Some("0")
        );
        assert_eq!(get("NODE_USE_ENV_PROXY").as_deref(), Some("1"));
        assert_eq!(
            env.len(),
            env.iter().collect::<std::collections::HashSet<_>>().len()
        );
    }

    #[test]
    fn local_binding_restores_no_proxy_defaults() {
        let env = proxy_env("http://127.0.0.1:3128", None, true);
        let no_proxy = env
            .iter()
            .find(|(key, _)| key == "NO_PROXY")
            .map(|(_, value)| value.clone())
            .unwrap();
        assert_eq!(no_proxy, DEFAULT_NO_PROXY_VALUE);
        let all = env
            .iter()
            .find(|(key, _)| key == "ALL_PROXY")
            .map(|(_, value)| value.clone())
            .unwrap();
        assert_eq!(all, "http://127.0.0.1:3128");
    }
}
