use super::*;
use windows_sys::Win32::Networking::WinHttp::WINHTTP_AUTOPROXY_CONFIG_URL;

#[test]
fn proxy_bypass_matches_whitespace_separated_winhttp_entries() {
    let local_origin = RequestOrigin {
        scheme: "https".to_string(),
        host: "intranet".to_string(),
        port: 443,
    };
    assert!(proxy_bypass_matches_origin("<local> *.corp", &local_origin));

    let corp_origin = RequestOrigin {
        scheme: "https".to_string(),
        host: "service.corp".to_string(),
        port: 443,
    };
    assert!(proxy_bypass_matches_origin("<local> *.corp", &corp_origin));
}

#[test]
fn a_missing_winhttp_string_is_none_and_frees_nothing() {
    let value = GlobalWideString::from_raw(std::ptr::null_mut());
    assert_eq!(value.into_string(), None);
}

#[test]
fn empty_winhttp_content_is_reported_as_absent() {
    // WinHTTP reports "no value" as a null pointer or as an empty string; the
    // conversion normalizes both to `None` so a proxy list is never `Some("")`.
    assert_eq!(non_empty(String::new()), None);
    assert_eq!(
        non_empty("proxy.corp:8080".to_string()),
        Some("proxy.corp:8080".to_string())
    );
}

#[test]
fn proxy_info_without_strings_reports_no_proxy_values() {
    let info = ProxyInfo::from_raw(WINHTTP_PROXY_INFO {
        dwAccessType: WINHTTP_ACCESS_TYPE_NO_PROXY,
        lpszProxy: std::ptr::null_mut(),
        lpszProxyBypass: std::ptr::null_mut(),
    });
    assert_eq!(info.access_type, WINHTTP_ACCESS_TYPE_NO_PROXY);
    assert!(info.proxy.is_none());
    assert!(info._proxy_bypass.is_none());
}

#[test]
fn a_named_proxy_without_a_proxy_string_still_reports_none() {
    let info = ProxyInfo::from_raw(WINHTTP_PROXY_INFO {
        dwAccessType: WINHTTP_ACCESS_TYPE_NAMED_PROXY,
        lpszProxy: std::ptr::null_mut(),
        lpszProxyBypass: std::ptr::null_mut(),
    });
    assert_eq!(info.access_type, WINHTTP_ACCESS_TYPE_NAMED_PROXY);
    assert!(info.proxy.is_none());
}

#[test]
fn wide_null_encodes_utf16_and_appends_one_terminator() {
    assert_eq!(wide_null(""), vec![0]);
    assert_eq!(wide_null("ab"), vec![0x0061, 0x0062, 0]);
    assert_eq!(wide_null("é"), vec![0x00E9, 0]);
    // A non-BMP scalar becomes a surrogate pair, still followed by one terminator.
    assert_eq!(wide_null("😀"), vec![0xD83D, 0xDE00, 0]);
}

#[test]
fn winhttp_error_codes_map_to_the_documented_failure_classes() {
    assert_eq!(
        classify_winhttp_error(ERROR_WINHTTP_TIMEOUT),
        RouteFailureClass::ConnectTimeout
    );
    assert_eq!(
        classify_winhttp_error(ERROR_WINHTTP_LOGIN_FAILURE),
        RouteFailureClass::ProxyAuthenticationRequired
    );
    for code in [
        ERROR_WINHTTP_AUTODETECTION_FAILED,
        ERROR_WINHTTP_BAD_AUTO_PROXY_SCRIPT,
        ERROR_WINHTTP_SCRIPT_EXECUTION_ERROR,
        ERROR_WINHTTP_UNABLE_TO_DOWNLOAD_SCRIPT,
        ERROR_WINHTTP_UNHANDLED_SCRIPT_TYPE,
    ] {
        assert_eq!(
            classify_winhttp_error(code),
            RouteFailureClass::ProxyResolutionUnavailable,
            "PAC discovery error {code}"
        );
    }
    for code in [
        ERROR_WINHTTP_SECURE_CERT_CN_INVALID,
        ERROR_WINHTTP_SECURE_CERT_DATE_INVALID,
        ERROR_WINHTTP_SECURE_CERT_REV_FAILED,
        ERROR_WINHTTP_SECURE_CERT_REVOKED,
        ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE,
        ERROR_WINHTTP_SECURE_CHANNEL_ERROR,
        ERROR_WINHTTP_SECURE_FAILURE,
        ERROR_WINHTTP_SECURE_INVALID_CA,
        ERROR_WINHTTP_SECURE_INVALID_CERT,
    ] {
        assert_eq!(
            classify_winhttp_error(code),
            RouteFailureClass::TlsError,
            "TLS error {code}"
        );
    }
    for code in [ERROR_WINHTTP_INVALID_URL, ERROR_WINHTTP_UNRECOGNIZED_SCHEME] {
        assert_eq!(
            classify_winhttp_error(code),
            RouteFailureClass::InvalidProxyConfig,
            "configuration error {code}"
        );
    }
    for code in [
        ERROR_WINHTTP_CANNOT_CONNECT,
        ERROR_WINHTTP_CONNECTION_ERROR,
        ERROR_WINHTTP_NAME_NOT_RESOLVED,
    ] {
        assert_eq!(
            classify_winhttp_error(code),
            RouteFailureClass::ResolverError,
            "transport error {code}"
        );
    }
    // Unrecognized codes fall back to the resolver class.
    assert_eq!(classify_winhttp_error(0), RouteFailureClass::ResolverError);
}

#[test]
fn proxy_bypass_entries_accept_comma_semicolon_and_whitespace_separators() {
    let origin = RequestOrigin {
        scheme: "https".to_string(),
        host: "service.corp".to_string(),
        port: 443,
    };
    assert!(proxy_bypass_matches_origin("example.com;*.corp", &origin));
    assert!(proxy_bypass_matches_origin(
        " example.com , service.corp ",
        &origin
    ));
    assert!(!proxy_bypass_matches_origin("", &origin));
    assert!(!proxy_bypass_matches_origin(" , ; ", &origin));
}

#[test]
fn the_local_bypass_token_only_matches_single_label_hosts() {
    let local = RequestOrigin {
        scheme: "http".to_string(),
        host: "intranet".to_string(),
        port: 80,
    };
    let dotted = RequestOrigin {
        scheme: "http".to_string(),
        host: "intranet.example".to_string(),
        port: 80,
    };
    assert!(proxy_bypass_matches_origin("<local>", &local));
    assert!(!proxy_bypass_matches_origin("<local>", &dotted));
}

#[test]
fn a_bypass_entry_with_a_port_only_matches_that_port() {
    let origin = RequestOrigin {
        scheme: "https".to_string(),
        host: "service.corp".to_string(),
        port: 443,
    };
    assert!(proxy_bypass_matches_origin("service.corp:443", &origin));
    assert!(!proxy_bypass_matches_origin("service.corp:8443", &origin));
}

#[test]
fn proxy_lists_map_to_route_decisions() {
    let https_origin = RequestOrigin {
        scheme: "https".to_string(),
        host: "api.example".to_string(),
        port: 443,
    };
    assert_eq!(
        proxy_list_decision("DIRECT", &https_origin),
        SystemProxyDecision::Direct
    );
    assert_eq!(
        proxy_list_decision("https=secure.corp:8443", &https_origin),
        SystemProxyDecision::Proxy {
            url: "http://secure.corp:8443".to_string()
        }
    );
    assert_eq!(
        proxy_list_decision("http=plain.corp:8080;https=secure.corp:8443", &https_origin),
        SystemProxyDecision::Proxy {
            url: "http://secure.corp:8443".to_string()
        }
    );
    assert_eq!(
        proxy_list_decision("http://proxy.corp:3128", &https_origin),
        SystemProxyDecision::Proxy {
            url: "http://proxy.corp:3128".to_string()
        }
    );
    assert_eq!(
        proxy_list_decision("socks socks.corp:1080", &https_origin),
        SystemProxyDecision::Unavailable {
            failure: RouteFailureClass::UnsupportedProxyScheme
        }
    );
    assert_eq!(
        proxy_list_decision("ftp=files.corp:21", &https_origin),
        SystemProxyDecision::Unavailable {
            failure: RouteFailureClass::ProxyResolutionUnavailable
        }
    );
    assert_eq!(
        proxy_list_decision("", &https_origin),
        SystemProxyDecision::Unavailable {
            failure: RouteFailureClass::ProxyResolutionUnavailable
        }
    );
}

#[test]
fn a_winhttp_session_opens_and_closes() {
    // Exercises the safe `WinHttpOpen`/`WinHttpCloseHandle` wrapper pair with no
    // network activity and no persistent OS state.
    let session = WinHttpSession::open().expect("WinHTTP session creation");
    drop(session);
}

#[test]
fn an_invalid_autoproxy_configuration_is_reported_unavailable() {
    // `WINHTTP_AUTOPROXY_CONFIG_URL` without a script URL is rejected by WinHTTP
    // before any network access; the wrapper must map the failure instead of
    // reporting a direct route.
    let options = WINHTTP_AUTOPROXY_OPTIONS {
        dwFlags: WINHTTP_AUTOPROXY_CONFIG_URL,
        dwAutoDetectFlags: 0,
        lpszAutoConfigUrl: std::ptr::null(),
        lpvReserved: std::ptr::null_mut(),
        dwReserved: 0,
        fAutoLogonIfChallenged: FALSE,
    };
    let origin = RequestOrigin {
        scheme: "https".to_string(),
        host: "example.com".to_string(),
        port: 443,
    };

    let decision = resolve_with_winhttp_options("https://example.com/", &origin, options);

    assert!(
        matches!(&decision, SystemProxyDecision::Unavailable { .. }),
        "an invalid PAC configuration must not report a route: {decision:?}"
    );
}

#[test]
fn the_current_user_ie_proxy_configuration_is_readable() {
    // Reads the current user's IE/WinHTTP configuration; it changes no system state
    // and needs no network. Every returned string is either absent or non-empty.
    let config = current_user_ie_proxy_config().expect("the current user's IE proxy configuration");

    for text in [
        &config.auto_config_url,
        &config.static_proxy,
        &config.proxy_bypass,
    ]
    .into_iter()
    .flatten()
    {
        assert!(
            !text.is_empty(),
            "a WinHTTP-owned string converts to a non-empty value"
        );
    }
}
