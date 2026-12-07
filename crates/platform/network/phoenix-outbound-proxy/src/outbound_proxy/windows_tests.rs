use super::*;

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
